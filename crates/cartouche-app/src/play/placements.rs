//! Which placement of the buttons the player chose, for each console and each way of holding the
//! phone: one small file.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use cartouche_core::layout::{Console, Hold, Placement};
use cartouche_library::write_atomic;

pub(super) struct Placements {
    file: PathBuf,
    /// As written. What this version does not know stays there.
    chosen: BTreeMap<String, String>,
}

fn name(console: Console, hold: Hold) -> &'static str {
    match (console, hold) {
        (Console::Gba, Hold::Portrait) => "gba-upright",
        (Console::Gba, _) => "gba-sideways",
        (Console::Ds, Hold::Portrait) => "ds-upright",
        (Console::Ds, _) => "ds-sideways",
    }
}

impl Placements {
    /// A file that is missing or cannot be read is as if nothing was chosen.
    pub fn open(file: PathBuf) -> Placements {
        let read = std::fs::read(&file).ok();
        let chosen = read.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Placements {
            file,
            chosen: chosen.unwrap_or_default(),
        }
    }

    pub fn get(&self, console: Console, hold: Hold) -> Placement {
        let chosen = self.chosen.get(name(console, hold));
        let ready = Placement::ready(console, hold).iter();
        ready
            .copied()
            .find(|each| chosen.is_some_and(|id| id == each.id()))
            .unwrap_or_default()
    }

    /// It is this one from now on, even when an error says that it could not be written.
    pub fn set(&mut self, console: Console, hold: Hold, placement: Placement) -> io::Result<()> {
        self.chosen
            .insert(name(console, hold).into(), placement.id().into());
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        write_atomic(&self.file, &serde_json::to_vec_pretty(&self.chosen)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_of_one_console_held_one_way_and_survives_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("data/placements.json");
        let mut placements = Placements::open(file.clone());
        assert_eq!(
            placements.get(Console::Ds, Hold::Landscape),
            Placement::Standard
        );
        placements
            .set(Console::Ds, Hold::Landscape, Placement::SideBySide)
            .unwrap();
        let again = Placements::open(file.clone());
        assert_eq!(
            again.get(Console::Ds, Hold::Landscape),
            Placement::SideBySide
        );
        assert_eq!(again.get(Console::Ds, Hold::Portrait), Placement::Standard);
        assert_eq!(
            again.get(Console::Gba, Hold::Landscape),
            Placement::Standard
        );
        // Of a version that has more of them, or a broken file.
        for written in [r#"{"ds-sideways":"of-another-version"}"#, "{"] {
            std::fs::write(&file, written).unwrap();
            let read = Placements::open(file.clone());
            assert_eq!(read.get(Console::Ds, Hold::Landscape), Placement::Standard);
        }
    }
}
