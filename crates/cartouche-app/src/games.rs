//! The games behind the home: those kept on the device, the player's server, and what goes on
//! between the two. Whatever may wait, for a disk or for a network, has a thread of its own; the
//! interface only reads what is there, and is woken when it changes.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use cartouche_library::{
    self as kept, Body, Download, Error, Files, Format, Key, LARGEST, Listing, NewSave, Save,
    SaveKey, Source, Vault, plain_text,
};
use cartouche_sync::Doing;
use rune::{FileHandle, Waker};

use crate::accounts::Accounts;
use crate::library::{Console, Game, Library, Place};
use crate::play::Folders;
use crate::server::{self, Accepted, Attempt, Signed};
use crate::sharing::{One, Share, Unshared};

/// The home is drawn again at most this often while games arrive: a new list costs a little, and
/// covers come by the hundred.
const BREATH: Duration = Duration::from_millis(100);
/// Coming back to the app asks the server again after this long.
const REFRESH_EVERY: Duration = Duration::from_secs(5 * 60);

/// What the home knows of the player's server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Server {
    /// None, or one that was not asked yet.
    #[default]
    Silent,
    Reached,
    Unreachable,
    /// It asks to sign in again, or the sign-in is not on this device any more.
    SignedOut,
}

/// What is known of the server for one game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Known {
    pub is_away: bool,
    /// Its last download did, and was not asked for again.
    pub has_failed: bool,
    /// What becomes of its saves.
    pub doing: Doing,
}

/// The files being added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Adding {
    pub name: String,
    /// The rank of this file, from 1.
    pub at: usize,
    pub count: usize,
    pub percent: Option<u8>,
    pub added: usize,
    /// By their names, never their paths.
    pub refused: Vec<(String, Error)>,
    pub ended: bool,
}

/// What the interface shows beside the games.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub server: Server,
    pub address: Option<String>,
    /// The system could not keep the sign-in: it ends with the app.
    pub not_kept: bool,
    /// Why the games of the device could not be read.
    pub unreadable: Option<Error>,
    pub adding: Option<Adding>,
    pub saves: Unshared,
}

#[derive(Default)]
pub(crate) struct State {
    pub library: Option<kept::Library>,
    pub source: Option<Arc<dyn Source>>,
    /// Of `source`. `None` until it is known: nothing is shared before.
    pub account: Option<String>,
    /// The sign-in to `source`, while its account is not known.
    unnamed: Option<Signed>,
    pub accounts: Accounts,
    pub look: Look,
    /// `None`: this app cannot play.
    pub folders: Option<Folders>,
    pub shared: HashMap<Key, One>,
    /// The games whose last download failed.
    undone: HashSet<Key>,
    /// The games whose saves are shared next, one after the other.
    pub to_share: VecDeque<Key>,
    pub is_sharing: bool,
    pub(crate) refreshing: bool,
    /// Something changed during the refresh: another follows.
    again: bool,
    asked: Option<Instant>,
    downloads: HashMap<Key, Download>,
    queue: VecDeque<FileHandle>,
    is_adding: bool,
    failed: Vec<Error>,
    changed: bool,
    waker: Option<Waker>,
    /// Those that write which game was played last.
    writes_played: Vec<JoinHandle<()>>,
    /// How long the disk takes to note that a game was played.
    #[cfg(test)]
    pub slow_disk: Duration,
}

struct Shared {
    folder: PathBuf,
    /// Where a file that has no path is copied before the library takes it.
    scratch: PathBuf,
    vault: Arc<dyn Vault>,
    /// Held to change who is signed in, or what the vault holds of it.
    signing: Mutex<()>,
    state: Mutex<State>,
    pages: Arc<Pages>,
}

/// The lists of games on their way to the home, made off its thread.
#[derive(Default)]
struct Pages {
    state: Mutex<Page>,
    told: Condvar,
}

