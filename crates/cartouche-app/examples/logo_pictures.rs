//! Draws the logo at each moment the player waits, step by step, and says what an image costs while
//! it moves, without a window nor any sound, with invented games and the server of the tests:
//!
//! `cargo run --release --example logo_pictures -- <folder> [360x800@3]`
//!
//! Each moment gives a whole picture and one of the logo alone for each of its poses, named after
//! the milliseconds since the first.

#[path = "../../cartouche-romm/tests/fake/mod.rs"]
mod fake;

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cartouche_app::library::{Game, Library as Shown, Place};
use cartouche_app::update::{self, Installer, Step, Updates};
use cartouche_app::{
    Folders, Games, Machine, Source, State, app, app_that_opens, app_that_plays, app_with, invented,
};
use cartouche_library::{Files, Library};
use fake::{Answer, FakeRomm};
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{BackGestureEvent, NetworkKind, NetworkStatus};

const NAME: &str = "Mist Lanterns.nds";
const SCRIPT: &str = "save=8192\nwrite=60-68\nscreen=ds\npicture=scene";

struct Screen {
    stepper: HeadlessStepper<State>,
    folder: PathBuf,
    scale: f32,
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
            scale: number(scale),
        }
    }

    fn until(&mut self, key: &str) {
        let start = Instant::now();
        while self.stepper.runtime().find(key).is_none() {
            assert!(start.elapsed() < Duration::from_secs(30), "never: {key}");
            self.rest(10);
        }
    }

    /// The game, the disk and the server go on in real time.
    fn rest(&mut self, milliseconds: u64) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(milliseconds) {
            self.stepper.step_frame().unwrap();
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    fn click(&mut self, key: &str) {
        self.until(key);
        self.stepper.runtime_mut().click(key);
    }

    fn draw(&mut self, name: &str) {
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let file = self.folder.join(format!("{name}.png"));
        write_png(&file, frame.width, frame.height, &frame.bytes).unwrap();
    }

    /// What is drawn where the logo is, the one on top.
    fn logo(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        let all = self.stepper.runtime().elements();
        let logo = all
            .iter()
            .rfind(|each| matches!(each.key.as_deref(), Some("logo" | "opening-cartridge")))?;
        let [x, y, width, height] = logo.rect.map(|side| (side * self.scale).round() as usize);
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let line = frame.width as usize * 4;
        let rows = frame.bytes.chunks_exact(line).skip(y).take(height);
        let part: Vec<u8> = rows
            .flat_map(|row| &row[x * 4..(x + width) * 4])
            .copied()
            .collect();
        Some((width as u32, height as u32, part))
    }

    /// Each pose of the logo during these images, and the whole picture `at` one of them.
    fn follow(&mut self, name: &str, images: usize, at: usize) {
        let mut last = Vec::new();
        for image in 0..images {
            self.stepper.step_frame().unwrap();
            std::thread::sleep(Duration::from_millis(4));
            if image == at {
                self.draw(name);
            }
            if let Some((width, height, part)) = self.logo()
                && part != last
            {
                let file = format!("{name}-pose-{:05}.png", image * 1000 / 60);
                write_png(&self.folder.join(file), width, height, &part).unwrap();
                last = part;
            }
        }
    }

    /// Whole pictures, one for each step of what moves.
    fn steps(&mut self, name: &str, steps: usize) {
        self.stepper.step_frame().unwrap();
        let mut last = self.logo().map(|logo| logo.2);
        self.draw(&format!("{name}-0"));
        let mut step = 1;
        for _ in 0..600 {
            self.stepper.step_frame().unwrap();
            let logo = self.logo().map(|logo| logo.2);
            if step < steps && logo != last {
                self.draw(&format!("{name}-{step}"));
                (step, last) = (step + 1, logo);
            }
        }
    }

    /// Whole pictures of the poses it has until this is there. The images are as fast as they can,
    /// so that what the disk does seems slow.
    fn steps_until(&mut self, name: &str, most: usize, is: impl Fn(&Screen) -> bool) {
        self.draw(&format!("{name}-0"));
        let mut last = self.logo().map(|logo| logo.2);
        let mut step = 1;
        for _ in 0..100_000 {
            if is(self) {
                return;
            }
            self.stepper.step_frame().unwrap();
            let logo = self.logo().map(|logo| logo.2);
            if step < most && logo != last {
                self.draw(&format!("{name}-{step}"));
                (step, last) = (step + 1, logo);
            }
        }
        panic!("never: the end of {name}");
    }

    /// From the top.
    fn keys(&self, start: &str) -> Vec<String> {
        let all = self.stepper.runtime().elements().into_iter();
        let keys = all.filter_map(|each| Some((each.rect[1], each.key?.to_string())));
        let mut keys: Vec<_> = keys.filter(|(_, key)| key.starts_with(start)).collect();
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        keys.into_iter().map(|(_, key)| key).collect()
    }

    /// The middle and the longest of what images cost: the update, then what draws it.
    fn costs(&mut self, name: &str, images: usize) {
        let mut times: Vec<[f64; 2]> = (0..images)
            .map(|_| {
                let times = self.stepper.step_frame().unwrap();
                [times.update_ms, times.encode_ms]
            })
            .collect();
        let mut of = |which: usize| {
            times.sort_by(|a, b| a[which].total_cmp(&b[which]));
            let at = |part: usize| times[(images - 1) * part / 100][which];
            format!("{:.3} / {:.3} / {:.3}", at(50), at(95), at(100))
        };
        println!("{name}: update {} ms, encode {} ms", of(0), of(1));
    }
}

