//! One list per game: its own saves and the snapshots, oldest to newest, nothing ever erased but
//! automatic snapshots that got old (`thin.rs`).
//!
//! # On the disk
//!
//! One folder per game:
//!
//! - `game.sav`, `game.sav.previous`, `game.sav.unsettled`, `game.sav.kept-N`: the save the game
//!   plays with, as `cartouche-emu` keeps it;
//! - `entries/<order>-<id>.zip`: the timeline, one file per entry. It holds `entry.txt` (what the
//!   entry is, one `key=value` per line), `game.sav` or `snapshot.state`, and the picture as
//!   `screen-N.rgba`. Any zip tool gets a save back from it, without this program. One file, because
//!   it is then there whole or not at all, and leaves whole or not at all;
//! - `last-loaded`: the id of the last snapshot that loaded, which is never thinned;
//! - `last-chosen`: the entry the game last started from or went back to, and the place of the newest
//!   one then: whatever is after that place came after the choice, whatever the dates say;
//! - `timeline.lock`: held while the folder is open. Two windows playing the same game would write
//!   over each other's saves.
//!
//! What cannot be read in `entries`, damaged or written by a newer version, stays where it is and is
//! listed as such ([`Listed::Unreadable`]).
//!
//! # Who owns the game's save
//!
//! **`cartouche-emu` alone writes `game.sav`, `.previous` and `.unsettled`; the timeline alone
//! writes `entries`.** The timeline holds a *copy* of each save, never the save itself:
//!
//! - while the game runs, each finished save comes by `Output::saved` and becomes an entry. The
//!   timeline touches none of the game's files;
//! - while it does not (when the timeline opens, before going back to a save, once the game is
//!   left), whatever those files hold that no entry does becomes one: `Timeline::adopt`. So a
//!   program killed between a save and its entry loses neither;
//! - to go back to a save, the timeline adopts, then the emulation replaces the game's save
//!   ([`cartouche_emu::replace_save`]), which also drops the unsettled one that would otherwise
//!   come back. It does so once the game is loaded and before it runs, so that a game that does not
//!   start leaves its save as it was;
//! - a snapshot made elsewhere brings a save this device may not play with yet: the timeline puts it
//!   in place first, as for going back to that save. The game's own files are then never behind the
//!   moment that is played;
//! - `.kept-N` changes hands: the emulation makes one and forgets it, the timeline removes it once
//!   an entry that reads back well holds the same bytes, and no game runs.
//!
//! "Does not run" includes a game that is paused by a session which lets nobody resume it.
//!
//! There is no pointer to the "current" save to go stale: it is the entry that holds the bytes the
//! game would load ([`Timeline::current_save`]).

use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use cartouche_emu::{
    Disk, Emulator, KEPT, PREVIOUS, Picture, RealDisk, State, System, UNSETTLED, replace_save,
};

use crate::Error;
use crate::error::size_in_words;

mod entry;
mod moment;
#[cfg(test)]
mod tests;
mod thin;

pub use entry::{Cause, Entry, EntryId, Kind, MadeBy};
pub use moment::{Moment, Plays};

const SAVE: &str = "game.sav";
const ENTRIES: &str = "entries";
const LAST_LOADED: &str = "last-loaded";
const LAST_CHOSEN: &str = "last-chosen";
/// The sha256 of each unfinished save the player went back to, one per line: what `game.sav` holds
/// is otherwise a finished save.
const UNFINISHED: &str = "unfinished";
const LOCK: &str = "timeline.lock";
/// What `Disk::write_atomic` leaves when it is stopped.
const PART: &str = ".part";

/// A line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listed {
    Entry(Entry),
    /// A file that this version cannot read: damaged, or made by a newer one. It is left alone.
    Unreadable {
        order: u64,
        /// The name of the file in `entries`.
        file: String,
        why: String,
    },
}

impl Listed {
    fn order(&self) -> u64 {
        match self {
            Listed::Entry(entry) => entry.order,
            Listed::Unreadable { order, .. } => *order,
        }
    }

    fn entry(&self) -> Option<&Entry> {
        match self {
            Listed::Entry(entry) => Some(entry),
            Listed::Unreadable { .. } => None,
        }
    }