#[derive(Default)]
struct Page {
    is_old: bool,
    ended: bool,
    /// By the player. On a slow network the library only ends them later: the home does not wait.
    stopped: HashSet<Key>,
    new: Option<Library>,
}

impl State {
    /// What this source said, for the home, unless there is another one since.
    fn answered(&mut self, source: &Arc<dyn Source>, answer: Result<(), Error>) {
        if !(self.source.as_ref()).is_some_and(|now| Arc::ptr_eq(now, source)) {
            return;
        }
        self.look.server = match answer {
            Ok(()) => Server::Reached,
            Err(Error::SignedOut) => Server::SignedOut,
            Err(error @ (Error::DiskFull | Error::Disk(_))) => {
                self.failed.push(error);
                Server::Reached
            }
            Err(_) => Server::Unreachable,
        };
    }
}

/// A clone is another handle on the same games.
#[derive(Clone)]
pub struct Games(Arc<Shared>);

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Shared {
    fn drop(&mut self) {
        lock(&self.pages.state).ended = true;
        self.pages.told.notify_all();
    }
}

impl Pages {
    fn is_old(&self) {
        lock(&self.state).is_old = true;
        self.told.notify_all();
    }

    /// Makes a new list each time the last one is old, for as long as there is a home.
    fn follow(&self, library: &kept::Library, folders: Option<&Folders>, waker: &Waker) {
        let mut brought = HashMap::new();
        loop {
            let waits = |page: &mut Page| !page.is_old && !page.ended;
            let page = self.told.wait_while(lock(&self.state), waits);
            let mut page = page.unwrap_or_else(PoisonError::into_inner);
            if page.ended {
                return;
            }
            page.is_old = false;
            let stopped = page.stopped.clone();
            drop(page);
            let new = shown(library, folders, &stopped, &mut brought);
            lock(&self.state).new = Some(new);
            waker();
            thread::sleep(BREATH);
        }
    }
}

/// `brought` is how much of each game was there the last time: a download that goes on counts from
/// zero until the server answers, and the home must not say that all is lost.
fn shown(
    library: &kept::Library,
    folders: Option<&Folders>,
    stopped: &HashSet<Key>,
    brought: &mut HashMap<Key, u64>,
) -> Library {
    // Where its saves are: they hold the picture of its last moment.
    let saves = |game: &kept::Game| {
        game.last_played?;
        crate::sharing::folder_of(game, folders?)
    };
    let mut game = |game: kept::Game| Game {
        picture: saves(&game),
        key: Some(game.key),
        title: game.title,
        console: match game.console {
            kept::Console::Gba => Console::Gba,
            kept::Console::Ds => Console::Ds,
        },
        cover: game.cover,
        logo: game.logo,
        last_played: game.last_played,
        place: match game.place {
            kept::Place::OnDevice { file, .. } => Place::OnDevice(Some(file)),
            kept::Place::Elsewhere {
                progress,
                downloading,
            } => {
                let done = match brought.get(&game.key) {
                    Some(before) if downloading && progress.done == 0 => *before,
                    _ => progress.done,
                };
                brought.insert(game.key, done);
                Place::Elsewhere {
                    done,
                    total: progress.total,
                    downloading: downloading && !stopped.contains(&game.key),
                }
            }
        },
    };
    Library::new(library.games().into_iter().map(&mut game).collect())
}

impl Games {
    /// The library in `folder`, which is its own. `scratch` is one that may be emptied. Nothing is
    /// read before the app starts.
    pub fn new(folder: PathBuf, scratch: PathBuf, vault: Arc<dyn Vault>) -> Self {
        Games(Arc::new(Shared {
            folder,
            scratch: scratch.join("adding"),
            vault,
            signing: Mutex::default(),
            state: Mutex::default(),
            pages: Arc::default(),
        }))
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    /// Changes the state, and wakes the interface.
    pub(crate) fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let done = change(&mut state);
        state.changed = true;
        let waker = state.waker.clone();
        drop(state);
        if let Some(waker) = waker {
            waker();
        }
        done
    }

