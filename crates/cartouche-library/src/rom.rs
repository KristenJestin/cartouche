//! What is a game: a `.gba`, a `.nds`, or a `.zip` that holds exactly one of them.

use std::io::{self, Read, Seek, SeekFrom};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Error, GameId, Sha1};

/// The largest DS card. A zip announces any size it likes: more than this is not a game.
pub const LARGEST: u64 = 512 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Console {
    Gba,
    Ds,
}

/// How a game's file is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Gba,
    Nds,
    Zip,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Gba, Format::Nds, Format::Zip];

    /// From the end of a file's name, the only thing read from it.
    pub fn of(name: &str) -> Option<Format> {
        let (_, extension) = name.rsplit_once('.')?;
        let is = |format: &Format| extension.eq_ignore_ascii_case(format.extension());
        Format::ALL.into_iter().find(is)
    }

    /// Without its point.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Gba => "gba",
            Format::Nds => "nds",
            Format::Zip => "zip",
        }
    }

    /// The console of the game, unless a zip has to be opened to know it.
    pub fn console(self) -> Option<Console> {
        match self {
            Format::Gba => Some(Console::Gba),
            Format::Nds => Some(Console::Ds),
            Format::Zip => None,
        }
    }

    /// The largest file of a game: a zip that gains nothing is a little larger than what it holds.
    pub fn largest(self) -> u64 {
        match self {
            Format::Gba | Format::Nds => LARGEST,
            Format::Zip => LARGEST + (1 << 20),
        }
    }
}

/// A game that was read to its end.
#[derive(Debug, PartialEq, Eq)]
pub struct Rom {
    pub console: Console,
    pub game: GameId,
    pub sha1: Sha1,
    /// The short title the game carries, when it is text.
    pub title: Option<String>,
}

pub fn read(file: impl Read + Seek, format: Format) -> Result<Rom, Error> {
    read_up_to(LARGEST, file, format)
}

fn read_up_to(largest: u64, mut file: impl Read + Seek, format: Format) -> Result<Rom, Error> {
    match format.console() {
        Some(console) => {
            file.seek(SeekFrom::Start(0))?;
            hash(largest, file, console)
        }
        None => read_zip(largest, file),
    }
}

fn read_zip(largest: u64, file: impl Read + Seek) -> Result<Rom, Error> {
    let broken = |error: zip::result::ZipError| match error {
        zip::result::ZipError::Io(error) => broken_inside(error),
        _ => Error::NotAGame("the zip cannot be read"),
    };
    let mut zip = zip::ZipArchive::new(file).map_err(broken)?;
    let mut games = zip.file_names().filter_map(|entry| {
        let entry = entry.ok()?;
        let name = entry.rsplit(['/', '\\']).next()?;
        // macOS adds a "._game.nds" beside each file it zips.
        let console = Format::of(name)
            .filter(|_| !name.starts_with('.'))?
            .console()?;
        Some((entry.to_string(), console))
    });
    let (entry, console) = games
        .next()
        .ok_or(Error::NotAGame("the zip holds no .gba or .nds file"))?;
    if games.next().is_some() {
        return Err(Error::NotAGame("the zip holds several games"));
    }
    drop(games);
    // Its name chose it, and is used for nothing else.
    hash(largest, zip.by_name(&entry).map_err(broken)?, console)
}

/// A zip whose content is damaged fails like a disk does, with kinds a disk does not use.
fn broken_inside(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::InvalidData
        | io::ErrorKind::InvalidInput
        | io::ErrorKind::UnexpectedEof
        | io::ErrorKind::Other => Error::NotAGame("the file is damaged"),
        _ => error.into(),
    }
}

fn hash(largest: u64, game: impl Read, console: Console) -> Result<Rom, Error> {
    let mut game = game.take(largest + 1);
    let (mut sha1, mut sha256) = (sha1::Sha1::new(), Sha256::new());
    let mut buffer = vec![0; 64 * 1024];
    let (mut size, mut header) = (0, Vec::new());
    loop {
        let read = match game.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(broken_inside(error)),
        };
        let bytes = &buffer[..read];
        if header.len() < HEADER {
            header.extend_from_slice(&bytes[..read.min(HEADER - header.len())]);
        }
        sha1.update(bytes);
        sha256.update(bytes);
        size += read as u64;
    }
    if size == 0 {
        return Err(Error::NotAGame("the file is empty"));
    }
    if size > largest {
        return Err(Error::NotAGame("it is larger than any DS card"));
    }
    Ok(Rom {
        console,
        game: GameId::new(sha256),
        sha1: Sha1::new(sha1),
        title: title(&header, console),
    })
}

