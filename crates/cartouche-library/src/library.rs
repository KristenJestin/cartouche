use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::disk::{self, PART};
use crate::download::{Download, fetch};
use crate::picture;
use crate::rom::{self, Console, Format, Rom};
use crate::source::{Listed, Refused, Source};
use crate::{Error, GameId, Key, Progress, Sha1};

const INDEX: &str = "library.json";
const GAMES: &str = "games";
const COVERS: &str = "covers";
const LOGOS: &str = "logos";
/// How many logos in a row may fail to arrive before the others are left for the next time.
const FAILED_LOGOS: usize = 3;
/// What a source may give for a logo, before it is reduced.
const LARGEST_LOGO: usize = 16 << 20;
/// How many covers in a row may fail before the source is left alone.
const FAILED_COVERS: usize = 3;
/// Larger than any cover a server keeps, small enough for a phone's memory.
const LARGEST_COVER: usize = 16 << 20;

/// The games of the device, and those a source could bring. It lives in a folder of its own:
///
/// - `library.json`: what is known of each game;
/// - `games/<sha256 of the game>.<gba, nds or zip>`: whole games, checked;
/// - `games/<key>.part`: a download that is not finished;
/// - `covers/<what the source calls this version of it>.<png, jpg or webp>`;
/// - `logos/<what the source calls this version of it>.png`, reduced to what a screen needs.
///
/// No name given by a source is ever the name of a file. A clone is another handle on the same
/// library.
#[derive(Clone)]
pub struct Library(Arc<Shared>);

struct Shared {
    folder: PathBuf,
    state: Mutex<State>,
    /// Held while the index is written, so that `state` never waits for the disk.
    writing: Mutex<()>,
    on_change: Mutex<Option<OnChange>>,
}

type OnChange = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct State {
    entries: Vec<Entry>,
    /// What cut downloads left.
    parts: HashMap<Key, u64>,
    running: HashMap<Key, Download>,
    /// The versions of covers that failed last time: asked for after the others.
    failed_covers: HashSet<Key>,
    /// The same of logos.
    failed_logos: HashSet<Key>,
}

/// A game as the interface sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    /// The same for ever, the game on the device or not.
    pub key: Key,
    pub title: String,
    pub console: Console,
    /// An image on the device.
    pub cover: Option<PathBuf>,
    /// A PNG on the device, on a transparent ground, fit for a screen. Without one the game goes
    /// by its title.
    pub logo: Option<PathBuf>,
    pub last_played: Option<SystemTime>,
    pub place: Place,
    /// What the source of the last [`Library::refresh`] calls it, to ask it for its saves. `None`
    /// when that source does not have it.
    pub listed: Option<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    OnDevice {
        /// What the emulator opens.
        file: PathBuf,
        /// What the saves belong to.
        game: GameId,
    },
    /// The source has it, and [`Library::download`] brings it.
    Elsewhere {
        /// What is already here.
        progress: Progress,
        downloading: bool,
    },
}

/// What a [`Library::refresh`] that had its list did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refreshed {
    /// The files Cartouche does not play.
    pub refused: Vec<Refused>,
    /// What stopped the covers before the last one, if anything did: the next refresh goes on. A
    /// cover that failed alone is not said.
    pub covers: Result<(), Error>,
}

