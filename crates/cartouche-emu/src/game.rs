//! From a file to a game: which system it is for, and its bytes.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::Error;

/// The console a game is for. It alone decides the emulator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    /// Game Boy Advance, played by mGBA.
    Gba,
    /// Nintendo DS, played by melonDS DS.
    Ds,
}

impl System {
    fn of(name: &str) -> Option<System> {
        let (_, extension) = name.rsplit_once('.')?;
        match extension.to_ascii_lowercase().as_str() {
            "gba" => Some(System::Gba),
            "nds" => Some(System::Ds),
            _ => None,
        }
    }

    pub(crate) fn screens(self) -> usize {
        match self {
            System::Gba => 1,
            System::Ds => 2,
        }
    }
}

/// Which system a game's file is for, and what tells the game from any other: its sha256, the same
/// in a zip or out of it. Reads the whole file.
pub fn identify(path: &Path) -> Result<(System, String), Error> {
    let game = open(path)?;
    Ok((game.system, game.sha256()))
}

pub(crate) struct Game {
    pub system: System,
    pub name: String,
    pub bytes: Vec<u8>,
}

impl Game {
    /// What tells this game from any other, whatever its file is called.
    pub fn sha256(&self) -> String {
        let hash = Sha256::digest(&self.bytes);
        hash.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// The largest DS card. A zip announces any size it likes: more than this is not a game.
const LARGEST: u64 = 512 << 20;

pub(crate) fn open(path: &Path) -> Result<Game, Error> {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if let Some(system) = System::of(&name) {
        let bytes = std::fs::read(path).map_err(Error::Game)?;
        return Ok(Game {
            system,
            name,
            bytes,
        });
    }
    if name.to_ascii_lowercase().ends_with(".zip") {
        return open_zip(File::open(path).map_err(Error::Game)?);
    }
    Err(Error::NotAGame("it is not a .gba, .nds or .zip file"))
}

fn open_zip(file: File) -> Result<Game, Error> {
    let broken = |e: zip::result::ZipError| Error::Game(std::io::Error::other(e));
    let mut zip = zip::ZipArchive::new(file).map_err(broken)?;
    let mut games = zip.file_names().filter_map(|entry| {
        let entry = entry.ok()?;
        let name = entry.rsplit(['/', '\\']).next()?;
        // macOS adds a "._game.nds" beside each file it zips.
        let system = System::of(name).filter(|_| !name.starts_with('.'))?;
        Some((entry.to_string(), name.to_owned(), system))
    });
    let (entry, name, system) = games
        .next()
        .ok_or(Error::NotAGame("the zip holds no .gba or .nds file"))?;
    if games.next().is_some() {
        return Err(Error::NotAGame("the zip holds several games"));
    }
    drop(games);
    let mut bytes = Vec::new();
    zip.by_name(&entry)
        .map_err(broken)?
        .take(LARGEST + 1)
        .read_to_end(&mut bytes)
        .map_err(Error::Game)?;
    if bytes.len() as u64 > LARGEST {
        return Err(Error::NotAGame("it is larger than any DS card"));
    }
    Ok(Game {
        system,
        name,
        bytes,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::*;

    pub(crate) fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn the_extension_picks_the_system() {
        let folder = tempfile::tempdir().unwrap();
        for (name, system) in [("a.gba", System::Gba), ("b.NDS", System::Ds)] {
            let path = folder.path().join(name);
            std::fs::write(&path, b"made up").unwrap();
            let game = open(&path).unwrap();
            assert_eq!((game.system, &*game.bytes), (system, &b"made up"[..]));
        }
    }

    #[test]
    fn a_zip_gives_the_one_game_it_holds() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.zip");
        zip_of(
            &path,
            &[
                ("read me.txt", b"hello"),
                ("folder/Game.nds", b"made up"),
                ("__MACOSX/folder/._Game.nds", b"junk"),
            ],
        );
        let alone = folder.path().join("b.nds");
        std::fs::write(&alone, b"made up").unwrap();
        assert_eq!(identify(&path).unwrap(), identify(&alone).unwrap());
        let game = open(&path).unwrap();
        assert_eq!(game.system, System::Ds);
        assert_eq!(game.name, "Game.nds");
        assert_eq!(game.bytes, b"made up");
    }

    #[test]
    fn a_file_without_exactly_one_game_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let none = folder.path().join("none.zip");
        zip_of(&none, &[("read me.txt", b"hello")]);
        let two = folder.path().join("two.zip");
        zip_of(&two, &[("a.gba", b"1"), ("b.gba", b"2")]);
        let other = folder.path().join("song.mp3");
        std::fs::write(&other, b"la la").unwrap();
        for path in [none, two, other] {
            assert!(matches!(open(&path), Err(Error::NotAGame(_))), "{path:?}");
        }
    }
}
