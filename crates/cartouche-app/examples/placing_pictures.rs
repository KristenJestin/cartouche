//! Draws a game with its touch buttons, each placement of them and the menu into pictures, without a
//! window nor any sound, with the core of the tests, which only draws a landscape:
//!
//! `cargo run --example placing_pictures -- <folder> ds|gba [360x800@3]`
//!
//! 1280x800 is a computer's window, without touch buttons.

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cartouche_app::library::Library;
use cartouche_app::{Folders, Machine, Source, State, app_that_plays};
use cartouche_input::{Control, Device, Event};
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{BackGestureEvent, TouchPhase};

struct Screen {
    stepper: HeadlessStepper<State>,
    folder: PathBuf,
    name: String,
    now: f64,
}

impl Screen {
    fn rest(&mut self, milliseconds: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(milliseconds) {
            self.stepper.step_frame().unwrap();
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    fn click(&mut self, key: &str) {
        self.stepper.runtime_mut().click(key);
        self.rest(500);
    }

    fn back(&mut self) {
        let runtime = self.stepper.runtime_mut();
        runtime.back_gesture(BackGestureEvent::Committed);
        self.rest(500);
    }

    /// A finger comes on this part of what `key` names, or leaves it.
    fn touch(&mut self, id: u64, phase: TouchPhase, key: &str, part: (f32, f32)) {
        self.now += 0.1;
        let runtime = self.stepper.runtime_mut();
        let [x, y, width, height] = runtime.presented(key).unwrap().0;
        let at = (x + width * part.0, y + height * part.1);
        runtime.touch(id, phase, at.0, at.1, self.now);
        self.rest(200);
    }

    fn draw(&mut self, what: &str) {
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let file = self.folder.join(format!("{}-{what}.png", self.name));
        write_png(&file, frame.width, frame.height, &frame.bytes).unwrap();
    }
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let folder = PathBuf::from(words.first().expect("the folder of the pictures"));
    let (file, script) = match words.get(1).map(String::as_str) {
        Some("gba") => ("Comet Drift.gba", "picture=scene"),
        Some("ds") => ("Mist Lanterns.nds", "screen=ds\npicture=scene"),
        _ => panic!("which console: gba or ds?"),
    };
    let window = words.get(2).map_or("360x800@3", String::as_str);
    let (size, scale) = window.split_once('@').unwrap_or((window, "1"));
    let (width, height) = size.split_once('x').expect("a width and a height");
    let number = |text: &str| text.parse::<f32>().unwrap();
    let (width, height) = (number(width), number(height));
    let touch_buttons = size != "1280x800";
    std::fs::create_dir_all(&folder).unwrap();

    let device = tempfile::tempdir().unwrap();
    let fake = std::env::current_exe().unwrap().with_file_name(format!(
        "../deps/{DLL_PREFIX}cartouche_fake_core{DLL_SUFFIX}"
    ));
    for core in ["mgba", "melondsds"] {
        let name = format!("{DLL_PREFIX}{core}_libretro{DLL_SUFFIX}");
        std::fs::copy(&fake, device.path().join(name)).unwrap();
    }
    std::fs::write(device.path().join(file), script).unwrap();
    let machine = Machine {
        folders: Folders {
            cores: device.path().to_owned(),
            data: device.path().join("data"),
        },
        speakers: None,
        touch_buttons,
    };
    let library = Source::Library(Library::default());
    let app = app_that_plays(library, None, machine, Some(device.path().join(file)));
    let config = HeadlessStepperConfig::default()
        .size(width, height)
        .scale(number(scale));
    let mut screen = Screen {
        stepper: app.headless_stepper(config).unwrap(),
        folder,
        name: format!("{}-{size}", words[1]),
        now: 0.0,
    };
    screen.rest(1500);

    if touch_buttons {
        let others: &[&str] = match (words[1].as_str(), width > height) {
            ("ds", true) => &["balanced", "side-by-side"],
            ("ds", false) => &["stylus"],
            (_, true) => &["full-height"],
            (_, false) => &["higher"],
        };
        for placement in others.iter().chain(&["standard"]) {
            screen.click("menu");
            screen.click("placement");
            screen.click(&format!("placement-{placement}"));
            screen.draw(placement);
        }
        screen.touch(1, TouchPhase::Started, "a", (0.5, 0.5));
        screen.touch(2, TouchPhase::Started, "dpad", (0.8, 0.2));
        screen.draw("held");
        screen.touch(1, TouchPhase::Ended, "a", (0.5, 0.5));
        screen.touch(2, TouchPhase::Ended, "dpad", (0.8, 0.2));
        screen.click("menu");
        screen.draw("menu");
        screen.click("placement");
        screen.draw("placements");
        screen.back();
        screen.click("reset-game");
        screen.draw("reset");
        screen.back();
        screen.back();
    }
    let gamepad = Device {
        name: "A gamepad".into(),
        has_face_buttons: true,
        has_directions: true,
        ..Device::default()
    };
    let says = |screen: &mut Screen, event: Event| {
        let runtime = screen.stepper.runtime_mut();
        runtime.update(move |state: &mut State, tx| {
            state.gamepad(event, tx);
        });
        screen.rest(300);
    };
    says(&mut screen, Event::Came(1, gamepad));
    screen.draw("gamepad");
    says(&mut screen, Event::Button(1, Control::Middle, true));
    says(&mut screen, Event::Button(1, Control::Middle, false));
    screen.draw("gamepad-menu");
}