    /// Reads the games of the device, then asks the server of the last sign-in.
    pub(crate) fn start(&self, waker: Waker) {
        self.state().waker = Some(waker.clone());
        let games = self.clone();
        thread::spawn(move || {
            // What a copy left when the app was killed.
            let _ = fs::remove_dir_all(&games.0.scratch);
            let library = match kept::Library::open(&games.0.folder) {
                Ok(library) => library,
                Err(error) => {
                    games.change(|state| state.look.unreadable = Some(error));
                    return;
                }
            };
            let pages = games.0.pages.clone();
            let old = pages.clone();
            library.on_change(move || old.is_old());
            pages.is_old();
            let read = library.clone();
            let folders = games.state().folders.clone();
            thread::spawn(move || pages.follow(&read, folders.as_ref(), &waker));
            let has_queue = games.change(|state| {
                state.look.unreadable = None;
                state.library = Some(library.clone());
                !state.queue.is_empty()
            });
            if has_queue {
                games.add(Vec::new());
            }
            // The vault may ask the player something, and take as long as they do.
            match server::open(&games.0.vault) {
                Ok(Some(signed)) => games.has(signed),
                // The sign-in was not kept: the games it brought are still listed.
                Ok(None) | Err(_) => {
                    let elsewhere =
                        |game: &kept::Game| matches!(game.place, kept::Place::Elsewhere { .. });
                    if library.games().iter().any(elsewhere) {
                        games.change(|state| {
                            // The player may have been faster.
                            if state.source.is_none() {
                                state.look.server = Server::SignedOut;
                            }
                        });
                    }
                }
            }
        });
    }

    /// Tries again to read a folder that could not be.
    pub(crate) fn start_again(&self) {
        let waker = self.state().waker.clone();
        if let Some(waker) = waker {
            self.start(waker);
        }
    }

    /// Whether anything but the games changed since the last call.
    pub(crate) fn take_changed(&self) -> bool {
        std::mem::take(&mut self.state().changed)
    }

    /// The games, when they changed since the last call.
    pub(crate) fn take_library(&self) -> Option<Library> {
        lock(&self.0.pages.state).new.take()
    }

    /// The downloads that failed since the last call.
    pub(crate) fn take_failed(&self) -> Vec<Error> {
        std::mem::take(&mut self.state().failed)
    }

    pub(crate) fn look(&self) -> Look {
        let state = self.state();
        Look {
            saves: Unshared::of(state.shared.values()),
            ..state.look.clone()
        }
    }

    /// What goes on between this game and the server.
    pub(crate) fn known_of(&self, key: &Key) -> Known {
        let state = self.state();
        Known {
            is_away: state.look.server == Server::Unreachable,
            has_failed: state.undone.contains(key),
            doing: (state.shared.get(key)).map_or(Doing::Nothing, One::doing),
        }
    }

    /// The saves of this game, for whoever plays it.
    pub(crate) fn share_of(&self, key: Key) -> Share {
        Share::new(self.clone(), key)
    }

    pub(crate) fn sign_in(&self, address: String, waker: Waker) -> Attempt {
        Attempt::start(address, self.0.vault.clone(), waker)
    }

    /// Takes the server the player signed in to, and keeps the sign-in.
    pub(crate) fn signed_in(&self, accepted: Accepted) {
        let games = self.clone();
        self.change(|state| state.look.server = Server::Silent);
        thread::spawn(move || {
            let not_kept = {
                let _signing = lock(&games.0.signing);
                games.0.vault.write(&accepted.secret).is_err()
            };
            games.change(|state| state.look.not_kept = not_kept);
            games.has(accepted.signed);
        });
    }

    /// The player read that their sign-in is not kept.
    pub(crate) fn not_kept_is_read(&self) {
        self.change(|state| state.look.not_kept = false);
    }

    pub(crate) fn has(&self, signed: Signed) {
        {
            let _signing = lock(&self.0.signing);
            self.takes(signed);
        }
        self.refresh();
    }

