//! One entry, and its file.

use std::fmt;
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cartouche_emu::{Emulator, Picture, State, System};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

/// Names one entry for ever, on every device.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntryId(pub(super) String);

impl EntryId {
    /// `None` when `text` is not an id: it ends up in the name of a file.
    pub fn parse(text: &str) -> Option<EntryId> {
        let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        (text.len() == 32 && text.bytes().all(hex)).then(|| EntryId(text.to_owned()))
    }
}

impl fmt::Display for EntryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The game's own save.
    Save,
    /// A moment of the game, taken by the emulator.
    Snapshot,
}

/// Who made an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MadeBy {
    Game,
    Player,
    Automatic,
}

/// What made an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The game saved.
    Saved,
    /// The game was closed, or taken elsewhere, while it may still have been saving: this may be
    /// half of a save.
    Unfinished,
    /// The player brought a file.
    Imported,
    /// The player asked for a snapshot.
    Asked,
    BeforeReset,
    BeforeGoingBack,
    /// The player left the game, or the program went to the background.
    Leaving,
}

const CAUSES: [(Cause, &str); 7] = [
    (Cause::Saved, "saved"),
    (Cause::Unfinished, "unfinished"),
    (Cause::Imported, "imported"),
    (Cause::Asked, "asked"),
    (Cause::BeforeReset, "before-reset"),
    (Cause::BeforeGoingBack, "before-going-back"),
    (Cause::Leaving, "leaving"),
];

impl Cause {
    pub fn made_by(self) -> MadeBy {
        match self {
            Cause::Saved | Cause::Unfinished => MadeBy::Game,
            Cause::Imported | Cause::Asked => MadeBy::Player,
            Cause::BeforeReset | Cause::BeforeGoingBack | Cause::Leaving => MadeBy::Automatic,
        }
    }

    fn word(self) -> &'static str {
        CAUSES
            .iter()
            .find(|(cause, _)| *cause == self)
            .expect("every cause has a word")
            .1
    }
}

/// One entry of the timeline. It never changes once written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: EntryId,
    /// Its place in the list. The list follows it, never the clock, which may go backwards.
    pub order: u64,
    /// What the clock of the device that made it said.
    pub time: SystemTime,
    pub kind: Kind,
    pub cause: Cause,
    /// What played the game. Always known for a snapshot; not for an imported save, nor for one
    /// found on the disk after the program was killed.
    pub emulator: Option<Emulator>,
    /// The name of the other device it comes from. `None` for this one.
    pub from: Option<String>,
    /// Of the save, or of the emulator's bytes, in hexadecimal.
    pub sha256: String,
    /// In bytes, likewise.
    pub size: u64,
    /// The size of each screen of its picture.
    pub(super) screens: Vec<(u32, u32)>,
    /// The game of a snapshot, as [`State`] has it.
    pub(super) game: Option<String>,
    /// The stretch of play a snapshot belongs to: a later one of the same line holds all its
    /// progress.
    pub(super) line: Option<String>,
    pub(super) path: PathBuf,
}

const FIRST_LINE: &str = "cartouche entry 1";
const HEADER: &str = "entry.txt";
/// What was brought, when the save was taken out of it.
const RECEIVED: &str = "received.bin";
/// More than any file that is brought: a damaged entry announces any size.
const LARGEST_RECEIVED: u64 = 64 << 20;

/// More screens than any console has, and larger ones: a damaged file, or one of a server, announces
/// any size, and as many as it likes.
const MOST_SCREENS: usize = 2;
const LARGEST_SCREEN: u32 = 256;

/// The screens of a console, as its emulator draws them.
fn screens_of(system: System) -> &'static [(u32, u32)] {
    match system {
        System::Gba => &[(240, 160)],
        System::Ds => &[(256, 192); 2],
    }
}

fn file_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Save => "game.sav",
        Kind::Snapshot => "snapshot.state",
    }
}

fn screen_file(n: usize) -> String {
    format!("screen-{}.rgba", n + 1)
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn millis(time: SystemTime) -> i64 {
    let whole = |d: Duration| i64::try_from(d.as_millis()).unwrap_or(i64::MAX);
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => whole(after),
        Err(before) => -whole(before.duration()),
    }
}