/// What became of a file given to [`Library::add`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    /// To be shown, never a path.
    pub name: String,
    pub result: Result<Key, Error>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    key: Key,
    title: String,
    console: Console,
    /// Every key a source ever gave it.
    keys: BTreeSet<Key>,
    listed: Option<Listed>,
    local: Option<Local>,
    cover: Option<Cover>,
    /// The version of the logo kept.
    logo: Option<Key>,
    /// The version that was no picture, or too large: it is not fetched again.
    no_logo: Option<Key>,
    /// In seconds since 1970.
    last_played: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Local {
    game: GameId,
    format: Format,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Cover {
    version: Key,
    image: Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Image {
    Png,
    Jpg,
    Webp,
}

#[derive(Serialize)]
struct Index {
    games: Vec<Entry>,
}

/// The index as it is on the disk: each game is read by itself.
#[derive(Deserialize)]
struct Written {
    games: Vec<serde_json::Value>,
}

/// The games of an index, and whether that is all of them.
fn read_index(bytes: &[u8]) -> (Vec<Entry>, bool) {
    let Ok(written) = serde_json::from_slice::<Written>(bytes) else {
        return (Vec::new(), false);
    };
    let count = written.games.len();
    let games = written.games.into_iter();
    let games: Vec<Entry> = games
        .filter_map(|game| serde_json::from_value(game).ok())
        .collect();
    let is_whole = games.len() == count;
    (games, is_whole)
}

/// Keeps an index that could not be read, beside those kept before it.
fn set_aside(folder: &Path, bytes: &[u8]) -> Result<(), Error> {
    let names = (2..).map(|n| format!("library.broken-{n}"));
    for name in std::iter::once("library.broken".to_owned()).chain(names) {
        let aside = folder.join(name);
        if !aside.try_exists()? {
            disk::write_atomic(&aside, bytes)?;
            break;
        }
    }
    Ok(())
}

impl Local {
    fn file_name(&self) -> String {
        format!("{}.{}", self.game, self.format.extension())
    }

    fn of(file_name: &str) -> Option<Local> {
        let (game, _) = file_name.split_once('.')?;
        let local = Local {
            game: game.parse().ok()?,
            format: Format::of(file_name)?,
        };
        (local.file_name() == file_name).then_some(local)
    }
}

impl Cover {
    fn file_name(&self) -> String {
        let extension = match self.image {
            Image::Png => "png",
            Image::Jpg => "jpg",
            Image::Webp => "webp",
        };
        format!("{}.{extension}", self.version)
    }
}

impl Image {
    const ALL: [Image; 3] = [Image::Png, Image::Jpg, Image::Webp];

    /// From its first bytes: what a server says of a file is only what it says.
    fn of(bytes: &[u8]) -> Option<Image> {
        match bytes {
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', ..] => Some(Image::Png),
            [0xFF, 0xD8, 0xFF, ..] => Some(Image::Jpg),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Image::Webp),
            _ => None,
        }
    }
}

impl Entry {
    fn new(key: Key, title: String, console: Console) -> Self {
        Entry {
            key,
            title,
            console,
            keys: BTreeSet::from([key]),
            listed: None,
            local: None,
            cover: None,
            logo: None,
            no_logo: None,
            last_played: None,
        }
    }

    fn holds(&self, content: &Sha1) -> bool {
        self.keys.contains(&Key::of_content(content))
    }
}

impl State {
    fn entry(&mut self, key: &Key) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.key == *key)
    }

    /// The key of the entry a source means, whatever it called it before.
    fn known(&self, listed: &Listed) -> Option<Key> {
        let is = |entry: &&Entry| {
            entry.keys.contains(&listed.key) || listed.sha1.is_some_and(|sha1| entry.holds(&sha1))
        };
        self.entries.iter().find(is).map(|entry| entry.key)
    }

    /// The game of `key` is on the device. If another entry was the same game all along, the two
    /// become one, whose key is returned.
    fn put(&mut self, key: Key, title: &str, rom: &Rom, local: Local) -> Key {
        let own = self.entries.iter().position(|entry| entry.key == key);
        let mut own = match own {
            Some(own) => self.entries.remove(own),
            None => Entry::new(key, title.to_owned(), rom.console),
        };
        own.keys.insert(Key::of_content(&rom.sha1));
        own.console = rom.console;
        if let Some(twin) = self.entries.iter_mut().find(|entry| entry.holds(&rom.sha1)) {
            twin.keys.append(&mut own.keys);
            twin.listed = twin.listed.take().or(own.listed);
            twin.cover = twin.cover.or(own.cover);
            twin.logo = twin.logo.or(own.logo);
            twin.no_logo = twin.no_logo.or(own.no_logo);
            twin.last_played = twin.last_played.max(own.last_played);
            twin.local = twin.local.or(Some(local));
            return twin.key;
        }
        own.local = Some(local);
        self.entries.push(own);
        key
    }

    /// Takes a new list from the source in place of the last one. What is on the device stays.
    fn list(&mut self, listed: Vec<Listed>) {
        let mut places = HashMap::new();
        for (place, entry) in self.entries.iter_mut().enumerate() {
            entry.listed = None;
            places.extend(entry.keys.iter().map(|key| (*key, place)));
        }
        for listed in listed {
            let content = listed.sha1.map(|sha1| Key::of_content(&sha1));
            let known = [Some(listed.key), content].into_iter().flatten();
            let place = known.filter_map(|key| places.get(&key)).next();
            let place = place.copied().unwrap_or_else(|| {
                let entry = Entry::new(listed.key, listed.title.clone(), listed.console);
                self.entries.push(entry);
                self.entries.len() - 1
            });
            places.insert(listed.key, place);
            let entry = &mut self.entries[place];
            entry.keys.insert(listed.key);
            // The same game twice in the source is one game.
            if entry.listed.is_none() {
                entry.title.clone_from(&listed.title);
                if entry.local.is_none() {
                    entry.console = listed.console;
                }
                entry.listed = Some(listed);
            }
        }
        let running = &self.running;
        self.entries.retain(|entry| {
            entry.listed.is_some()
                || entry.local.is_some()
                || entry.last_played.is_some()
                || running.contains_key(&entry.key)
        });
    }
}

