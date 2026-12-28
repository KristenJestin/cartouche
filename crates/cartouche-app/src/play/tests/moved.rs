//! A game started after an update moved the files of the version that runs.

use std::path::{Path, PathBuf};

use super::*;
use crate::update::{Installer, Place, Updates};

struct Moved(PathBuf);

impl Installer for Moved {
    fn install(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }

    fn emulators(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

#[test]
fn a_game_started_after_an_update_plays_with_the_emulators_of_the_version_that_runs() {
    let mut phone = Phone::playing(GBA, DESKTOP);
    let folder = phone.folder.path().to_owned();
    let moved = folder.join("moved");
    std::fs::create_dir(&moved).unwrap();
    phone.app.update(|state, tx| state.close_game(tx));
    phone.frame();
    for core in ["mgba", "melondsds"] {
        let name = format!("{DLL_PREFIX}{core}_libretro{DLL_SUFFIX}");
        std::fs::rename(folder.join(&name), moved.join(&name)).unwrap();
    }
    let place = Place {
        memory: folder.join("updates.json"),
        download: folder.join("update"),
    };
    let installed = "0.1.0".parse().unwrap();
    // Never started: it asks nobody anything.
    let updates = Updates::new(installed, "http://127.0.0.1:9", place, Moved(moved));
    phone
        .app
        .update(move |state, _| state.updates = Some(updates));
    phone.frame();
    phone.open_again();
}