/// Enough of the start of a game to hold its title.
const HEADER: usize = 0xAC;

fn title(header: &[u8], console: Console) -> Option<String> {
    let start = match console {
        Console::Gba => 0xA0,
        Console::Ds => 0,
    };
    let title = header.get(start..start + 12)?;
    let title = title.split(|byte| *byte == 0).next()?;
    let is_text = !title.is_empty() && title.iter().all(|b| b.is_ascii_graphic() || *b == b' ');
    let title = is_text.then(|| String::from_utf8_lossy(title).trim().to_owned())?;
    (!title.is_empty()).then_some(title)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use super::*;

    fn zip_of(files: &[(&str, &[u8])]) -> Cursor<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap()
    }

    #[test]
    fn a_zip_and_the_game_in_it_are_the_same_game() {
        let bare = read(Cursor::new(b"made up"), Format::Nds).unwrap();
        // As `sha256sum` gives it for these bytes, and as the emulators' crate computes it.
        assert_eq!(
            bare.game.to_string(),
            "48168fa99cb7e014e77dbf4af79fc5b2a50caac8e820883ea7326f88bc713ac9"
        );
        let zip = zip_of(&[
            ("read me.txt", b"hello"),
            ("folder/Comet Drift.nds", b"made up"),
            ("__MACOSX/folder/._Comet Drift.nds", b"junk"),
        ]);
        assert_eq!(read(zip, Format::Zip).unwrap(), bare);
    }

    #[test]
    fn a_path_inside_a_zip_leads_nowhere() {
        let zip = zip_of(&[("../../../escape.gba", b"made up")]);
        assert_eq!(read(zip, Format::Zip).unwrap().console, Console::Gba);
    }

    #[test]
    fn what_is_not_one_game_is_refused_in_plain_words() {
        let refused = |zip| read(zip, Format::Zip).unwrap_err().to_string();
        assert_eq!(
            refused(zip_of(&[("a.txt", b"hello")])),
            "this is not a game: the zip holds no .gba or .nds file"
        );
        assert_eq!(
            refused(zip_of(&[("a.gba", b"one"), ("b.nds", b"two")])),
            "this is not a game: the zip holds several games"
        );
        assert_eq!(
            refused(Cursor::new(b"<html>".to_vec())),
            "this is not a game: the zip cannot be read"
        );
        assert_eq!(
            read(Cursor::new(b""), Format::Gba).unwrap_err().to_string(),
            "this is not a game: the file is empty"
        );
    }

    #[test]
    fn a_damaged_zip_is_refused() {
        let content: Vec<u8> = (0..4000_u32).flat_map(|i| (i * i).to_le_bytes()).collect();
        let mut zip = zip_of(&[("a.gba", &content)]).into_inner();
        zip[200] ^= 0xFF;
        let refused = read(Cursor::new(zip), Format::Zip);
        assert!(matches!(refused, Err(Error::NotAGame(_))), "{refused:?}");
    }

    #[test]
    fn a_zip_that_swells_beyond_any_card_is_refused() {
        let zip = zip_of(&[("a.nds", &vec![0; 1 << 20])]);
        assert!(zip.get_ref().len() < 8 << 10);
        let refused = read_up_to(64 << 10, zip, Format::Zip);
        assert_eq!(
            refused,
            Err(Error::NotAGame("it is larger than any DS card"))
        );
    }

    #[test]
    fn the_title_a_game_carries_is_read_when_it_is_text() {
        let mut gba = vec![0; 0xC0];
        gba[0xA0..0xAA].copy_from_slice(b"COMETDRIFT");
        let title = |bytes: Vec<u8>| read(Cursor::new(bytes), Format::Gba).unwrap().title;
        assert_eq!(title(gba.clone()).as_deref(), Some("COMETDRIFT"));
        gba[0xA3] = 0x1B;
        assert_eq!(title(gba), None);
        assert_eq!(title(vec![1; 8]), None);
    }
}
