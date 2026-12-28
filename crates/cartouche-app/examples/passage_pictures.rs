//! Draws each step between the home and a game into pictures, without a window nor any sound, with
//! the core of the tests and made-up games:
//!
//! `cargo run --example passage_pictures -- <folder> [360x800@3] [ds] [how many games]`

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cartouche_app::{Folders, Games, Machine, Source, State, app_that_plays};
use cartouche_library::{Error, Files, Library, Secret, Vault};
use rune::BackGestureEvent;
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};

const NAMES: [&str; 12] = [
    "Mist Lanterns",
    "Comet Drift",
    "Paper Harbor",
    "Tiny Glacier",
    "Copper Orchard",
    "Night Ferry",
    "Quiet Orbit",
    "Amber Reef",
    "Lost Kites",
    "Velvet Mine",
    "Salt Comet",
    "Iron Meadow",
];

/// The screen is drawn sixty times a second, and a step stays for a fifteenth of one.
const FRAMES_PER_STEP: usize = 4;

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
    fn shows(&self, key: &str) -> bool {
        self.stepper.runtime().find(key).is_some()
    }

    /// The game and the disk go on in real time.
    fn frame(&mut self) {
        self.stepper.step_frame().unwrap();
        std::thread::sleep(Duration::from_millis(16));
    }

    fn until(&mut self, what: &str, is: impl Fn(&Screen) -> bool) {
        let start = Instant::now();
        while !is(self) {
            assert!(start.elapsed() < Duration::from_secs(30), "never: {what}");
            self.frame();
        }
    }

    fn rest(&mut self) {
        for _ in 0..90 {
            self.frame();
        }
    }

    fn is_passing(&self) -> bool {
        self.shows("passage") || self.shows("holes")
    }

    /// Every step from here, and what is there once it is over.
    fn draw_steps(&mut self, name: &str) {
        self.until(name, Screen::is_passing);
        let mut step = 1;
        while self.is_passing() && step < 40 {
            self.draw(&format!("{name}-{step:02}"));
            for _ in 0..FRAMES_PER_STEP {
                self.frame();
            }
            step += 1;
        }
        self.draw(&format!("{name}-{step:02}"));
        self.rest();
        self.draw(&format!("{name}-rest"));
    }

    fn draw(&mut self, name: &str) {
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let file = self.folder.join(format!("{name}.png"));
        write_png(&file, frame.width, frame.height, &frame.bytes).unwrap();
    }
}

fn install(device: &Path, extension: &str, count: usize) {
    let built = std::env::current_exe().unwrap();
    let fake = built.with_file_name(format!(
        "../deps/{DLL_PREFIX}cartouche_fake_core{DLL_SUFFIX}"
    ));
    for core in ["mgba", "melondsds"] {
        let core = format!("{DLL_PREFIX}{core}_libretro{DLL_SUFFIX}");
        std::fs::copy(&fake, device.join(core)).unwrap();
    }
    let screen = if extension == "nds" { "ds" } else { "gba" };
    let kept = Library::open(&device.join("data/library")).unwrap();
    for (rank, name) in NAMES[..count].iter().enumerate() {
        let game = device.join(format!("{name}.{extension}"));
        // A game is known by what is in its file.
        let script = format!("save=8192\nscreen={screen}\npicture=scene\nquiet=0-{rank}");
        std::fs::write(&game, script).unwrap();
        kept.add(&Files::new([game])).unwrap();
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let folder = PathBuf::from(arguments.next().expect("the folder of the pictures"));
    let window = arguments.next().unwrap_or("360x800@3".into());
    let extension = match arguments.next().as_deref() {
        Some("gba") => "gba",
        _ => "nds",
    };
    let count = arguments.next().map_or(3, |count| count.parse().unwrap());
    let (size, scale) = window.split_once('@').unwrap_or((&window, "1"));
    let (width, height) = size.split_once('x').expect("a width and a height");
    let number = |text: &str| text.parse::<f32>().unwrap();
    std::fs::create_dir_all(&folder).unwrap();

    let device = tempfile::tempdir().unwrap();
    install(device.path(), extension, count);
    let data = device.path().join("data");
    let machine = Machine {
        folders: Folders {
            cores: device.path().to_owned(),
            data: data.clone(),
        },
        speakers: None,
        touch_buttons: size != "1280x800",
    };
    let cache = device.path().join("cache");
    let games = Games::new(data.join("library"), cache, Arc::new(NoVault));
    let app = app_that_plays(Source::Games(games), None, machine, None);
    let config = HeadlessStepperConfig::default()
        .size(number(width), number(height))
        .scale(number(scale));
    let mut screen = Screen {
        stepper: app.headless_stepper(config).unwrap(),
        folder,
    };

    screen.until("the home", |screen| screen.shows("resume"));
    screen.rest();
    screen.draw("a-home");
    // It was never played: the home goes away.
    screen.stepper.runtime_mut().click("resume");
    screen.draw_steps("b-first-start");
    // It becomes the picture of the home, then the game again.
    let runtime = screen.stepper.runtime_mut();
    runtime.back_gesture(BackGestureEvent::Committed);
    screen.rest();
    screen.stepper.runtime_mut().click("leave-game");
    screen.draw_steps("c-leave");
    screen.stepper.runtime_mut().click("resume");
    screen.draw_steps("d-start");
}