/// `None` when this system cannot tell such a time.
fn from_millis(millis: i64) -> Option<SystemTime> {
    let distance = Duration::from_millis(millis.unsigned_abs());
    if millis < 0 {
        UNIX_EPOCH.checked_sub(distance)
    } else {
        UNIX_EPOCH.checked_add(distance)
    }
}

/// The time as the file keeps it.
pub(super) fn to_the_millisecond(time: SystemTime) -> SystemTime {
    from_millis(millis(time)).unwrap_or(UNIX_EPOCH)
}

/// The file of `entry`, whole.
pub(super) fn encode(
    entry: &Entry,
    content: &[u8],
    pictures: &[Picture],
    received: Option<&[u8]>,
) -> io::Result<Vec<u8>> {
    let mut header = format!("{FIRST_LINE}\n");
    let mut line = |key: &str, value: &str| {
        // One line each, whatever a name holds.
        let value = value.replace(char::is_control, " ");
        header.push_str(&format!("{key}={value}\n"));
    };
    line("id", &entry.id.0);
    line("time", &millis(entry.time).to_string());
    line(
        "kind",
        match entry.kind {
            Kind::Save => "save",
            Kind::Snapshot => "snapshot",
        },
    );
    line("cause", entry.cause.word());
    line("sha256", &entry.sha256);
    line("size", &entry.size.to_string());
    if let Some(emulator) = &entry.emulator {
        line("core", &emulator.name);
        line("version", &emulator.version);
    }
    if let Some(game) = &entry.game {
        line("game", game);
    }
    if let Some(played) = &entry.line {
        line("line", played);
    }
    if let Some(from) = &entry.from {
        line("from", from);
    }
    for (width, height) in &entry.screens {
        line("screen", &format!("{width}x{height}"));
    }

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    // The fastest: a phone waits for it when the player leaves.
    let options = SimpleFileOptions::default().compression_level(Some(1));
    let mut put = |name: &str, bytes: &[u8]| {
        zip.start_file(name, options).map_err(io::Error::other)?;
        zip.write_all(bytes)
    };
    put(HEADER, header.as_bytes())?;
    put(file_of(entry.kind), content)?;
    if let Some(received) = received {
        put(RECEIVED, received)?;
    }
    for (n, picture) in pictures.iter().enumerate() {
        put(&screen_file(n), &picture.rgba)?;
    }
    Ok(zip.finish().map_err(io::Error::other)?.into_inner())
}

fn open(path: &Path) -> Result<ZipArchive<File>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    ZipArchive::new(file).map_err(|e| e.to_string())
}

/// No more than `limit` bytes of `name`: a damaged file announces any size.
fn read<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>, String> {
    let file = zip.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    let mut bytes = Vec::new();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{name}: {e}"))?;
    Ok(bytes)
}

/// Everything about the entry at `path` but its content, or why it cannot be read.
pub(super) fn decode(path: &Path, order: u64) -> Result<Entry, String> {
    describe(&mut open(path)?, path, order)
}

