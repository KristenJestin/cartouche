use std::io;
use std::path::Path;

use crate::libretro::{Core, MGBA_CONSOLE};
use crate::save::write_atomic;
use crate::{Emulator, Error, System};

/// A moment of a game, to go back to. Only the very version of the emulator that made it can load
/// it, and only in the same game, so both are kept with it, in the same file: one can never be lost
/// without the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The emulator's name, as it says it.
    pub core: String,
    /// The emulator's version, as it says it.
    pub version: String,
    /// The sha256 of the game it was made in, in hexadecimal.
    pub game: String,
    /// The emulator's own bytes.
    pub data: Vec<u8>,
}

const FIRST_LINE: &str = "cartouche state 1";

/// The section of a state of melonDS's that holds the cartridge, and where its save is in it.
const CARTRIDGE: &[u8] = b"NDCS";
const CARTRIDGE_SAVE: usize = 43;

impl State {
    /// Writes the state at once or not at all: a stop in the middle leaves what was there before.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let (core, version, game) = (&self.core, &self.version, &self.game);
        let mut bytes = format!("{FIRST_LINE}\n{core}\n{version}\n{game}\n").into_bytes();
        bytes.extend_from_slice(&self.data);
        write_atomic(path, &bytes)
    }

    pub fn read(path: &Path) -> io::Result<State> {
        let bytes = std::fs::read(path)?;
        let mut parts = bytes.splitn(5, |b| *b == b'\n');
        let mut line = || parts.next().and_then(|l| std::str::from_utf8(l).ok());
        let (first, core, version, game) = (line(), line(), line(), line());
        match (first, core, version, game, parts.next()) {
            (Some(FIRST_LINE), Some(core), Some(version), Some(game), Some(data)) => Ok(State {
                core: core.to_owned(),
                version: version.to_owned(),
                game: game.to_owned(),
                data: data.to_vec(),
            }),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "this file is not a state",
            )),
        }
    }

    /// What melonDS says of the cartridge's save chip: its last command and where it was in the save
    /// then. It moves while the game writes, the same bytes included, but is the same each time the
    /// game asks whether the chip is ready. What it is exactly is of no matter, only that it is
    /// another.
    pub(crate) fn save_chip(&self) -> Option<Vec<u8>> {
        if !is_of_pinned_format(System::Ds, &self.data) {
            return None;
        }
        let word = |at: usize| {
            let four = self.data.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_le_bytes(four) as usize)
        };
        // Sections one after the other, each with its name, then its whole length.
        let mut at = 16;
        while self.data.get(at..at + 4)? != CARTRIDGE {
            at += word(at + 4).filter(|length| *length > 0)?;
        }
        // The save, its length before it, then the chip up to the end of the section. The save may
        // be a page ahead of the memory the emulator shows: it cannot be searched for.
        let save = at + CARTRIDGE_SAVE;
        let chip = save + word(save - 4)?..at + word(at + 4)?;
        let chip = self.data.get(chip)?;
        (!chip.is_empty()).then(|| chip.to_vec())
    }

    /// Whether what runs in `core` can load it.
    pub(crate) fn check(&self, core: &Core) -> Result<(), Error> {
        if self.game != core.game {
            return Err(Error::OtherGame);
        }
        if (&self.core, &self.version) != (&core.name, &core.version) {
            return Err(Error::OtherCore {
                made_by: format!("{} {}", self.core, self.version),
                running: format!("{} {}", core.name, core.version),
            });
        }
        Ok(())
    }
}

/// The emulator that plays the games of a console in this version of the app, as it says it itself.
pub fn pinned(system: System) -> Emulator {
    let (core, name) = match system {
        System::Gba => ("mgba", "mGBA"),
        System::Ds => ("melondsds", "melonDS DS"),
    };
    // The one place that says which.
    let pins = include_str!("../../../tools/cores.txt").lines();
    let mut pins = pins.map(|line| line.split(' ').collect::<Vec<_>>());
    let pin = pins.find(|words| words.len() > 2 && words[..2] == ["core", core]);
    Emulator {
        name: name.to_owned(),
        version: pin.expect("every core has its version")[2].to_owned(),
    }
}

/// Whether what another app calls a state may be of the very format this emulator writes, from what is
/// said of it before it is fetched: its size, and the core that wrote it, if anything says which.
/// Only a sure no is a no.
pub fn may_be_of_format(
    emulator: &Emulator,
    system: System,
    size: u64,
    core: Option<&str>,
) -> bool {
    // Nothing is known of the sizes of another.
    if *emulator != pinned(system) {
        return true;
    }
    let (least, ours) = match system {
        System::Gba => (MGBA_CONSOLE as u64, "mgba"),
        // Format 14.0 has all the memory a DSi would have, used or not.
        System::Ds => (16 << 20, "melonds"),
    };
    let core = core.unwrap_or_default().to_lowercase();
    size > least && (core.trim().is_empty() || core.contains(ours))
}