    fn takes(&self, signed: Signed) {
        self.turn_to(&signed);
        self.change(|state| {
            let account = signed.account();
            let is_another = state.account != account;
            for one in state.shared.values_mut() {
                one.has_new_source(is_another);
            }
            state.source = Some(signed.source.clone());
            state.look.address = Some(signed.address.clone());
            state.unnamed = account.is_none().then_some(signed);
            state.account = account;
        });
    }

    /// Asks the server whose the account is, when that is not known yet. Without an answer it is
    /// asked again at the next refresh.
    fn ask_account(&self) {
        let Some(signed) = self.state().unnamed.clone() else {
            return;
        };
        if signed.ask_account().is_err() {
            return;
        }
        let _signing = lock(&self.0.signing);
        // The player may have signed in elsewhere meanwhile.
        if self.state().is_from(&signed.source) {
            // Should the vault refuse it, it is asked again at the next launch.
            let _ = signed.keep_account(&self.0.vault);
            self.takes(signed);
        }
    }

    /// Asks the server for its games. What it says is only for the home: without an answer
    /// everything stays.
    pub(crate) fn refresh(&self) {
        {
            let mut state = self.state();
            if state.library.is_none() || state.source.is_none() {
                return;
            }
            if state.refreshing {
                state.again = true;
                return;
            }
            state.refreshing = true;
        }
        let games = self.clone();
        thread::spawn(move || while games.refresh_once() {});
    }

    /// Returns whether it has to be done again.
    fn refresh_once(&self) -> bool {
        let (library, source) = {
            let mut state = self.state();
            state.again = false;
            state.asked = Some(Instant::now());
            let (Some(library), Some(source)) = (&state.library, &state.source) else {
                state.refreshing = false;
                return false;
            };
            (library.clone(), source.clone())
        };
        self.ask_account();
        let mut refreshed = library.refresh_list(&*source).map(drop);
        if refreshed.is_ok() {
            // It is there, however long the covers take.
            self.change(|state| state.answered(&source, Ok(())));
            refreshed = library.refresh_covers(&*source);
        }
        let again = self.change(|state| {
            state.answered(&source, refreshed);
            state.refreshing = state.again;
            state.again
        });
        // Even without an answer: what waits here is to be said.
        self.share_everything();
        again
    }

    /// The app is in front again, or there is a network again.
    pub(crate) fn is_back(&self) {
        let is_due = {
            let state = self.state();
            let long_ago = |asked: Instant| asked.elapsed() >= REFRESH_EVERY;
            match state.look.server {
                Server::Unreachable => true,
                // Asking again would only say it again.
                Server::SignedOut => return,
                _ => state.unnamed.is_some() || state.asked.is_none_or(long_ago),
            }
        };
        if is_due {
            self.refresh();
        } else {
            self.share_what_matters();
        }
    }

    /// Brings a game to the device, going on from what is already there. Returns false when no
    /// server is there to give it.
    pub(crate) fn download(&self, key: Key) -> bool {
        let (library, source) = {
            let state = self.state();
            let signed_out = state.look.server == Server::SignedOut;
            match (&state.library, &state.source) {
                (Some(library), Some(source)) if !signed_out => (library.clone(), source.clone()),
                _ => return false,
            }
        };
        let download = library.download(source, &key);
        {
            let mut state = self.state();
            state.downloads.insert(key, download.clone());
            state.undone.remove(&key);
        }
        lock(&self.0.pages.state).stopped.remove(&key);
        self.0.pages.is_old();
        let games = self.clone();
        thread::spawn(move || {
            let result = download.wait();
            games.change(|state| {
                // Another may already have taken its place.
                let has_ended = |kept: &Download| kept.result().is_some();
                if state.downloads.get(&key).is_some_and(has_ended) {
                    state.downloads.remove(&key);
                }
                if !matches!(result, Ok(()) | Err(Error::Stopped)) {
                    state.undone.insert(key);
                }
                match result {
                    Ok(()) | Err(Error::Stopped) => {}
                    Err(Error::SignedOut) => state.look.server = Server::SignedOut,
                    Err(error) => state.failed.push(error),
                }
            });
        });
        true
    }