struct Nobody;

impl Installer for Nobody {
    fn install(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
}

/// Lets no request with this in it be answered for as long as it holds.
fn holds(server: &FakeRomm, method: &'static str, part: &'static str) -> Arc<AtomicBool> {
    let is_open = Arc::new(AtomicBool::new(false));
    let seen = is_open.clone();
    server.instead(move |request| {
        let is_one = request.method == method && request.path.contains(part);
        while is_one && !seen.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    });
    is_open
}

fn coming(game: &Game, done: u64) -> Game {
    Game {
        last_played: None,
        picture: None,
        place: Place::Elsewhere {
            done: done << 20,
            total: 64 << 20,
            downloading: true,
        },
        ..game.clone()
    }
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("the folder of the pictures"));
    let window = std::env::args().nth(2).unwrap_or("360x800@3".into());
    std::fs::create_dir_all(&folder).unwrap();
    let covers = std::env::temp_dir().join("cartouche-pictures");
    let few = invented::few(&covers).expect("the covers are drawn");
    let few = few.games().to_vec();
    let of = |games: Vec<Game>| {
        let source = Source::Library(Shown::new(games));
        Screen::new(app(source), &folder, &window)
    };

    // The app opens: whole pictures, a step of the logo each.
    for (name, games) in [("opening", few.clone()), ("opening-empty", Vec::new())] {
        let machine = Machine {
            folders: Folders {
                cores: folder.clone(),
                data: folder.clone(),
            },
            speakers: None,
            touch_buttons: true,
        };
        let source = Source::Library(Shown::new(games));
        let app = app_that_opens(source, None, machine, None);
        let mut screen = Screen::new(app, &folder, &window);
        screen.steps(name, 8);
        screen.costs(&format!("{name}, over"), 120);
    }

    // No game yet.
    let mut screen = of(Vec::new());
    screen.follow("empty", 660, 90);
    screen.costs("no game, still", 300);
    let mut screen = of(Vec::new());
    screen.rest(1500);
    screen.costs("no game, the logo moves", 300);

    // A game that comes, here and there.
    for (n, done) in [0, 12, 24, 33, 48, 63, 64].into_iter().enumerate() {
        let mut screen = of(vec![coming(&few[n % 3], done)]);
        screen.rest(1000);
        screen.follow(&format!("coming-{n}"), 1, 0);
        if done == 33 {
            screen.costs("home, a game comes", 300);
            let mut screen = of(vec![few[1].clone(), coming(&few[0], done)]);
            screen.click("card-1");
            screen.rest(1500);
            screen.follow("coming-page", 1, 0);
        }
    }
    let mut screen = of(few.clone());
    screen.rest(1500);
    screen.follow("home", 1, 0);
    screen.costs("home, still", 300);