/// Whether bytes that another app calls a state are of the very format the pinned emulator writes.
/// They say nothing of the game: melonDS loads the state of another one halfway, without a word.
pub fn is_of_pinned_format(system: System, data: &[u8]) -> bool {
    let word = |at: usize| {
        let four = data.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(four))
    };
    match system {
        // The version of the format, before the console itself.
        System::Gba => word(0) == Some(0x0100_000b) && data.len() > MGBA_CONSOLE,
        // Format 14.0, and how long it is.
        System::Ds => {
            data.starts_with(b"MELN")
                && word(4) == Some(14)
                && word(8).is_some_and(|length| length as usize == data.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_of_another_format_is_told_from_ours() {
        let ds = |major: u16, minor: u16, length: u32| {
            let mut state = b"MELN".to_vec();
            state.extend([major.to_le_bytes(), minor.to_le_bytes()].concat());
            state.extend(length.to_le_bytes());
            state.resize(64, 0);
            state
        };
        assert!(is_of_pinned_format(System::Ds, &ds(14, 0, 64)));
        for other in [ds(9, 0, 64), ds(14, 1, 64), ds(14, 0, 65), Vec::new()] {
            assert!(!is_of_pinned_format(System::Ds, &other));
        }
        let gba = |version: u32, size: usize| {
            let mut state = version.to_le_bytes().to_vec();
            state.resize(size, 0);
            state
        };
        assert!(is_of_pinned_format(System::Gba, &gba(0x0100_000b, 0x61010)));
        for other in [gba(0x0100_000a, 0x61010), gba(0x0100_000b, 64)] {
            assert!(!is_of_pinned_format(System::Gba, &other));
        }
    }

    #[test]
    fn only_what_surely_cannot_load_is_told_from_what_is_said_of_it() {
        let (gba, ds) = (pinned(System::Gba), pinned(System::Ds));
        let mb = 1_000_000;
        for (system, size, core, may_be) in [
            (System::Ds, 19_744_142, None, true),
            (System::Ds, 19_744_142, Some(" "), true),
            (System::Ds, 19_744_142, Some("melonDS"), true),
            (System::Ds, 19_744_142, Some("DeSmuME"), false),
            (System::Ds, 7 * mb, None, false),
            (System::Gba, 528_448, Some("mGBA"), true),
            (System::Gba, 528_448, Some("gpSP"), false),
            (System::Gba, 300_000, None, false),
        ] {
            let ours = if system == System::Ds { &ds } else { &gba };
            let is = may_be_of_format(ours, system, size, core);
            assert_eq!(is, may_be, "{size} {core:?}");
        }
        // The pinned one of the other console is another emulator.
        assert!(may_be_of_format(&gba, System::Ds, 1, Some("anything")));
    }

    #[test]
    fn the_save_chip_is_read_from_a_melonds_state_and_from_nothing_else() {
        let state = |save: u32, chip: &[u8]| {
            let section = |name: &[u8; 4], content: &[u8]| {
                let length = (content.len() as u32 + 16).to_le_bytes();
                [name, &length, &[0; 8][..], content].concat()
            };
            let cartridge = [&[0; 23][..], &save.to_le_bytes(), &[7; 8], chip].concat();
            let sections = [
                section(b"ARM9", b"NDCS and others"),
                section(b"NDCS", &cartridge),
                section(b"GBAC", b"after"),
            ]
            .concat();
            let length = (sections.len() as u32 + 16).to_le_bytes();
            let data = [&b"MELN\x0e\0\0\0"[..], &length, &[0; 4], &sections].concat();
            State {
                core: "melonDS DS".into(),
                version: "1.4.0".into(),
                game: String::new(),
                data,
            }
        };
        assert_eq!(state(8, b"chip").save_chip(), Some(b"chip".to_vec()));
        // Nothing after the save, or a length that makes no sense.
        assert_eq!(state(8, b"").save_chip(), None);
        assert_eq!(state(u32::MAX, b"chip").save_chip(), None);
        let without = |change: fn(&mut Vec<u8>)| {
            let mut state = state(8, b"chip");
            change(&mut state.data);
            state.save_chip()
        };
        assert_eq!(without(|data| data[4] = 15), None);
        assert_eq!(without(|data| data.truncate(60)), None);
        // The first section says it has no length, then the cartridge is not there.
        assert_eq!(without(|data| data[20..24].fill(0)), None);
        assert_eq!(without(|data| data[47] = b'-'), None);
    }

    #[test]
    fn a_state_keeps_its_game_and_the_version_of_its_core() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.state");
        let state = State {
            core: "a core".into(),
            version: "1.2 beta".into(),
            game: "0123abcd".into(),
            data: b"\nbytes\n\nwith lines\0".to_vec(),
        };
        state.write(&path).unwrap();
        assert_eq!(State::read(&path).unwrap(), state);

        std::fs::write(&path, b"something else").unwrap();
        assert!(State::read(&path).is_err());
    }
}
