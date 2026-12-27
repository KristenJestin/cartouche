//! Draws the play screen into a picture, without a window nor any sound:
//!
//! `cargo run --example play_pictures -- ds --snap ds.png --realtime --at 2 --size 360x800 --scale 3`
//!
//! The first word is the console: `gba` or `ds`, played by a core that only draws a landscape
//! (`cartouche-emu/tests/fake-core`). A wide window is a computer's, without touch buttons. The rest
//! goes to Rune.

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};

use cartouche_app::library::Library;
use cartouche_app::{Folders, Machine, Source, app_that_plays};

fn main() {
    let words: Vec<String> = std::env::args().collect();
    let (file, script) = match words.get(1).map(String::as_str) {
        Some("gba") => ("a-game.gba", "picture=scene"),
        Some("ds") => ("a-game.nds", "screen=ds\npicture=scene"),
        _ => panic!("which console: gba or ds?"),
    };
    let folder = std::env::temp_dir().join("cartouche-play-pictures");
    std::fs::create_dir_all(&folder).expect("a folder for the game");
    std::fs::write(folder.join(file), script).expect("the game");
    let built = std::env::current_exe().expect("this program");
    let fake = built.with_file_name(format!(
        "../deps/{DLL_PREFIX}cartouche_fake_core{DLL_SUFFIX}"
    ));
    for core in ["mgba", "melondsds"] {
        let name = format!("{DLL_PREFIX}{core}_libretro{DLL_SUFFIX}");
        std::fs::copy(&fake, folder.join(name)).expect("the fake core is built with the examples");
    }
    let machine = Machine {
        folders: Folders {
            cores: folder.clone(),
            data: folder.join("data"),
        },
        speakers: None,
        touch_buttons: !words.iter().any(|word| word == "1280x800"),
    };
    let library = Source::Library(Library::default());
    app_that_plays(library, None, machine, Some(folder.join(file))).run();
}