fn describe<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    path: &Path,
    order: u64,
) -> Result<Entry, String> {
    let header = read(zip, HEADER, 1 << 16)?;
    let header = String::from_utf8(header).map_err(|_| "it does not say what it is")?;
    let mut lines = header.lines();
    if lines.next() != Some(FIRST_LINE) {
        return Err("it was made by another version of Cartouche".into());
    }
    // A key of a newer version is ignored; a value it added is not something this one can use.
    let pairs: Vec<_> = lines.filter_map(|line| line.split_once('=')).collect();
    let find = |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let need = |key: &str| find(key).ok_or_else(|| format!("it does not say its {key}"));
    let unknown = |key: &str, value: &str| {
        format!("its {key}, \"{value}\", is unknown to this version of Cartouche")
    };
    let parsed = |key: &str| {
        let value = need(key)?;
        value.parse::<i64>().map_err(|_| unknown(key, value))
    };

    let kind = match need("kind")? {
        "save" => Kind::Save,
        "snapshot" => Kind::Snapshot,
        other => return Err(unknown("kind", other)),
    };
    let cause = need("cause")?;
    let time = parsed("time")?;
    let emulator = match (find("core"), find("version")) {
        (Some(name), Some(version)) => Some(Emulator {
            name: name.to_owned(),
            version: version.to_owned(),
        }),
        _ => None,
    };
    if kind == Kind::Snapshot {
        need("core")?;
        need("version")?;
        need("game")?;
    }
    let screens = pairs.iter().filter(|(key, _)| *key == "screen");
    let screens = screens.map(|(_, size)| {
        let (width, height) = size.split_once('x')?;
        let size: (u32, u32) = (width.parse().ok()?, height.parse().ok()?);
        (size.0.max(size.1) <= LARGEST_SCREEN).then_some(size)
    });
    let screens: Option<Vec<_>> = screens.take(MOST_SCREENS + 1).collect();
    Ok(Entry {
        id: EntryId::parse(need("id")?).ok_or("its id is not one")?,
        order,
        time: from_millis(time).ok_or_else(|| unknown("time", &time.to_string()))?,
        kind,
        cause: CAUSES
            .iter()
            .find(|(_, word)| *word == cause)
            .ok_or_else(|| unknown("cause", cause))?
            .0,
        emulator,
        from: find("from").map(str::to_owned),
        sha256: need("sha256")?.to_owned(),
        size: u64::try_from(parsed("size")?).map_err(|_| "its size is not one")?,
        // An entry whose picture is lost is still an entry.
        screens: screens
            .filter(|screens| screens.len() <= MOST_SCREENS)
            .unwrap_or_default(),
        game: find("game").map(str::to_owned),
        line: find("line").map(str::to_owned),
        path: path.to_owned(),
    })
}

/// The entry of another device in the bytes of its file: what it is, its content and its picture.
/// Nothing is read that is larger than what this console has.
pub(super) fn unpack(
    file: &[u8],
    system: System,
    largest: u64,
) -> Result<(Entry, Vec<u8>, Vec<Picture>), String> {
    let mut zip = ZipArchive::new(Cursor::new(file)).map_err(|e| e.to_string())?;
    let mut entry = describe(&mut zip, Path::new(""), 0)?;
    if entry.size > largest {
        return Err("it is larger than any snapshot".into());
    }
    let content = entry.content_in(&mut zip)?;
    // Without its picture it is still the same moment.
    if entry.screens != screens_of(system) {
        entry.screens.clear();
    }
    let pictures = entry.picture_in(&mut zip).unwrap_or_default();
    Ok((entry, content, pictures))
}

impl Entry {
    /// The save, or the emulator's bytes, checked.
    pub(super) fn content(&self) -> Result<Vec<u8>, String> {
        self.content_in(&mut open(&self.path)?)
    }

    fn content_in<R: Read + Seek>(&self, zip: &mut ZipArchive<R>) -> Result<Vec<u8>, String> {
        let name = file_of(self.kind);
        let bytes = read(zip, name, self.size.saturating_add(1))?;
        if bytes.len() as u64 != self.size || sha256(&bytes) != self.sha256 {
            return Err("its content is not what was written".into());
        }
        Ok(bytes)
    }

    /// `None` when it is the save itself.
    pub(super) fn received(&self) -> Result<Option<Vec<u8>>, String> {
        let mut zip = open(&self.path)?;
        if zip.index_for_name(RECEIVED).is_none() {
            return Ok(None);
        }
        read(&mut zip, RECEIVED, LARGEST_RECEIVED).map(Some)
    }

    pub(super) fn picture(&self) -> Result<Vec<Picture>, String> {
        self.picture_in(&mut open(&self.path)?)
    }

    fn picture_in<R: Read + Seek>(&self, zip: &mut ZipArchive<R>) -> Result<Vec<Picture>, String> {
        let screens = self.screens.iter().enumerate();
        screens
            .map(|(n, &(width, height))| {
                let size = u64::from(width) * u64::from(height) * 4;
                let rgba = read(zip, &screen_file(n), size.saturating_add(1))?;
                if rgba.len() as u64 != size {
                    return Err("its picture is not whole".into());
                }
                Ok(Picture {
                    width,
                    height,
                    rgba,
                })
            })
            .collect()
    }

    /// The state to load, from the content of a snapshot.
    pub(super) fn state(&self, data: Vec<u8>) -> Option<State> {
        let emulator = self.emulator.clone()?;
        Some(State {
            core: emulator.name,
            version: emulator.version,
            game: self.game.clone()?,
            data,
        })
    }
}