    /// Stops a download; the next one goes on from there.
    pub(crate) fn stop(&self, key: &Key) {
        if let Some(download) = self.state().downloads.get(key) {
            download.stop();
        }
        lock(&self.0.pages.state).stopped.insert(*key);
        self.0.pages.is_old();
    }

    /// Remembers that a game was played until now. The home knows it at once; the disk is written on
    /// a thread, which [`Games::played_is_written`] waits for.
    pub(crate) fn was_played(&self, key: Key) {
        let Some(library) = self.state().library.clone() else {
            return;
        };
        // One the library does not know has nothing to resume.
        if library.set_played(&key, SystemTime::now()).is_err() {
            return;
        }
        let mut state = self.state();
        #[cfg(test)]
        let slow_disk = state.slow_disk;
        state.writes_played.retain(|write| !write.is_finished());
        state.writes_played.push(thread::spawn(move || {
            #[cfg(test)]
            thread::sleep(slow_disk);
            // Only the order of the home depends on it, and whatever is written next holds it too.
            let _ = library.write();
        }));
    }

    /// Before the program ends: the next launch must find which game to resume.
    pub(crate) fn played_is_written(&self) {
        let writes = std::mem::take(&mut self.state().writes_played);
        for write in writes {
            let _ = write.join();
        }
    }

    /// Copies the files the player picked, one after the other, after those already waiting.
    pub(crate) fn add(&self, files: Vec<FileHandle>) {
        let starts = self.change(|state| {
            state.look.adding.take_if(|adding| adding.ended);
            let adding = state.look.adding.get_or_insert_default();
            adding.count += files.len();
            state.queue.extend(files);
            let starts = state.library.is_some() && !state.is_adding;
            state.is_adding |= starts;
            starts
        });
        if starts {
            let games = self.clone();
            thread::spawn(move || while games.add_next() {});
        }
    }

    /// The player read what became of their files.
    pub(crate) fn added_is_read(&self) {
        self.change(|state| state.look.adding.take_if(|adding| adding.ended));
    }

    /// Returns whether there was a file to add.
    fn add_next(&self) -> bool {
        let next = self.change(|state| {
            let file = state.queue.pop_front();
            state.is_adding = file.is_some();
            let adding = state.look.adding.get_or_insert_default();
            match &file {
                Some(file) => {
                    adding.name = plain_text(file.name());
                    adding.at += 1;
                    adding.percent = None;
                }
                None => adding.ended = true,
            }
            file.zip(state.library.clone())
        });
        let Some((file, library)) = next else {
            return false;
        };
        let result = self.add_file(&library, &file);
        self.change(|state| {
            let adding = state.look.adding.get_or_insert_default();
            match result {
                Ok(()) => adding.added += 1,
                Err(error) => adding.refused.push((adding.name.clone(), error)),
            }
        });
        true
    }

    fn add_file(&self, library: &kept::Library, file: &FileHandle) -> Result<(), Error> {
        // Before anything is copied: a film picked by mistake is not.
        let format = Format::of(file.name());
        let format = format.ok_or(Error::NotAGame("it is not a .gba, .nds or .zip file"))?;
        let size = file.size();
        if size.is_some_and(|size| size > format.largest()) {
            return Err(Error::NotAGame("it is larger than any DS card"));
        }
        // What a document of Android goes through twice: out of its provider, into the library.
        let passes = if file.path().is_some() { 1 } else { 2 };
        let tell = self.teller(size.unwrap_or_default() * passes);
        let result = match file.path() {
            Some(path) => add_path(library, path, tell),
            None => self
                .copy(file, format, &tell)
                .and_then(|copy| add_path(library, &copy, tell)),
        };
        if file.path().is_none() {
            let _ = fs::remove_dir_all(&self.0.scratch);
        }
        result
    }