    /// Only saves made elsewhere ever share a place: they are there by their dates.
    fn rank(&self) -> (u64, Option<SystemTime>, &str) {
        match self {
            Listed::Entry(entry) => (entry.order, Some(entry.time), &entry.id.0),
            Listed::Unreadable { order, file, .. } => (*order, None, file),
        }
    }
}

/// The entry the game last started from or went back to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub id: EntryId,
    /// The place of the newest entry then.
    pub after: u64,
}

/// A game's save made on another device.
#[derive(Debug, Clone)]
pub struct Received {
    /// The id it has there, which it keeps here.
    pub id: EntryId,
    /// The name of that device.
    pub from: String,
    pub time: SystemTime,
    pub save: Vec<u8>,
}

/// The timeline of one game. Its clones are the same timeline; it closes with the last of them.
///
/// Everything here may wait for the disk, except [`Timeline::list`],
/// [`Timeline::should_save_in_game`] and [`Timeline::trouble`].
#[derive(Clone)]
pub struct Timeline(Arc<Shared>);

struct Shared {
    folder: PathBuf,
    system: System,
    /// In order, the oldest first.
    list: Mutex<Vec<Listed>>,
    /// Whoever writes holds it, from the first step to the last.
    disk: Mutex<Box<dyn Disk>>,
    loaded: Mutex<Option<EntryId>>,
    trouble: Mutex<Option<String>>,
    playing: AtomicBool,
    lock: File,
    _opened: Opened,
}

/// The folders open in this program: some systems have no locks for files.
static OPENED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Closes the folder when dropped.
struct Opened(PathBuf);

impl Opened {
    fn new(folder: &Path) -> Result<Opened, Error> {
        // One name for one folder, whatever way leads to it.
        let folder = folder.canonicalize()?;
        if !lock(&OPENED).insert(folder.clone()) {
            return Err(Error::InUse);
        }
        Ok(Opened(folder))
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        lock(&OPENED).remove(&self.0);
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // Closing is not enough while a program that was just started still shares the file.
        let _ = self.lock.unlock();
    }
}

/// An entry to write.
pub(crate) struct New<'a> {
    pub cause: Cause,
    pub kind: Kind,
    pub time: SystemTime,
    pub content: &'a [u8],
    pub emulator: Option<&'a Emulator>,
    /// The game of a snapshot.
    pub game: Option<&'a str>,
    /// The stretch of play of a snapshot.
    pub line: Option<&'a str>,
    pub pictures: &'a [Picture],
    /// The id and the name of the device of an entry made elsewhere.
    pub from: Option<(EntryId, String)>,
    /// The bytes that were brought, when `content` is what was taken out of them for the game.
    pub received: Option<&'a [u8]>,
}

/// A save of the game that has no entry yet.
pub(crate) struct Found {
    pub save: Vec<u8>,
    pub cause: Cause,
    pub time: SystemTime,
    pub pictures: Vec<Picture>,
    /// The game has just made it, even if the timeline already holds the same bytes further down.
    pub new: bool,
}

pub(crate) enum Content {
    Save(Vec<u8>),
    Snapshot(State),
}

/// Held while a game runs on the timeline's save.
pub(crate) struct Playing(Timeline);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.0.playing.store(false, Ordering::Release);
    }
}

pub(crate) fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Creates `folder`, whose name then survives a power cut.
fn create_folder(folder: &Path) -> io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    let parent = folder.parent();
    if let Some(parent) = parent {
        create_folder(parent)?;
    }
    match std::fs::create_dir(folder) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    // Windows cannot open a folder this way, and needs no such thing.
    if let Some(Ok(parent)) = parent.map(File::open) {
        parent.sync_all()?;
    }
    Ok(())
}

