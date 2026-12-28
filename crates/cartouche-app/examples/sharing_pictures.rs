//! Draws what the player sees of the saves shared with their server into pictures, without a window
//! nor any sound, with the core and the made-up server of the tests:
//!
//! `cargo run --example sharing_pictures -- <folder> [360x800@3]`

#[path = "../../cartouche-romm/tests/fake/mod.rs"]
mod fake;

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cartouche_app::{Folders, Games, Machine, Source, State, app_that_plays};
use cartouche_library::{Files, Library};
use fake::{Answer, FakeRomm};
use rune::BackGestureEvent;
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};

const NAME: &str = "Mist Lanterns.nds";
const SCRIPT: &str = "save=8192\nwrite=60-68\nscreen=ds\npicture=scene";

struct Screen {
    stepper: HeadlessStepper<State>,
    folder: PathBuf,
}

impl Screen {
    fn shows(&mut self, key: &str) -> bool {
        self.stepper.runtime().find(key).is_some()
    }

    fn until(&mut self, key: &str) {
        let start = Instant::now();
        while !self.shows(key) {
            assert!(start.elapsed() < Duration::from_secs(30), "never: {key}");
            self.stepper.step_frame().unwrap();
        }
        self.rest(700);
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
        self.rest(100);
    }

    fn leave(&mut self) {
        let runtime = self.stepper.runtime_mut();
        runtime.back_gesture(BackGestureEvent::Committed);
        self.click("leave-game");
        self.until("resume");
    }

    fn back_to_the_app(&mut self) {
        for seen in [false, true] {
            self.stepper.runtime_mut().set_live_visible(seen);
            self.rest(100);
        }
    }

    fn draw(&mut self, name: &str) {
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let file = self.folder.join(format!("{name}.png"));
        write_png(&file, frame.width, frame.height, &frame.bytes).unwrap();
    }
}

/// What another app keeps of this moment: the bytes of the emulator, with the game's save in them.
fn moment(save: &[u8]) -> Vec<u8> {
    // A smaller one is known from the list alone not to load.
    let size: u32 = 17 << 20;
    let mut state = b"MELN".to_vec();
    state.extend([14, 0, 0, 0]);
    state.extend(size.to_le_bytes());
    state.extend([0; 4]);
    state.extend(save);
    state.resize(size as usize, 0);
    state
}

/// By another Cartouche, whose saves say when they were made.
fn another_device_plays(server: &FakeRomm, id: u64, save: &[u8]) {
    server.has_save(id, 7, "Mist Lanterns 2.sav", save);
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let made = since.as_secs() + 60 * id;
    let mut state = server.state();
    let save = &mut state.saves.last_mut().unwrap().0;
    let md5 = save["content_hash"].as_str().unwrap().to_owned();
    save["emulator"] = serde_json::Value::Null;
    save["file_name"] = format!("Mist Lanterns [cartouche {made} {md5} {made:032x}].sav").into();
}