    // What only a server shows.
    let device = tempfile::tempdir().unwrap();
    let fake = std::env::current_exe().unwrap().with_file_name(format!(
        "../deps/{DLL_PREFIX}cartouche_fake_core{DLL_SUFFIX}"
    ));
    let core = format!("{DLL_PREFIX}melondsds_libretro{DLL_SUFFIX}");
    std::fs::copy(&fake, device.path().join(core)).unwrap();
    let launch = |server: &FakeRomm, name: &str| {
        let data = device.path().join(name);
        let machine = Machine {
            folders: Folders {
                cores: device.path().to_owned(),
                data: data.clone(),
            },
            speakers: None,
            touch_buttons: !window.starts_with("1280"),
        };
        let cache = data.join("cache");
        let games = Games::new(data.join("library"), cache, server.signed_in());
        let app = app_that_plays(Source::Games(games), None, machine, None);
        Screen::new(app, &folder, &window)
    };
    let has_game = |name: &str| {
        let game = device.path().join(NAME);
        std::fs::write(&game, SCRIPT).unwrap();
        let kept = Library::open(&device.path().join(name).join("library")).unwrap();
        kept.add(&Files::new([game])).unwrap();
    };

    // A download that fails, then once more.
    let server = FakeRomm::start();
    let mut long = SCRIPT.as_bytes().to_vec();
    long.resize(1 << 20, b'\n');
    server.has(7, NAME, &long);
    let mut screen = launch(&server, "failure");
    screen.until("resume");
    screen.rest(1500);
    server.instead(|request| {
        let is_file = request.path.contains("/files/");
        is_file.then(|| Answer::detail(404, "Not found"))
    });
    screen.click("resume");
    screen.follow("failed", 90, 89);
    let gate = holds(&server, "GET", "/files/");
    screen.click("resume");
    screen.follow("again", 90, 20);
    gate.store(true, Ordering::SeqCst);

    // The server is away.
    let server = FakeRomm::start();
    let is_awake = Arc::new(AtomicBool::new(false));
    let seen = is_awake.clone();
    server.instead(move |_| {
        while !seen.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Some(Answer::detail(503, "Busy"))
    });
    has_game("away");
    let mut screen = launch(&server, "away");
    screen.until("resume");
    screen.rest(1500);
    is_awake.store(true, Ordering::SeqCst);
    screen.follow("away", 90, 89);

    // Its saves go and come.
    let server = FakeRomm::start();
    server.has(7, NAME, SCRIPT.as_bytes());
    has_game("shared");
    let mut screen = launch(&server, "shared");
    screen.until("resume");
    screen.rest(1500);
    let network = |screen: &mut Screen| {
        let online = NetworkStatus::online_with(NetworkKind::Wifi);
        for status in [NetworkStatus::OFFLINE, online] {
            screen.stepper.runtime_mut().set_network_status(status);
            screen.rest(50);
        }
    };
    let gate = holds(&server, "POST", "/saves");
    screen.click("resume");
    screen.until("top-screen");
    screen.rest(2500);
    let runtime = screen.stepper.runtime_mut();
    runtime.back_gesture(BackGestureEvent::Committed);
    screen.click("leave-game");
    screen.until("resume");
    screen.rest(1500);
    screen.follow("sending", 90, 60);
    screen.costs("home, a save leaves", 300);
    gate.store(true, Ordering::SeqCst);
    screen.rest(1500);
    server.has_save(9, 7, "Mist Lanterns 9.sav", &[9; 8192]);
    server.state().saves.last_mut().unwrap().0["updated_at"] = "2027-01-05T03:04:05+00:00".into();
    let gate = holds(&server, "GET", "/content");
    network(&mut screen);
    screen.rest(800);
    screen.follow("receiving", 90, 60);
    gate.store(true, Ordering::SeqCst);
    drop(screen);