/// What `entries` holds, in order. What a stopped write left is not in it, and goes away.
fn read_entries(folder: &Path, disk: &mut dyn Disk) -> io::Result<Vec<Listed>> {
    let mut list = Vec::new();
    for found in std::fs::read_dir(folder)? {
        let path = found?.path();
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        if file.ends_with(PART) {
            let _ = disk.remove(&path);
            continue;
        }
        // What systems and file managers leave behind.
        if file.starts_with('.') {
            continue;
        }
        let number = file.split_once('-').and_then(|(n, _)| n.parse().ok());
        let order = number.unwrap_or(0);
        list.push(match entry::decode(&path, order) {
            Ok(entry) => Listed::Entry(entry),
            Err(why) => Listed::Unreadable {
                order,
                file: file.into_owned(),
                why,
            },
        });
    }
    list.sort_by(|a, b| a.rank().cmp(&b.rank()));
    Ok(list)
}

/// The place of the newest entry of the timeline kept in `folder`, open or not. 0 when there is
/// none.
pub fn newest_place(folder: &Path) -> io::Result<u64> {
    let entries = match std::fs::read_dir(folder.join(ENTRIES)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        entries => entries?,
    };
    let mut newest = 0;
    for found in entries {
        let name = found?.file_name();
        let order = name.to_string_lossy();
        let order = order.split_once('-').and_then(|(n, _)| n.parse().ok());
        newest = newest.max(order.unwrap_or(0));
    }
    Ok(newest)
}

/// The last picture the game left in the timeline kept in `folder`, open or not: of its main screen,
/// which is the top one of a DS. `None` when there is none that can be read.
pub fn last_picture(folder: &Path) -> io::Result<Option<Picture>> {
    let found = match std::fs::read_dir(folder.join(ENTRIES)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        entries => entries?,
    };
    let mut entries = Vec::new();
    for found in found {
        let path = found?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // Unlike `read_entries` this leaves a write that goes on alone: someone else is at it.
        if name.ends_with(PART) || name.starts_with('.') {
            continue;
        }
        if let Some(order) = name.split_once('-').and_then(|(n, _)| n.parse().ok()) {
            entries.push((order, path));
        }
    }
    entries.sort_unstable_by_key(|(order, _): &(u64, _)| std::cmp::Reverse(*order));
    // A save made elsewhere, or found on the disk, has no picture: one before it does.
    Ok(entries.into_iter().find_map(|(order, path)| {
        let screens = entry::decode(&path, order).ok()?.picture().ok()?;
        screens.into_iter().next()
    }))
}