fn install(device: &Path) -> Library {
    let built = std::env::current_exe().unwrap();
    let fake = built.with_file_name(format!(
        "../deps/{DLL_PREFIX}cartouche_fake_core{DLL_SUFFIX}"
    ));
    let core = format!("{DLL_PREFIX}melondsds_libretro{DLL_SUFFIX}");
    std::fs::copy(&fake, device.join(core)).unwrap();
    let game = device.join(NAME);
    std::fs::write(&game, SCRIPT).unwrap();
    let kept = Library::open(&device.join("data/library")).unwrap();
    kept.add(&Files::new([game])).unwrap();
    kept
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("the folder of the pictures"));
    let window = std::env::args().nth(2).unwrap_or("360x800@3".into());
    let (size, scale) = window.split_once('@').unwrap_or((&window, "1"));
    let (width, height) = size.split_once('x').expect("a width and a height");
    let number = |text: &str| text.parse::<f32>().unwrap();
    std::fs::create_dir_all(&folder).unwrap();

    let server = FakeRomm::start();
    server.has(7, NAME, SCRIPT.as_bytes());
    let device = tempfile::tempdir().unwrap();
    drop(install(device.path()));
    let data = device.path().join("data");
    let launch = || {
        let machine = Machine {
            folders: Folders {
                cores: device.path().to_owned(),
                data: data.clone(),
            },
            speakers: None,
            touch_buttons: size != "1280x800",
        };
        let cache = device.path().join("cache");
        let games = Games::new(data.join("library"), cache, server.signed_in());
        let app = app_that_plays(Source::Games(games), None, machine, None);
        let config = HeadlessStepperConfig::default()
            .size(number(width), number(height))
            .scale(number(scale));
        Screen {
            stepper: app.headless_stepper(config).unwrap(),
            folder: folder.clone(),
        }
    };
    let mut screen = launch();
    screen.until("resume");

    // The first time, with a server that takes its time.
    let is_open = Arc::new(AtomicBool::new(false));
    let seen = is_open.clone();
    server.has_save(3, 7, "Mist Lanterns.sav", &[1; 8192]);
    server.instead(move |request| {
        while request.path.contains("/saves") && !seen.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    });
    screen.click("resume");
    screen.until("start-without");
    screen.draw("looking");
    is_open.store(true, Ordering::SeqCst);
    screen.until("play-from-it");
    screen.draw("first-offer");
    drop(screen);
    server.has_state(3, 7, "Mist Lanterns.state", &moment(&[1; 8192]));
    let mut screen = launch();
    screen.until("resume");
    screen.rest(1500);
    screen.click("resume");
    screen.until("opens-on-moment");
    screen.draw("first-offer-moment");
    server.state().states.clear();
    // Closed without an answer. Meanwhile something that is no save arrives there.
    drop(screen);
    server.has_save(9, 7, "Mist Lanterns 9.sav", b"PK\x03\x04 not a zip");
    server.state().saves.last_mut().unwrap().0["updated_at"] = "2026-01-05T03:04:05+00:00".into();
    let mut screen = launch();
    screen.until("resume");
    screen.rest(1500);
    screen.click("resume");
    screen.until("unread-save");
    screen.draw("first-offer-unread");
    // What the game saves from here on cannot leave.
    let busy = || Some(Answer::detail(503, "Busy"));
    server.instead(move |_| busy());
    screen.click("play-from-it");
    screen.until("top-screen");
    screen.rest(2000);
    screen.leave();
    screen.rest(500);
    screen.draw("home-unread");
    screen.click("resume");
    screen.until("top-screen");

    // Another device plays meanwhile, and says it later than anything here.
    another_device_plays(&server, 4, &[2; 8192]);
    server.instead(move |request| (request.method == "POST").then(busy).flatten());
    screen.back_to_the_app();
    screen.until("play-from-it");
    screen.draw("offer");
    screen.click("stay-here");
    screen.rest(1000);
    // Then once more, and leaves its exact moment too.
    another_device_plays(&server, 5, &[3; 8192]);
    let made = server.state().saves.last().unwrap().0["file_name"].clone();
    server.has_state(5, 7, "Mist Lanterns.state", &moment(&[3; 8192]));
    let made = made.as_str().unwrap().split(' ').nth(3).unwrap().to_owned();
    server.state().states.last_mut().unwrap().0["file_name"] =
        format!("Mist Lanterns [cartouche {made} {:032x}].zip", 5).into();
    screen.back_to_the_app();
    screen.until("opens-on-moment");
    screen.draw("offer-moment");
    server.instead(move |_| busy());
    screen.click("stay-here");
    screen.rest(500);

    screen.leave();
    screen.rest(1000);

    // The next day the server does not answer at all, then it does and refuses.
    drop(screen);
    let mut screen = launch();
    screen.until("unshared-saves");
    screen.until("server-action");
    screen.draw("home-offline");
    server.instead(|request| (request.method == "POST").then(|| Answer::detail(403, "No")));
    screen.click("server-action");
    screen.rest(1500);
    screen.draw("home-refused");

    // What plays the game is not there any more.
    drop(screen);
    let core = format!("{DLL_PREFIX}melondsds_libretro{DLL_SUFFIX}");
    std::fs::remove_file(device.path().join(core)).unwrap();
    server.instead(|_| None);
    let mut screen = launch();
    screen.until("resume");
    screen.rest(1500);
    screen.click("resume");
    screen.until("failed");
    screen.draw("failed");
}
