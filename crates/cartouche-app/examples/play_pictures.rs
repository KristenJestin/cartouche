//! Draws the play screen into a picture, without a window nor any sound:
//!
//! `cargo run --example play_pictures -- ds --snap ds.png --realtime --at 2 --size 360x800 --scale 3`
//!
//! The first word is the console: `gba` or `ds`, then may come what a gamepad did: `pad` (it is
//! connected), `stylus`, `pause`, `keys` (their screen) or `changed` (with one changed and one
//! awaited). The game is played by a core that only draws a landscape
//! (`cartouche-emu/tests/fake-core`). A wide window is a computer's, without touch buttons. The rest
//! goes to Rune.

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};

use cartouche_app::library::Library;
use cartouche_app::{Folders, Machine, Source, app_that_plays};
use cartouche_input::{Axis, Control, Device, Event, Way};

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
    let app = app_that_plays(library, None, machine, Some(folder.join(file)));
    let state = app.handle();
    let mut events = did(words.get(2).map_or("", String::as_str));
    if !events.is_empty() {
        let gamepad = Device {
            name: "Xbox Wireless Controller".into(),
            vendor: 0x045e,
            product: 0x0b13,
            has_face_buttons: true,
            has_directions: true,
            ..Device::default()
        };
        events.insert(0, Event::Came(1, gamepad));
    }
    std::thread::spawn(move || {
        // The game is there by then.
        std::thread::sleep(std::time::Duration::from_millis(800));
        for event in events {
            std::thread::sleep(std::time::Duration::from_millis(80));
            state.update_if(move |state, tx| state.gamepad(event, tx));
        }
    });
    app.run();
}

fn did(what: &str) -> Vec<Event> {
    let hits = |controls: &[Control]| {
        let both = controls
            .iter()
            .map(|control| [true, false].map(|pressed| Event::Button(1, *control, pressed)));
        both.flatten().collect::<Vec<_>>()
    };
    let down = Control::Dpad(Way::Down);
    let right = Control::Dpad(Way::Right);
    let keys = [Control::Middle, down, right, Control::South];
    let changed = [Control::South, Control::R3, down, Control::R3];
    match what {
        "pad" => hits(&[Control::East]),
        "stylus" => vec![
            Event::Axis(1, Axis::RightX, 0.6),
            Event::Axis(1, Axis::RightY, -0.4),
        ],
        "pause" => hits(&keys[..2]),
        "keys" => hits(&keys),
        "changed" => hits(&[&keys[..], &changed[..]].concat()),
        _ => Vec::new(),
    }
}