impl Library {
    /// Reads what the folder holds, or starts a new library in it. It asks nothing of the network.
    pub fn open(folder: &Path) -> Result<Library, Error> {
        fs::create_dir_all(folder.join(GAMES))?;
        fs::create_dir_all(folder.join(COVERS))?;
        fs::create_dir_all(folder.join(LOGOS))?;
        let index = folder.join(INDEX);
        let (entries, is_whole) = match fs::read(&index) {
            Ok(bytes) => {
                let (entries, is_whole) = read_index(&bytes);
                if !is_whole {
                    set_aside(folder, &bytes)?;
                }
                (entries, is_whole)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), true),
            Err(error) => return Err(error.into()),
        };
        let before = entries.clone();
        let mut state = State {
            entries,
            ..State::default()
        };
        // What no game wants may belong to one that could not be read: it stays, this time.
        find_games(&folder.join(GAMES), &mut state, is_whole)?;
        if is_whole {
            clean_pictures(&folder.join(COVERS), &state.covers())?;
            clean_pictures(&folder.join(LOGOS), &state.logos())?;
        }
        let changed = !is_whole || state.entries != before;
        let library = Library(Arc::new(Shared {
            folder: folder.to_owned(),
            state: Mutex::new(state),
            writing: Mutex::new(()),
            on_change: Mutex::new(None),
        }));
        if changed {
            library.write()?;
        }
        Ok(library)
    }

    /// What to call when [`Library::games`] changes, from any thread: it wakes the interface, and
    /// does nothing long.
    pub fn on_change(&self, call: impl Fn() + Send + Sync + 'static) {
        *lock(&self.0.on_change) = Some(Arc::new(call));
    }

    /// The games to show, by title. It reads the memory only.
    pub fn games(&self) -> Vec<Game> {
        let state = self.state();
        let mut games: Vec<Game> = state
            .entries
            .iter()
            .filter_map(|entry| self.shown(&state, entry))
            .collect();
        games.sort_by_cached_key(|game| (game.title.to_lowercase(), game.key));
        games
    }

    /// Asks the source for its list, then for the covers and logos that are missing. When it does not
    /// answer, everything stays as it was, and that is the error.
    ///
    /// It waits for the network: not from the thread of the interface.
    pub fn refresh(&self, source: &dyn Source) -> Result<Refreshed, Error> {
        let refused = self.refresh_list(source)?;
        let covers = self.refresh_covers(source);
        Ok(Refreshed { refused, covers })
    }

    /// The first half of [`Library::refresh`]. Returns the files Cartouche does not play.
    pub fn refresh_list(&self, source: &dyn Source) -> Result<Vec<Refused>, Error> {
        let listing = source.list()?;
        self.state().list(listing.games);
        self.write()?;
        self.changed();
        Ok(listing.refused)
    }

    /// The second one, which takes as long as there are covers: see [`Refreshed::covers`]. The
    /// logos follow them. A logo that does not come is not said: only what stops the device from
    /// keeping it.
    pub fn refresh_covers(&self, source: &dyn Source) -> Result<(), Error> {
        let covers = self.fetch_covers(source);
        let covers = covers.and_then(|()| self.fetch_logos(source));
        let written = self.write();
        covers.and(written)
    }

    /// Copies every game of the source to the device, one after the other: the files the player
    /// picked. The source is not remembered.
    ///
    /// It reads whole files: not from the thread of the interface.
    pub fn add(&self, source: &dyn Source) -> Result<Vec<Added>, Error> {
        let listing = source.list()?;
        let refused = listing.refused.into_iter().map(|refused| Added {
            name: refused.name,
            result: Err(refused.why),
        });
        let mut added: Vec<Added> = refused.collect();
        for listed in listing.games {
            let name = listed.title.clone();
            let key = self.state().known(&listed).unwrap_or(listed.key);
            let result = match self.start(key, listed.size) {
                Start::OnDevice => Ok(key),
                Start::Running(download) => download.wait().map(|()| key),
                Start::New(download, stopped) => {
                    self.bring(source, key, &listed, &download, stopped.as_ref())
                }
            };
            added.push(Added { name, result });
        }
        Ok(added)
    }

    /// Brings a game to the device, on a thread of its own, going on from what an earlier try left.
    /// A second call while it runs gives the same download; one after [`Download::stop`] gives a new
    /// one, which starts when the first has ended.
    pub fn download(&self, source: Arc<dyn Source>, key: &Key) -> Download {
        let key = *key;
        let listed = self
            .state()
            .entry(&key)
            .and_then(|entry| entry.listed.clone());
        let Some(listed) = listed else {
            let is_here = |entry: &mut Entry| entry.local.is_some();
            let is_here = self.state().entry(&key).is_some_and(is_here);
            return Download::ended(if is_here {
                Ok(())
            } else {
                Err(Error::NotFound)
            });
        };
        match self.start(key, listed.size) {
            Start::OnDevice => Download::ended(Ok(())),
            Start::Running(download) => download,
            Start::New(download, stopped) => {
                let (library, running) = (self.clone(), download.clone());
                thread::spawn(move || {
                    // Its result is in `running`.
                    let _ = library.bring(&*source, key, &listed, &running, stopped.as_ref());
                });
                download
            }
        }
    }

    /// Remembers that a game was played, in the memory only: [`Library::games`] says it at once,
    /// and [`Library::write`] keeps it for the next time.
    pub fn set_played(&self, key: &Key, when: SystemTime) -> Result<(), Error> {
        let since = when.duration_since(UNIX_EPOCH).unwrap_or_default();
        self.state().entry(key).ok_or(Error::NotFound)?.last_played = Some(since.as_secs());
        self.changed();
        Ok(())
    }

    /// Writes what is known of the games. It waits for the disk: not from the thread of the
    /// interface.
    pub fn write(&self) -> Result<(), Error> {
        let _writing = lock(&self.0.writing);
        let index = Index {
            games: self.state().entries.clone(),
        };
        let bytes = serde_json::to_vec(&index).map_err(|_| Error::Disk(io::ErrorKind::Other))?;
        Ok(disk::write_atomic(&self.0.folder.join(INDEX), &bytes)?)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    fn changed(&self) {
        let call = lock(&self.0.on_change).clone();
        if let Some(call) = call {
            call();
        }
    }

    fn game_file(&self, local: &Local) -> PathBuf {
        self.0.folder.join(GAMES).join(local.file_name())
    }

    fn part_file(&self, key: &Key) -> PathBuf {
        self.0.folder.join(GAMES).join(format!("{key}.{PART}"))
    }

    fn cover_file(&self, cover: &Cover) -> PathBuf {
        self.0.folder.join(COVERS).join(cover.file_name())
    }

    fn logo_file(&self, version: &Key) -> PathBuf {
        self.0.folder.join(LOGOS).join(format!("{version}.png"))
    }

    fn shown(&self, state: &State, entry: &Entry) -> Option<Game> {
        let place = match (&entry.local, &entry.listed) {
            (Some(local), _) => Place::OnDevice {
                file: self.game_file(local),
                game: local.game,
            },
            (None, Some(listed)) => {
                let running = state.running.get(&entry.key);
                Place::Elsewhere {
                    progress: running.map_or_else(
                        || Progress {
                            done: state.parts.get(&entry.key).copied().unwrap_or_default(),
                            total: listed.size,
                        },
                        Download::progress,
                    ),
                    downloading: running.is_some(),
                }
            }
            // Only remembered: neither here nor in the source.
            (None, None) => return None,
        };
        let played = |seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds));
        Some(Game {
            key: entry.key,
            title: entry.title.clone(),
            console: entry.console,
            cover: entry.cover.map(|cover| self.cover_file(&cover)),
            logo: entry.logo.map(|version| self.logo_file(&version)),
            last_played: entry.last_played.and_then(played),
            place,
            listed: entry.listed.as_ref().map(|listed| listed.key),
        })
    }

    fn start(&self, key: Key, size: u64) -> Start {
        let mut state = self.state();
        if state.entry(&key).is_some_and(|entry| entry.local.is_some()) {
            return Start::OnDevice;
        }
        let stopped = match state.running.get(&key) {
            Some(running) if !running.is_stopped() => return Start::Running(running.clone()),
            stopped => stopped.cloned(),
        };
        let download = match &stopped {
            Some(stopped) => Download::after(size, stopped),
            None => Download::new(size),
        };
        state.running.insert(key, download.clone());
        Start::New(download, stopped)
    }

    /// Does a download from its start to its end, and returns the key the game has then. `stopped`
    /// still writes the same file: it is waited for.
    fn bring(
        &self,
        source: &dyn Source,
        key: Key,
        listed: &Listed,
        download: &Download,
        stopped: Option<&Download>,
    ) -> Result<Key, Error> {
        let part = self.part_file(&key);
        let brought = if stopped.is_some_and(|stopped| stopped.wait().is_ok()) {
            // It was asked to stop too late: the game is here.
            Ok(self.state().known(listed).unwrap_or(key))
        } else if download.is_stopped() {
            Err(Error::Stopped)
        } else {
            fetch(source, listed, &part, download, &|| self.changed())
                .and_then(|rom| self.keep(key, listed, &rom, &part))
        };
        {
            let mut state = self.state();
            // Another may already wait in its place.
            if state
                .running
                .get(&key)
                .is_some_and(|running| running.is(download))
            {
                state.running.remove(&key);
            }
            match fs::metadata(&part) {
                Ok(part) => state.parts.insert(key, part.len()),
                Err(_) => state.parts.remove(&key),
            };
        }
        download.end(brought.clone().map(|_| ()));
        self.changed();
        brought
    }

    /// Gives a whole game its place.
    fn keep(&self, key: Key, listed: &Listed, rom: &Rom, part: &Path) -> Result<Key, Error> {
        let local = Local {
            game: rom.game,
            format: listed.format,
        };
        let is_here = |entry: &Entry| entry.local.is_some_and(|local| local.game == rom.game);
        if self.state().entries.iter().any(is_here) {
            fs::remove_file(part)?;
        } else {
            disk::rename(part, &self.game_file(&local))?;
        }
        let key = self.state().put(key, &listed.title, rom, local);
        self.write()?;
        Ok(key)
    }

    fn fetch_covers(&self, source: &dyn Source) -> Result<(), Error> {
        let wanted: Vec<(Key, Key, Option<Key>)> = {
            let state = self.state();
            let listed = state.entries.iter().filter_map(|entry| {
                let listed = entry.listed.as_ref()?;
                let has = entry.cover.map(|cover| cover.version);
                (has != listed.cover).then_some((entry.key, listed.key, listed.cover))
            });
            let mut wanted: Vec<_> = listed.collect();
            // Else the same few, always first, would cost all the others at each refresh.
            wanted.sort_by_key(|(.., version)| {
                version.is_some_and(|version| state.failed_covers.contains(&version))
            });
            wanted
        };
        let mut in_a_row = 0;
        for (key, listed, version) in wanted {
            let cover = match version {
                Some(version) => match self.fetch_cover(source, &listed, version) {
                    Ok(cover) => {
                        in_a_row = 0;
                        self.state().failed_covers.remove(&version);
                        Some(cover)
                    }
                    // This cover alone, or the whole source: the next ones tell.
                    Err(error @ (Error::Offline | Error::Cut | Error::Unavailable)) => {
                        self.state().failed_covers.insert(version);
                        in_a_row += 1;
                        if in_a_row == FAILED_COVERS {
                            return Err(error);
                        }
                        continue;
                    }
                    Err(error @ (Error::SignedOut | Error::DiskFull | Error::Disk(_))) => {
                        return Err(error);
                    }
                    // A game does without its cover, or keeps the last one.
                    Err(_) => continue,
                },
                None => None,
            };
            if let Some(entry) = self.state().entry(&key) {
                entry.cover = cover;
            }
            self.changed();
        }
        Ok(())
    }

    fn fetch_cover(&self, source: &dyn Source, listed: &Key, version: Key) -> Result<Cover, Error> {
        let already = Image::ALL.map(|image| Cover { version, image });
        if let Some(cover) = already.iter().find(|c| self.cover_file(c).is_file()) {
            return Ok(*cover);
        }
        let bytes = source.cover(listed)?;
        if bytes.len() > LARGEST_COVER {
            return Err(Error::TooLarge);
        }
        let image = Image::of(&bytes).ok_or(Error::Nonsense("the cover is not an image"))?;
        let cover = Cover { version, image };
        disk::write_atomic(&self.cover_file(&cover), &bytes)?;
        Ok(cover)
    }
}