    // A save that is looked for, over each of these pictures.
    for (n, game) in few.iter().enumerate() {
        let server = FakeRomm::start();
        server.has(7, NAME, SCRIPT.as_bytes());
        server.has_save(3, 7, "Mist Lanterns.sav", &[1; 8192]);
        let name = format!("looking-{n}");
        has_game(&name);
        let cover = std::fs::read(game.cover.as_ref().expect("a cover")).unwrap();
        let is_open = Arc::new(AtomicBool::new(false));
        let seen = is_open.clone();
        server.instead(move |request| {
            while request.path.contains("/saves") && !seen.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            let is_cover = request.path.contains("/cover/");
            is_cover.then(|| Answer::new(200, cover.clone()))
        });
        let mut screen = launch(&server, &name);
        screen.until("resume");
        screen.rest(2500);
        screen.click("resume");
        screen.until("start-without");
        if n == 0 {
            screen.follow(&name, 150, 80);
            screen.costs("a save is looked for", 90);
        } else {
            screen.follow(&name, 60, 59);
        }
        is_open.store(true, Ordering::SeqCst);
    }

    // A game that is slow to start, then to go back to a moment.
    let server = FakeRomm::start();
    let kept = Library::open(&device.path().join("slow").join("library")).unwrap();
    let game = device.path().join(NAME);
    let slow = "pitch=0\n".repeat(20_000_000);
    std::fs::write(&game, format!("{slow}{SCRIPT}")).unwrap();
    kept.add(&Files::new([game])).unwrap();
    drop(kept);
    let mut screen = launch(&server, "slow");
    let plays = |screen: &Screen| screen.stepper.runtime().find("top-screen").is_some();
    screen.until("resume");
    screen.rest(1500);
    screen.click("resume");
    screen.until("top-screen");
    screen.rest(1500);
    let back = |screen: &mut Screen| {
        let runtime = screen.stepper.runtime_mut();
        runtime.back_gesture(BackGestureEvent::Committed);
        screen.rest(500);
    };
    back(&mut screen);
    screen.draw("kept-0");
    screen.click("snapshot");
    // The flash is an image long.
    let mut last = screen.logo().map(|logo| logo.2);
    let mut step = 1;
    for _ in 0..900 {
        screen.stepper.step_frame().unwrap();
        std::thread::sleep(Duration::from_millis(1));
        let logo = screen.logo().map(|logo| logo.2);
        if logo != last && step < 4 {
            screen.draw(&format!("kept-{step}"));
            (step, last) = (step + 1, logo);
        }
    }
    screen.click("resume-game");
    screen.rest(4000);
    back(&mut screen);
    screen.click("leave-game");
    screen.until("resume");
    screen.rest(2000);
    screen.click("resume");
    screen.steps_until("start", 6, plays);
    screen.until("top-screen");
    screen.rest(1500);
    back(&mut screen);
    screen.click("leave-game");
    screen.until("resume");
    screen.rest(2000);
    screen.click("saves");
    screen.rest(1500);
    // The one after where the player is.
    let rows = screen.keys("entry-");
    let other = rows.iter().find(|row| !row.starts_with(&rows[0]));
    screen.click(other.expect("another moment"));
    screen.rest(1000);
    let go = screen.keys("go-").pop().expect("its button");
    screen.click(&go);
    screen.steps_until("back", 12, plays);

    // A new version of the app comes.
    let place = update::Place {
        memory: device.path().join("updates.json"),
        download: device.path().join("update"),
    };
    let next = "0.2.0".parse().unwrap();
    let installed = "0.1.0".parse().unwrap();
    let updates = Updates::new(installed, "http://127.0.0.1:9", place, Nobody);
    updates.set_step(Step::Offered(next));
    let source = Source::Library(Shown::new(few.clone()));
    let app = app_with(source, Some(updates.clone()));
    let mut screen = Screen::new(app, &folder, &window);
    screen.rest(1500);
    screen.draw("update-0");
    let percents = [0, 20, 45, 70, 99].map(|percent| Step::Downloading(next, percent));
    let ends = [Step::Installing(next), Step::Failed(next)];
    for (n, step) in percents.into_iter().chain(ends).enumerate() {
        updates.set_step(step);
        screen.rest(900);
        screen.draw(&format!("update-{}", n + 1));
    }
    updates.set_step(Step::Downloading(next, 45));
    screen.rest(900);
    screen.costs("home, a version comes", 300);
}