    /// What hears how many bytes were read, out of `total`, and shows it at each percent.
    fn teller(&self, total: u64) -> Tell {
        let games = self.clone();
        let (done, told) = (AtomicU64::new(0), AtomicU64::new(u64::MAX));
        Arc::new(move |read| {
            let done = done.fetch_add(read, Ordering::Relaxed) + read;
            let Some(percent) = (done * 100).checked_div(total) else {
                return;
            };
            if told.swap(percent, Ordering::Relaxed) != percent {
                games.change(|state| {
                    if let Some(adding) = &mut state.look.adding {
                        adding.percent = Some(percent.min(100) as u8);
                    }
                });
            }
        })
    }

    /// Copies a file that has no path to one that has, under the same name: the game takes its
    /// title from it.
    fn copy(&self, file: &FileHandle, format: Format, tell: &Tell) -> Result<PathBuf, Error> {
        fs::create_dir_all(&self.0.scratch)?;
        let copy = self.0.scratch.join(file_name(file.name(), format));
        let mut from = file.reader()?.take(LARGEST.max(format.largest()) + 1);
        let mut to = File::create(&copy)?;
        let mut buffer = vec![0; 256 * 1024];
        loop {
            let read = match from.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            to.write_all(&buffer[..read])?;
            tell(read as u64);
        }
        Ok(copy)
    }
}

/// The name another app gave to a file, fit for one of ours.
fn file_name(name: &str, format: Format) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    format!("{}.{}", safe_name(stem), format.extension())
}

/// A name every system takes for a file.
pub(crate) fn safe_name(stem: &str) -> String {
    let safe = |c: char| if "/\\:*?\"<>|".contains(c) { ' ' } else { c };
    let stem: String = plain_text(stem).chars().map(safe).collect();
    // A name holds 255 bytes, and a character takes up to 4.
    stem.chars().take(60).collect()
}

fn add_path(library: &kept::Library, path: &Path, tell: Tell) -> Result<(), Error> {
    let files = Files::new([path.to_owned()]);
    let added = library.add(&Counted { files, tell })?;
    added.into_iter().try_for_each(|file| file.result.map(drop))
}

type Tell = Arc<dyn Fn(u64) + Send + Sync>;

/// The files, and who hears how much of them is read.
struct Counted {
    files: Files,
    tell: Tell,
}

struct CountedBytes {
    bytes: Box<dyn Read + Send>,
    tell: Tell,
}

impl Read for CountedBytes {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.bytes.read(buffer)?;
        (self.tell)(read as u64);
        Ok(read)
    }
}

impl Source for Counted {
    fn list(&self) -> Result<Listing, Error> {
        self.files.list()
    }

    fn game(&self, game: &Key, from: u64) -> Result<Body, Error> {
        let body = self.files.game(game, from)?;
        Ok(Body {
            from: body.from,
            bytes: Box::new(CountedBytes {
                bytes: body.bytes,
                tell: self.tell.clone(),
            }),
        })
    }

    fn cover(&self, game: &Key) -> Result<Vec<u8>, Error> {
        self.files.cover(game)
    }

    fn saves(&self, game: &Key) -> Result<Vec<Save>, Error> {
        self.files.saves(game)
    }

    fn save(&self, game: &Key, save: &SaveKey) -> Result<Vec<u8>, Error> {
        self.files.save(game, save)
    }

    fn send_save(&self, game: &Key, save: &NewSave) -> Result<Save, Error> {
        self.files.send_save(game, save)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_given_by_another_app_stays_in_our_folder() {
        assert_eq!(
            file_name("../../Comet Drift.GBA", Format::Gba),
            ".. .. Comet Drift.gba"
        );
        let long = format!("{}.zip", "é".repeat(400));
        assert!(file_name(&long, Format::Zip).len() < 255);
    }
}