impl Library {
    fn fetch_logos(&self, source: &dyn Source) -> Result<(), Error> {
        let wanted: Vec<(Key, Key, Option<Key>)> = {
            let state = self.state();
            let listed = state.entries.iter().filter_map(|entry| {
                let listed = entry.listed.as_ref()?;
                let is_due = entry.logo != listed.logo
                    && (listed.logo.is_none() || entry.no_logo != listed.logo);
                is_due.then_some((entry.key, listed.key, listed.logo))
            });
            let mut wanted: Vec<_> = listed.collect();
            wanted.sort_by_key(|(.., version)| {
                version.is_some_and(|version| state.failed_logos.contains(&version))
            });
            wanted
        };
        let mut in_a_row = 0;
        for (key, listed, version) in wanted {
            let logo = match version {
                Some(version) => match self.fetch_logo(source, &listed, &version) {
                    Ok(()) => {
                        in_a_row = 0;
                        self.state().failed_logos.remove(&version);
                        Ok(Some(version))
                    }
                    // Where logos are kept may not be where the games are: its silence says
                    // nothing of the source.
                    Err(Error::Offline | Error::Cut | Error::Unavailable) => {
                        self.state().failed_logos.insert(version);
                        in_a_row += 1;
                        if in_a_row == FAILED_LOGOS {
                            break;
                        }
                        continue;
                    }
                    Err(error @ (Error::SignedOut | Error::DiskFull | Error::Disk(_))) => {
                        return Err(error);
                    }
                    // What the file is will not change under the same version.
                    Err(Error::TooLarge | Error::Nonsense(_)) => Err(version),
                    Err(_) => continue,
                },
                None => Ok(None),
            };
            if let Some(entry) = self.state().entry(&key) {
                match logo {
                    Ok(logo) => (entry.logo, entry.no_logo) = (logo, None),
                    // The last one stays.
                    Err(refused) => entry.no_logo = Some(refused),
                }
            }
            self.changed();
        }
        Ok(())
    }

