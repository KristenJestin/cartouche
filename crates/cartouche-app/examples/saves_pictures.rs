//! Draws the menu of a game and its saves into pictures, without a window nor any sound, with the
//! core of the tests, which only draws a landscape:
//!
//! `cargo run --example saves_pictures -- <folder> [360x800@3]`

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use cartouche_app::{Folders, Games, Machine, Source, State, app_that_plays};
use cartouche_core::{EntryId, Received, Timeline};
use cartouche_emu::System;
use cartouche_library::{Error, Files, Library, Secret, Vault};
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{BackGestureEvent, FileHandle};

struct NoVault;

impl Vault for NoVault {
    fn read(&self) -> Result<Option<Secret>, Error> {
        Ok(None)
    }
    fn write(&self, _: &Secret) -> Result<(), Error> {
        Ok(())
    }
    fn forget(&self) -> Result<(), Error> {
        Ok(())
    }
}

struct Screen {
    stepper: HeadlessStepper<State>,
    folder: PathBuf,
}

impl Screen {
    fn shows(&mut self, key: &str) -> bool {
        self.stepper.runtime().find(key).is_some()
    }

    fn until(&mut self, what: &str, is: impl Fn(&mut Screen) -> bool) {
        let start = Instant::now();
        while !is(self) {
            assert!(start.elapsed() < Duration::from_secs(30), "never: {what}");
            self.stepper.step_frame().unwrap();
        }
        self.rest(500);
    }

    /// The game and the disk go on in real time.
    fn rest(&mut self, milliseconds: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(milliseconds) {
            self.stepper.step_frame().unwrap();
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    fn click(&mut self, key: &str) {
        self.until(key, |screen| screen.shows(key));
        self.stepper.runtime_mut().click(key);
        self.rest(500);
    }

    fn back(&mut self) {
        let runtime = self.stepper.runtime_mut();
        runtime.back_gesture(BackGestureEvent::Committed);
        self.rest(500);
    }

    fn leave(&mut self) {
        self.click("leave-game");
        self.until("the home", |screen| screen.shows("resume"));
    }

    fn import(&mut self, name: &str, bytes: Vec<u8>) {
        self.click("import-save");
        let file = FileHandle::from_bytes(name, bytes);
        let runtime = self.stepper.runtime_mut();
        runtime.resolve_file_dialog_handle(Some(file)).unwrap();
        self.until("it is said", |screen| screen.shows("saves-said"));
    }

    fn draw(&mut self, name: &str) {
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let file = self.folder.join(format!("{name}.png"));
        write_png(&file, frame.width, frame.height, &frame.bytes).unwrap();
    }
}

/// Saves of the days before, made on another device; one of them is then damaged.
fn add_older(data: &Path) {
    let mut games = std::fs::read_dir(data.join("saves")).unwrap().flatten();
    let game = games.next().unwrap().path();
    let timeline = Timeline::open(&game, System::Ds).unwrap();
    for each in 0..26_u8 {
        let hours = 20 + 9 * u64::from(26 - each);
        let received = Received {
            id: EntryId::parse(&format!("{each:032x}")).unwrap(),
            from: "Living room".into(),
            time: SystemTime::now() - Duration::from_secs(hours * 3600 + u64::from(each) * 431),
            save: vec![each; 8192],
        };
        timeline.receive(received).unwrap();
    }
    let hurt = format!("{:032x}", 24);
    for entry in std::fs::read_dir(game.join("entries")).unwrap().flatten() {
        if entry.file_name().to_string_lossy().contains(&hurt) {
            std::fs::write(entry.path(), "not an entry").unwrap();
        }
    }
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("the folder of the pictures"));
    let window = std::env::args().nth(2).unwrap_or("360x800@3".into());
    let (size, scale) = window.split_once('@').unwrap_or((&window, "1"));
    let (width, height) = size.split_once('x').expect("a width and a height");
    let number = |text: &str| text.parse::<f32>().unwrap();
    std::fs::create_dir_all(&folder).unwrap();

    let device = tempfile::tempdir().unwrap();
    let fake = std::env::current_exe().unwrap().with_file_name(format!(
        "../deps/{DLL_PREFIX}cartouche_fake_core{DLL_SUFFIX}"
    ));
    let core = format!("{DLL_PREFIX}melondsds_libretro{DLL_SUFFIX}");
    std::fs::copy(&fake, device.path().join(core)).unwrap();
    let game = device.path().join("Mist Lanterns.nds");
    let script = "save=8192\nwrite=250-258\nscreen=ds\npicture=scene";
    std::fs::write(&game, script).unwrap();
    let data = device.path().join("data");
    let library = data.join("library");
    let kept = Library::open(&library).unwrap();
    kept.add(&Files::new([game])).unwrap();
    drop(kept);
    let machine = Machine {
        folders: Folders {
            cores: device.path().to_owned(),
            data: data.clone(),
        },
        speakers: None,
        touch_buttons: size != "1280x800",
    };
    let games = Games::new(library, device.path().join("cache"), Arc::new(NoVault));
    let app = app_that_plays(Source::Games(games), None, machine, None);
    let config = HeadlessStepperConfig::default()
        .size(number(width), number(height))
        .scale(number(scale));
    let mut screen = Screen {
        stepper: app.headless_stepper(config).unwrap(),
        folder,
    };

    screen.click("resume");
    screen.until("the game", |screen| screen.shows("top-screen"));
    screen.back();
    screen.draw("menu");
    screen.click("saves-in-game");
    screen.draw("list-empty");
    screen.back();
    screen.click("reset-game");
    screen.draw("reset");
    screen.click("cancel-reset");
    screen.back();
    screen.click("snapshot");
    screen.draw("snapshot-kept");
    screen.click("saves-in-game");
    screen.draw("list-reminder");
    screen.back();
    screen.click("resume-game");
    // It saves by itself, then goes on.
    screen.rest(5000);
    screen.back();
    screen.click("snapshot");
    screen.click("resume-game");
    screen.rest(500);
    screen.back();
    screen.leave();
    screen.draw("home");
    screen.click("saves");
    screen.draw("list-short");
    screen.import("photo.sav", vec![1; 5000]);
    screen.draw("import-refused");
    screen.back();
    add_older(&data);
    // Then they play here again.
    screen.click("resume");
    screen.until("the game", |screen| screen.shows("top-screen"));
    screen.rest(1200);
    screen.back();
    screen.click("snapshot");
    screen.leave();
    screen.click("saves");
    screen.draw("list-long");
    screen.click("to-day-3");
    screen.draw("list-day");
    let runtime = screen.stepper.runtime_mut();
    runtime.update(|_: &mut State, tx| tx.scroll_to_y("saves-list", 0.0));
    screen.rest(300);
    let runtime = screen.stepper.runtime_mut();
    runtime.update(|_: &mut State, tx| tx.scroll_to_y("saves-list", 460.0));
    screen.rest(600);
    screen.draw("list-unreadable");
}
