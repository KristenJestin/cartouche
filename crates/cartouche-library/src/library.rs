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
use crate::rom::{self, Console, Format, Rom};
use crate::source::{Listed, Refused, Source};
use crate::{Error, GameId, Key, Progress, Sha1};

const INDEX: &str = "library.json";
const GAMES: &str = "games";
const COVERS: &str = "covers";
/// Larger than any cover a server keeps, small enough for a phone's memory.
const LARGEST_COVER: usize = 16 << 20;

/// The games of the device, and those a source could bring. It lives in a folder of its own:
///
/// - `library.json`: what is known of each game;
/// - `games/<sha256 of the game>.<gba, nds or zip>`: whole games, checked;
/// - `games/<key>.part`: a download that is not finished;
/// - `covers/<what the source calls this version of it>.<png, jpg or webp>`.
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

#[derive(Default, Serialize, Deserialize)]
struct Index {
    games: Vec<Entry>,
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
        let index = folder.join(INDEX);
        let entries = match fs::read(&index) {
            Ok(bytes) => match serde_json::from_slice::<Index>(&bytes) {
                Ok(index) => index.games,
                // The games are still there, and say most of it again. This one is kept aside.
                Err(_) => {
                    disk::rename(&index, &folder.join("library.broken"))?;
                    Vec::new()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        let before = entries.clone();
        let mut state = State {
            entries,
            ..State::default()
        };
        find_games(&folder.join(GAMES), &mut state)?;
        clean_covers(&folder.join(COVERS), &state)?;
        let changed = state.entries != before;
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

    /// Asks the source for its list, then for the covers that are missing. When it does not
    /// answer, everything stays as it was. Returns the files Cartouche does not play.
    ///
    /// It waits for the network: not from the thread of the interface.
    pub fn refresh(&self, source: &dyn Source) -> Result<Vec<Refused>, Error> {
        let listing = source.list()?;
        self.state().list(listing.games);
        self.write()?;
        self.changed();
        let covers = self.fetch_covers(source);
        self.write()?;
        covers?;
        Ok(listing.refused)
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
                Start::New(download) => self.bring(source, key, &listed, &download),
            };
            added.push(Added { name, result });
        }
        Ok(added)
    }

    /// Brings a game to the device, on a thread of its own, going on from what an earlier try left.
    /// A second call while it runs gives the same download.
    pub fn download(&self, source: Arc<dyn Source>, key: &Key) -> Download {
        let key = *key;
        let listed = self
            .state()
            .entry(&key)
            .and_then(|entry| entry.listed.clone());
        let size = listed.as_ref().map_or(0, |listed| listed.size);
        match (self.start(key, size), listed) {
            (Start::OnDevice, _) => Download::ended(Ok(())),
            (Start::Running(download), _) => download,
            (Start::New(download), None) => {
                self.state().running.remove(&key);
                download.end(Err(Error::NotFound));
                download
            }
            (Start::New(download), Some(listed)) => {
                let (library, running) = (self.clone(), download.clone());
                thread::spawn(move || {
                    // Its result is in `running`.
                    let _ = library.bring(&*source, key, &listed, &running);
                });
                download
            }
        }
    }

    /// Remembers that a game was played. It writes a small file: not from the thread of the
    /// interface.
    pub fn set_played(&self, key: &Key, when: SystemTime) -> Result<(), Error> {
        let since = when.duration_since(UNIX_EPOCH).unwrap_or_default();
        self.state().entry(key).ok_or(Error::NotFound)?.last_played = Some(since.as_secs());
        self.write()?;
        self.changed();
        Ok(())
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

    fn write(&self) -> Result<(), Error> {
        let _writing = lock(&self.0.writing);
        let index = Index {
            games: self.state().entries.clone(),
        };
        let bytes = serde_json::to_vec(&index).map_err(|_| Error::Disk(io::ErrorKind::Other))?;
        Ok(disk::write_atomic(&self.0.folder.join(INDEX), &bytes)?)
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
        if let Some(running) = state.running.get(&key) {
            return Start::Running(running.clone());
        }
        let download = Download::new(size);
        state.running.insert(key, download.clone());
        Start::New(download)
    }

    /// Does a download from its start to its end, and returns the key the game has then.
    fn bring(
        &self,
        source: &dyn Source,
        key: Key,
        listed: &Listed,
        download: &Download,
    ) -> Result<Key, Error> {
        let part = self.part_file(&key);
        let brought = fetch(source, listed, &part, download, &|| self.changed())
            .and_then(|rom| self.keep(key, listed, &rom, &part));
        {
            let mut state = self.state();
            state.running.remove(&key);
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
            listed.collect()
        };
        for (key, listed, version) in wanted {
            let cover = match version {
                Some(version) => match self.fetch_cover(source, &listed, version) {
                    Ok(cover) => Some(cover),
                    // Nothing more will come now.
                    Err(
                        error @ (Error::Offline
                        | Error::Cut
                        | Error::SignedOut
                        | Error::Unavailable
                        | Error::DiskFull
                        | Error::Disk(_)),
                    ) => return Err(error),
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

enum Start {
    OnDevice,
    Running(Download),
    New(Download),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Compares what the index says with the files that are really there: the app may have been killed
/// between the two, or a file taken away.
fn find_games(folder: &Path, state: &mut State) -> Result<(), Error> {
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
            state
                .entry(key)
                .is_some_and(|entry| entry.local.is_none() && entry.listed.is_some())
        });
        match wanted {
            Some(key) => {
                state.parts.insert(key, fs::metadata(&path)?.len());
            }
            None => fs::remove_file(path)?,
        }
    }
    Ok(())
}

/// Forgets the covers of no game, and those that were cut.
fn clean_covers(folder: &Path, state: &State) -> Result<(), Error> {
    let shown = state.entries.iter().filter_map(|entry| entry.cover);
    // Fetched, but the app was killed before the index said so: the next refresh finds it.
    let listed = state
        .entries
        .iter()
        .filter_map(|entry| entry.listed.as_ref());
    let versions: HashSet<Key> = shown
        .map(|cover| cover.version)
        .chain(listed.filter_map(|listed| listed.cover))
        .collect();
    for (path, name) in disk::files_of(folder)? {
        let version = name.split_once('.').and_then(|(key, _)| key.parse().ok());
        let is_whole = !name.ends_with(PART);
        if !(is_whole && version.is_some_and(|version| versions.contains(&version))) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