    fn fetch_logo(&self, source: &dyn Source, listed: &Key, version: &Key) -> Result<(), Error> {
        let file = self.logo_file(version);
        if file.is_file() {
            return Ok(());
        }
        let bytes = source.logo(listed)?;
        if bytes.len() > LARGEST_LOGO {
            return Err(Error::TooLarge);
        }
        Ok(disk::write_atomic(&file, &picture::reduce(&bytes)?)?)
    }
}

enum Start {
    OnDevice,
    Running(Download),
    /// With the one it takes the place of, which was stopped but has not ended.
    New(Download, Option<Download>),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Compares what the index says with the files that are really there: the app may have been killed
/// between the two, or a file taken away. `clean` removes the cut downloads no game wants.
fn find_games(folder: &Path, state: &mut State, clean: bool) -> Result<(), Error> {
    let (mut here, mut parts) = (HashSet::new(), Vec::new());
    for (path, name) in disk::files_of(folder)? {
        if let Some(local) = Local::of(&name) {
            here.insert(local);
        } else if let Some(key) = name.strip_suffix(&format!(".{PART}")) {
            parts.push((path, key.parse::<Key>()));
        }
    }
    for entry in &mut state.entries {
        entry.local = entry.local.filter(|local| here.remove(local));
    }
    for local in here {
        let file = File::open(folder.join(local.file_name()))?;
        let Ok(rom) = rom::read(file, local.format) else {
            continue;
        };
        let known = state.entries.iter().find(|entry| entry.holds(&rom.sha1));
        let key = match known {
            // The same game, once as a zip and once without.
            Some(entry) if entry.local.is_some() => continue,
            Some(entry) => entry.key,
            None => Key::of_content(&rom.sha1),
        };
        if rom.game == local.game {
            let title = rom.title.clone();
            let title = title.unwrap_or_else(|| local.game.to_string()[..8].to_owned());
            state.put(key, &title, &rom, local);
        }
    }
    for (path, key) in parts {
        let wanted = key.ok().filter(|key| {
            let entry = state.entry(key);
            !clean || entry.is_some_and(|entry| entry.local.is_none() && entry.listed.is_some())
        });
        match wanted {
            Some(key) => {
                state.parts.insert(key, fs::metadata(&path)?.len());
            }
            None if clean => fs::remove_file(path)?,
            None => {}
        }
    }
    Ok(())
}

impl State {
    /// The versions of the covers some game shows or could: one that was fetched when the app was
    /// killed, before the index said so, is found by the next refresh.
    fn covers(&self) -> HashSet<Key> {
        let listed = self
            .entries
            .iter()
            .filter_map(|entry| entry.listed.as_ref());
        let shown = self.entries.iter().filter_map(|entry| entry.cover);
        let shown = shown.map(|cover| cover.version);
        shown
            .chain(listed.filter_map(|listed| listed.cover))
            .collect()
    }

    fn logos(&self) -> HashSet<Key> {
        let listed = self
            .entries
            .iter()
            .filter_map(|entry| entry.listed.as_ref());
        let shown = self.entries.iter().filter_map(|entry| entry.logo);
        shown
            .chain(listed.filter_map(|listed| listed.logo))
            .collect()
    }
}

/// Forgets the pictures of no game, and those that were cut.
fn clean_pictures(folder: &Path, versions: &HashSet<Key>) -> Result<(), Error> {
    for (path, name) in disk::files_of(folder)? {
        let version = name.split_once('.').and_then(|(key, _)| key.parse().ok());
        let is_whole = !name.ends_with(PART);
        if !(is_whole && version.is_some_and(|version| versions.contains(&version))) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
