//! Draws the page of a game into pictures, without a window nor any sound, with invented games and
//! the core of the tests:
//!
//! `cargo run --example page_pictures -- <folder> [360x800@3]`

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use cartouche_app::library::{Game, Library as Shown, Place};
use cartouche_app::{Folders, Games, Machine, Source, State, app, app_that_plays, invented};
use cartouche_library::{Error, Files, Library, Secret, Vault};
use rune::BackGestureEvent;
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};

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

/// What makes a game another one.
type Change = fn(&mut Game);

struct Screen {
    stepper: HeadlessStepper<State>,
    folder: PathBuf,
}

impl Screen {
    fn new(app: rune::App<State>, folder: &Path, window: &str) -> Screen {
        let (size, scale) = window.split_once('@').unwrap_or((window, "1"));
        let (width, height) = size.split_once('x').expect("a width and a height");
        let number = |text: &str| text.parse::<f32>().unwrap();
        let config = HeadlessStepperConfig::default()
            .size(number(width), number(height))
            .scale(number(scale));
        Screen {
            stepper: app.headless_stepper(config).unwrap(),
            folder: folder.to_owned(),
        }
    }

    fn until(&mut self, what: &str, is: impl Fn(&mut Screen) -> bool) {
        let start = Instant::now();
        while !is(self) {
            assert!(start.elapsed() < Duration::from_secs(30), "never: {what}");
            self.stepper.step_frame().unwrap();
        }
        self.rest(700);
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
        self.until(key, |screen| screen.stepper.runtime().find(key).is_some());
        self.stepper.runtime_mut().click(key);
        self.rest(700);
    }

    fn draw(&mut self, name: &str) {
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let file = self.folder.join(format!("{name}.png"));
        write_png(&file, frame.width, frame.height, &frame.bytes).unwrap();
    }
}

fn elsewhere(done: u64, downloading: bool) -> Place {
    Place::Elsewhere {
        done,
        total: 64 << 20,
        downloading,
    }
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("the folder of the pictures"));
    let window = std::env::args().nth(2).unwrap_or("360x800@3".into());
    std::fs::create_dir_all(&folder).unwrap();
    let cache = std::env::temp_dir().join("cartouche-pictures");
    let few = invented::few(&cache).expect("the covers are drawn");
    let few = few.games().to_vec();
    let states: [(&str, Change); 6] = [
        ("played", |_| {}),
        ("new", |game| {
            (game.last_played, game.picture) = (None, None)
        }),
        ("bare", |game| {
            (game.last_played, game.picture) = (None, None);
            (game.cover, game.logo) = (None, None);
            game.title = "Moss Harbour".into();
        }),
        ("elsewhere", |game| {
            (game.last_played, game.picture) = (None, None);
            game.place = elsewhere(0, false);
        }),
        ("coming", |game| {
            (game.last_played, game.picture) = (None, None);
            game.place = elsewhere(27 << 20, true);
        }),
        ("long", |game| {
            game.logo = None;
            game.title =
                "Les Très Longues Aventures du Capitaine Mirabelle au Pays des Nuages".into();
        }),
    ];
    for (name, change) in states {
        let mut second = few[1].clone();
        change(&mut second);
        let mut first = few[0].clone();
        first.last_played = Some(SystemTime::now());
        let source = Source::Library(Shown::new(vec![first, second]));
        let mut screen = Screen::new(app(source), &folder, &window);
        screen.rest(700);
        screen.click("card-1");
        screen.draw(name);
    }

    // One that is really played, for its saves.
    let device = tempfile::tempdir().unwrap();
    let fake = std::env::current_exe().unwrap().with_file_name(format!(
        "../deps/{DLL_PREFIX}cartouche_fake_core{DLL_SUFFIX}"
    ));
    let core = format!("{DLL_PREFIX}melondsds_libretro{DLL_SUFFIX}");
    std::fs::copy(&fake, device.path().join(core)).unwrap();
    let data = device.path().join("data");
    let library = data.join("library");
    let kept = Library::open(&library).unwrap();
    for (name, last) in [("Mist Lanterns.nds", 258), ("Tin Garden.nds", 259)] {
        let game = device.path().join(name);
        let script = format!("save=8192\nwrite=250-{last}\nscreen=ds\npicture=scene");
        std::fs::write(&game, script).unwrap();
        kept.add(&Files::new([game])).unwrap();
    }
    drop(kept);
    let machine = Machine {
        folders: Folders {
            cores: device.path().to_owned(),
            data,
        },
        speakers: None,
        touch_buttons: !window.starts_with("1280"),
    };
    let games = Games::new(library, device.path().join("cache"), Arc::new(NoVault));
    let app = app_that_plays(Source::Games(games), None, machine, None);
    let mut screen = Screen::new(app, &folder, &window);
    let back = |screen: &mut Screen| {
        let runtime = screen.stepper.runtime_mut();
        runtime.back_gesture(BackGestureEvent::Committed);
        screen.rest(700);
    };
    screen.click("card-1");
    screen.draw("saves-none");
    for _ in 0..3 {
        screen.click("game-main");
        screen.rest(4500);
        back(&mut screen);
        screen.click("snapshot");
        screen.click("leave-game");
        screen.rest(2000);
    }
    screen.draw("saves");
    screen.stepper.runtime_mut().key(rune::Key::Down.into());
    screen.rest(400);
    screen.draw("saves-focus");
    screen.click("game-all-saves");
    screen.draw("saves-all");
}