/// `None` when there is no such file, or an empty one.
fn read_save(path: &Path) -> io::Result<Option<(Vec<u8>, SystemTime)>> {
    match std::fs::read(path) {
        Ok(save) if save.is_empty() => Ok(None),
        Ok(save) => {
            let time = std::fs::metadata(path).and_then(|m| m.modified());
            Ok(Some((save, time.unwrap_or_else(|_| SystemTime::now()))))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Every size a cartridge's save has.
fn sizes(system: System) -> (&'static str, &'static [u64]) {
    const K: u64 = 1 << 10;
    match system {
        System::Gba => ("Game Boy Advance", &[512, 8 * K, 32 * K, 64 * K, 128 * K]),
        System::Ds => (
            "Nintendo DS",
            &[
                512,
                8 * K,
                32 * K,
                64 * K,
                128 * K,
                256 * K,
                512 * K,
                K * K,
                8 * K * K,
            ],
        ),
    }
}

/// What mGBA adds after the save of a game with a clock.
const GBA_CLOCK: usize = 16;
/// What DeSmuME adds after a save, in a `.dsv`: a sentence, six numbers, and this mark.
const DSV_MARK: &[u8] = b"|-DESMUME SAVE-|";
const DSV_FOOTER: usize = 122;

/// The save in a `.dsv`. `None` when it is not one.
pub fn save_in_dsv(file: &[u8]) -> Option<&[u8]> {
    let save = file.len().checked_sub(DSV_FOOTER)?;
    file.ends_with(DSV_MARK).then_some(&file[..save])
}

impl Timeline {
    /// Opens the timeline kept in `folder`, which is made if needed. One folder for one game.
    ///
    /// Any save the game left there without an entry gets one. Should that fail, for want of space
    /// for example, the timeline opens all the same and [`Timeline::trouble`] says why.
    pub fn open(folder: &Path, system: System) -> Result<Timeline, Error> {
        Timeline::open_on(folder, system, Box::new(RealDisk))
    }

    /// [`Timeline::open`] with another way to write files: a test stops it at any step.
    pub fn open_on(
        folder: &Path,
        system: System,
        mut disk: Box<dyn Disk>,
    ) -> Result<Timeline, Error> {
        let entries = folder.join(ENTRIES);
        create_folder(&entries)?;
        let opened = Opened::new(folder)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(folder.join(LOCK))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Error::InUse),
            // Some systems and some disks have no locks: that must not keep anyone from playing.
            Err(TryLockError::Error(_)) => {}
        }
        let list = read_entries(&entries, &mut *disk)?;
        let loaded = std::fs::read_to_string(folder.join(LAST_LOADED)).ok();
        let timeline = Timeline(Arc::new(Shared {
            folder: folder.to_owned(),
            system,
            list: Mutex::new(list),
            disk: Mutex::new(disk),
            loaded: Mutex::new(loaded.and_then(|id| EntryId::parse(id.trim()))),
            trouble: Mutex::new(None),
            playing: AtomicBool::new(false),
            lock,
            _opened: opened,
        }));
        timeline.adopt(None, &[]);
        Ok(timeline)
    }

    pub fn system(&self) -> System {
        self.0.system
    }

    /// Where it was opened.
    pub fn folder(&self) -> &Path {
        &self.0.folder
    }

    /// Every entry, the newest first.
    pub fn list(&self) -> Vec<Listed> {
        lock(&self.0.list).iter().rev().cloned().collect()
    }

    /// Whether snapshots are all this game has. They depend on the version of the emulator: the
    /// player is better off saving in the game too.
    pub fn should_save_in_game(&self) -> bool {
        let list = lock(&self.0.list);
        let has = |kind| {
            list.iter()
                .filter_map(Listed::entry)
                .any(|e| e.kind == kind)
        };
        has(Kind::Snapshot) && !has(Kind::Save)
    }

    /// Why some of the game's saves have no entry yet. They are still in the game's own files, and
    /// get one as soon as it is possible.
    pub fn trouble(&self) -> Option<String> {
        lock(&self.0.trouble).clone()
    }

    /// The entry with the save the game starts from. `None` when there is no save, or when it has
    /// no entry yet.
    pub fn current_save(&self) -> Result<Option<EntryId>, Error> {
        let Some(save) = self.game_save()? else {
            return Ok(None);
        };
        let sha256 = entry::sha256(&save);
        let list = lock(&self.0.list);
        let mut entries = list.iter().rev().filter_map(Listed::entry);
        Ok(entries
            .find(|e| e.kind == Kind::Save && e.sha256 == sha256)
            .map(|e| e.id.clone()))
    }

    /// Where the player last left the game, whatever its save became since.
    pub(crate) fn newest_left(&self) -> Option<EntryId> {
        let list = lock(&self.0.list);
        let mut entries = list.iter().rev().filter_map(Listed::entry);
        let left = entries.find(|e| e.cause == Cause::Leaving && e.from.is_none());
        left.map(|e| e.id.clone())
    }

    /// The screens when the entry was made, the top one first. None for a save that was imported
    /// or received, or found after the program was killed.
    pub fn picture(&self, id: &EntryId) -> Result<Vec<Picture>, Error> {
        self.entry(id)?.picture().map_err(Error::Damaged)
    }

    /// The bytes of a plain `.sav`, or of a `.srm`, which is the same thing under another name.
    pub fn export(&self, id: &EntryId) -> Result<Vec<u8>, Error> {
        match self.content(id)? {
            Content::Save(save) => Ok(save),
            Content::Snapshot(_) => Err(Error::NotASave),
        }
    }

    /// Adds the content of a plain `.sav` or `.srm` to the list. The game goes on from where it
    /// was: go back to this entry to play from it.
    pub fn import(&self, file: &[u8]) -> Result<EntryId, Error> {
        let save = self.save_in(file)?;
        if let Some(id) = self.holds(save, |_| true) {
            return Ok(id);
        }
        let mut new = New::save(Cause::Imported, SystemTime::now(), save);
        new.received = (save.len() != file.len()).then_some(file);
        Ok(self.add(new)?.id)
    }

    /// Adds a save made on another device to the list, once: the same id again changes nothing.
    /// The game goes on from where it was. The newest may come first: among the saves made elsewhere
    /// it takes its place by its date.
    pub fn receive(&self, received: Received) -> Result<(), Error> {
        let save = self.save_in(&received.save)?;
        let mut new = New::save(Cause::Saved, received.time, save);
        new.received = (save.len() != received.save.len()).then_some(&received.save);
        new.from = Some((received.id, received.from));
        self.add(new).map(drop)
    }

    /// The bytes that were imported or received, as they were before anything was taken out of them
    /// for the game.
    pub fn as_received(&self, id: &EntryId) -> Result<Vec<u8>, Error> {
        match self.entry(id)?.received().map_err(Error::Damaged)? {
            Some(file) => Ok(file),
            None => self.export(id),
        }
    }

    /// The size of the saves the game makes here. `None` until it made one.
    pub fn save_size(&self) -> Option<u64> {
        let list = lock(&self.0.list);
        let mut entries = list.iter().rev().filter_map(Listed::entry);
        entries
            .find(|e| e.cause == Cause::Saved && e.from.is_none())
            .map(|e| e.size)
    }

    /// The save in a file made by any app: without what some add after it, nor the padding of a
    /// larger memory than the game's.
    pub fn save_in<'a>(&self, file: &'a [u8]) -> Result<&'a [u8], Error> {
        let (console, usual) = sizes(self.0.system);
        // What the game itself made says it best.
        let made = self.save_size();
        let fits = |bytes: &'a [u8]| {
            let len = bytes.len() as u64;
            let size = made.or_else(|| usual.iter().copied().rfind(|size| *size <= len))?;
            let (save, rest) = bytes.split_at_checked(usize::try_from(size).ok()?)?;
            let is_padding = |byte| {
                let only = |bytes: &[u8]| bytes.iter().all(|b| *b == byte);
                // A file that holds nothing else is no save.
                only(rest) && !only(save)
            };
            (rest.is_empty() || is_padding(0xFF) || is_padding(0)).then_some(save)
        };
        let footer = match self.0.system {
            System::Gba => file.len().checked_sub(GBA_CLOCK).map(|len| &file[..len]),
            System::Ds => save_in_dsv(file),
        };
        if let Some(save) = fits(file).or_else(|| fits(footer?)) {
            return Ok(save);
        }
        let expected = match made {
            Some(size) => format!("this game's saves are {}", size_in_words(size)),
            None => {
                let usual: Vec<_> = usual.iter().map(|size| size_in_words(*size)).collect();
                format!("a {console} save is one of {}", usual.join(", "))
            }
        };
        Err(Error::WrongSize {
            size: file.len() as u64,
            expected,
        })
    }

    pub(crate) fn save_path(&self) -> PathBuf {
        self.0.folder.join(SAVE)
    }

    fn beside(&self, suffix: &str) -> PathBuf {
        self.0.folder.join(format!("{SAVE}{suffix}"))
    }

    fn entry(&self, id: &EntryId) -> Result<Entry, Error> {
        let list = lock(&self.0.list);
        self.entry_in(&list, id).cloned().ok_or(Error::NoEntry)
    }

    fn entry_in<'a>(&self, list: &'a [Listed], id: &EntryId) -> Option<&'a Entry> {
        list.iter().filter_map(Listed::entry).find(|e| e.id == *id)
    }

    pub(crate) fn content(&self, id: &EntryId) -> Result<Content, Error> {
        let entry = self.entry(id)?;
        let content = entry.content().map_err(Error::Damaged)?;
        Ok(match entry.kind {
            Kind::Save => Content::Save(content),
            Kind::Snapshot => Content::Snapshot(
                entry
                    .state(content)
                    .ok_or_else(|| Error::Damaged("it does not say what made it".into()))?,
            ),
        })
    }

    /// The newest entry with this save among those that are `right`, read back from the disk.
    fn holds(&self, save: &[u8], right: impl Fn(&Entry) -> bool) -> Option<EntryId> {
        let sha256 = entry::sha256(save);
        let list = lock(&self.0.list);
        let entries = list.iter().rev().filter_map(Listed::entry);
        let same: Vec<Entry> = entries
            .filter(|e| e.kind == Kind::Save && e.sha256 == sha256 && right(e))
            .cloned()
            .collect();
        drop(list);
        let good = same
            .into_iter()
            .find(|e| e.content().is_ok_and(|c| c == save));
        good.map(|e| e.id)
    }

    /// Writes an entry. It is on the disk when this returns, or nothing changed.
    pub(crate) fn add(&self, new: New) -> Result<Entry, Error> {
        let time = entry::to_the_millisecond(new.time);
        let mut disk = lock(&self.0.disk);
        // Only whoever holds the disk adds to the list.
        let order = {
            let list = lock(&self.0.list);
            let mut entries = list.iter().filter_map(Listed::entry);
            let mut later = None;
            if let Some((id, _)) = &new.from {
                if let Some(entry) = entries.clone().find(|e| e.id == *id) {
                    return Ok(entry.clone());
                }
                later = entries.find(|e| e.from.is_some() && e.time > time);
            }
            let last = || list.last().map_or(0, Listed::order).saturating_add(1);
            later.map_or_else(last, |entry| entry.order)
        };
        let sha256 = entry::sha256(new.content);
        let (id, from) = match new.from {
            Some((id, from)) => (id, Some(from)),
            None => {
                // Two devices may save the same thing at the same moment.
                let chance = RandomState::new().hash_one(order);
                let whole = entry::sha256(format!("{sha256} {time:?} {order} {chance}").as_bytes());
                let id = EntryId::parse(&whole[..32]).expect("half a sha256 is an id");
                (id, None)
            }
        };
        let path = self.0.folder.join(ENTRIES);
        let entry = Entry {
            path: path.join(format!("{order:08}-{id}.zip")),
            id,
            order,
            time,
            kind: new.kind,
            cause: new.cause,
            emulator: new.emulator.cloned(),
            from,
            sha256,
            size: new.content.len() as u64,
            screens: new.pictures.iter().map(|p| (p.width, p.height)).collect(),
            game: new.game.map(str::to_owned),
            line: new.line.map(str::to_owned),
        };
        let bytes = entry::encode(&entry, new.content, new.pictures, new.received)?;
        if let Err(e) = disk.write_atomic(&entry.path, &bytes)
            // Renamed, and only its folder did not answer: the entry is there, and another one
            // would be one too many.
            && !std::fs::read(&entry.path).is_ok_and(|there| there == bytes)
        {
            // Half a file only takes space, which may be just what is missing.
            let mut part = entry.path.into_os_string();
            part.push(PART);
            let _ = disk.remove(Path::new(&part));
            return Err(e.into());
        }
        let mut list = lock(&self.0.list);
        let new = Listed::Entry(entry.clone());
        let at = list.partition_point(|listed| listed.rank() <= new.rank());
        list.insert(at, new);
        Ok(entry)
    }

    /// Writes the entry of a save of the game, unless it has one.
    pub(crate) fn add_found(
        &self,
        found: &Found,
        emulator: Option<&Emulator>,
    ) -> Result<Option<Entry>, Error> {
        let known = if found.new {
            // Going back to an older save and making it again is news; the same one twice is not.
            let list = lock(&self.0.list);
            let mut saves = list.iter().rev().filter_map(Listed::entry);
            let last = saves.find(|e| e.kind == Kind::Save && e.from.is_none());
            last.is_some_and(|e| {
                e.cause != Cause::Unfinished && e.sha256 == entry::sha256(&found.save)
            })
        } else if found.cause == Cause::Unfinished {
            self.holds(&found.save, |_| true).is_some()
        } else {
            // The game finished what an entry holds the unfinished form of: the same bytes.
            self.holds(&found.save, |e| e.cause != Cause::Unfinished)
                .is_some()
        };
        if known {
            return Ok(None);
        }
        let mut new = New::save(found.cause, found.time, &found.save);
        new.emulator = emulator;
        new.pictures = &found.pictures;
        self.add(new).map(Some)
    }

    /// Gives an entry to whatever the game's files hold that has none. Never while a game runs.
    ///
    /// Gives back the saves whose entry could not be written, and what went wrong last.
    pub(crate) fn adopt(
        &self,
        emulator: Option<&Emulator>,
        pictures: &[Picture],
    ) -> (Vec<Found>, Option<Error>) {
        let mut left = Vec::new();
        let mut trouble = None;
        let kept = self.kept().unwrap_or_else(|e| {
            trouble = Some(Error::from(e));
            Vec::new()
        });
        // From the oldest to the newest.
        let mut files: Vec<_> = kept
            .iter()
            .map(|p| (p.clone(), Cause::Unfinished))
            .collect();
        files.push((self.beside(PREVIOUS), Cause::Saved));
        files.push((self.save_path(), Cause::Saved));
        files.push((self.beside(UNSETTLED), Cause::Unfinished));
        for (path, cause) in files {
            let (save, time) = match read_save(&path) {
                Ok(Some(found)) => found,
                Ok(None) => continue,
                Err(e) => {
                    trouble = Some(Error::from(e));
                    continue;
                }
            };
            // The finished save may be aside too, and half of one in the place of a finished one.
            let is_finished = |bytes: &[u8]| {
                let holds =
                    |path| matches!(read_save(path), Ok(Some((there, _))) if there == bytes);
                cause == Cause::Saved || holds(&self.save_path())
            };
            let cause = if is_finished(&save) && !self.went_back_to_unfinished(&save) {
                Cause::Saved
            } else {
                Cause::Unfinished
            };
            let found = Found {
                save,
                cause,
                time,
                pictures: pictures.to_vec(),
                new: false,
            };
            match self.add_found(&found, emulator) {
                Ok(_) => {
                    if kept.contains(&path) && self.holds(&found.save, |_| true).is_some() {
                        // It stays for the next time if this fails.
                        let _ = lock(&self.0.disk).remove(&path);
                    }
                }
                Err(e) => {
                    trouble = Some(e);
                    left.push(found);
                }
            }
        }
        *lock(&self.0.trouble) = trouble.as_ref().map(Error::to_string);
        (left, trouble)
    }

    /// The saves the emulation put aside, in order.
    fn kept(&self) -> io::Result<Vec<PathBuf>> {
        let prefix = format!("{SAVE}{KEPT}");
        let mut kept = Vec::new();
        for found in std::fs::read_dir(&self.0.folder)? {
            let path = found?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let number = name.strip_prefix(&prefix).map(str::parse::<u64>);
            if let Some(Ok(number)) = number {
                kept.push((number, path));
            }
        }
        kept.sort();
        Ok(kept.into_iter().map(|(_, path)| path).collect())
    }

    /// Makes `save` the one the game starts from. Everything its files hold must have an entry.
    pub(crate) fn replace(&self, save: &[u8]) -> io::Result<()> {
        let is_finished = |e: &Entry| e.cause != Cause::Unfinished;
        if self.holds(save, is_finished).is_none() && !self.went_back_to_unfinished(save) {
            // First: `game.sav` must never pass for a save the game finished.
            let path = self.0.folder.join(UNFINISHED);
            let mut known = match std::fs::read_to_string(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                known => known.unwrap_or_default(),
            };
            known.push_str(&entry::sha256(save));
            known.push('\n');
            lock(&self.0.disk).write_atomic(&path, known.as_bytes())?;
        }
        replace_save(&mut **lock(&self.0.disk), &self.save_path(), save)
    }

    /// As if the game had never saved. What its file holds must have an entry.
    pub(crate) fn remove_save(&self) -> io::Result<()> {
        lock(&self.0.disk).remove(&self.save_path())
    }

    fn went_back_to_unfinished(&self, save: &[u8]) -> bool {
        let known = std::fs::read_to_string(self.0.folder.join(UNFINISHED));
        let sha256 = entry::sha256(save);
        known.is_ok_and(|known| known.lines().any(|line| line == sha256))
    }

    /// The line that goes on when the game starts from this snapshot. `None` when another moment
    /// already followed it there.
    pub(crate) fn line_after(&self, id: &EntryId) -> Option<String> {
        let list = lock(&self.0.list);
        let mut newest = list.iter().rev().filter_map(Listed::entry);
        let line = self.entry_in(&list, id)?.line.clone()?;
        let last = newest.find(|e| e.line.as_ref() == Some(&line))?;
        (last.id == *id).then_some(line)
    }

    /// Says that a snapshot has just loaded: it is a good one.
    pub(crate) fn loaded(&self, id: &EntryId) {
        *lock(&self.0.loaded) = Some(id.clone());
        // Should this fail, only a restart forgets it.
        let path = self.0.folder.join(LAST_LOADED);
        let _ = lock(&self.0.disk).write_atomic(&path, id.to_string().as_bytes());
    }

    /// Says that the game now goes on from this entry, because it was asked to.
    pub(crate) fn chose(&self, id: &EntryId) {
        let after = lock(&self.0.list).last().map_or(0, Listed::order);
        // Should this fail, dates are all there is to tell.
        let path = self.0.folder.join(LAST_CHOSEN);
        let _ = lock(&self.0.disk).write_atomic(&path, format!("{id} {after}").as_bytes());
    }

    /// What the game last started from, or went back to. `None` when it only ever started from its
    /// own save.
    pub fn last_chosen(&self) -> Option<Chosen> {
        let chosen = std::fs::read_to_string(self.0.folder.join(LAST_CHOSEN)).ok()?;
        let (id, after) = chosen.trim().split_once(' ')?;
        Some(Chosen {
            id: EntryId::parse(id)?,
            after: after.parse().ok()?,
        })
    }

    /// Removes the automatic snapshots that got old. One that cannot be removed stays.
    pub(crate) fn thin(&self) {
        let mut disk = lock(&self.0.disk);
        let gone = {
            let list = lock(&self.0.list);
            let entries: Vec<_> = list.iter().filter_map(Listed::entry).collect();
            thin::too_many(&entries, lock(&self.0.loaded).as_ref())
        };
        // Whoever reads the list does not wait for this.
        for entry in gone {
            if disk.remove(&entry.path).is_ok() {
                let is_it = |listed: &Listed| listed.entry().is_some_and(|e| e.id == entry.id);
                lock(&self.0.list).retain(|listed| !is_it(listed));
            }
        }
    }

    /// Whether a game runs on it, or waits.
    pub fn is_playing(&self) -> bool {
        self.0.playing.load(Ordering::Acquire)
    }

    /// Whether the game has a save to start from, in the list or not.
    pub fn has_save(&self) -> Result<bool, Error> {
        Ok(self.game_save()?.is_some())
    }

    /// The save the game would start from.
    pub(crate) fn game_save(&self) -> io::Result<Option<Vec<u8>>> {
        let save = match read_save(&self.beside(UNSETTLED))? {
            None => read_save(&self.save_path())?,
            unsettled => unsettled,
        };
        Ok(save.map(|(save, _)| save))
    }

    /// Takes the game's save for a game that is about to run.
    pub(crate) fn play(&self) -> Result<Playing, Error> {
        if self.0.playing.swap(true, Ordering::AcqRel) {
            return Err(Error::Game(cartouche_emu::Error::AlreadyPlaying));
        }
        Ok(Playing(self.clone()))
    }
}

impl<'a> New<'a> {
    fn save(cause: Cause, time: SystemTime, content: &'a [u8]) -> New<'a> {
        New {
            cause,
            kind: Kind::Save,
            time,
            content,
            emulator: None,
            game: None,
            line: None,
            pictures: &[],
            from: None,
            received: None,
        }
    }

    pub fn snapshot(
        cause: Cause,
        emulator: &'a Emulator,
        state: &'a State,
        line: &'a str,
    ) -> New<'a> {
        New {
            cause,
            kind: Kind::Snapshot,
            time: SystemTime::now(),
            content: &state.data,
            emulator: Some(emulator),
            game: Some(&state.game),
            line: Some(line),
            pictures: &[],
            from: None,
            received: None,
        }
    }
}
