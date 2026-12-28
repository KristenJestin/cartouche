//! Draws the screens that add games into pictures, without a window, with the made-up server of the
//! tests and invented games:
//!
//! `cargo run --example adding -- <folder> [360x800@3]`

#[path = "../../cartouche-romm/tests/fake/mod.rs"]
mod fake;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cartouche_app::{Games, Source, State, app, invented};
use cartouche_library::{Files, Key, Library, Vault};
use fake::{Answer, FakeRomm, Memory, Player, Request};
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{FileHandle, Key as Pressed, KeyEvent};

struct Screen {
    stepper: HeadlessStepper<State>,
    folder: PathBuf,
}

impl Screen {
    fn open(games: Games, folder: &Path, (width, height, scale): (f32, f32, f32)) -> Self {
        let config = HeadlessStepperConfig::default()
            .size(width, height)
            .scale(scale);
        let stepper = app(Source::Games(games)).headless_stepper(config).unwrap();
        Screen {
            stepper,
            folder: folder.to_owned(),
        }
    }

    fn step(&mut self) {
        self.stepper.step_frame().unwrap();
    }

    fn until(&mut self, key: &str) {
        let start = Instant::now();
        while self.stepper.runtime().find(key).is_none() {
            assert!(start.elapsed() < Duration::from_secs(30), "no {key}");
            self.step();
        }
        self.wait(0.4);
    }

    fn wait(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            self.step();
        }
    }

    /// For the threads: covers, downloads.
    fn rest(&mut self) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1500) {
            self.step();
        }
    }

    fn click(&mut self, key: &str) {
        self.until(key);
        self.stepper.runtime_mut().click(key);
        self.wait(0.4);
    }

    fn types(&mut self, words: &str) {
        for letter in words.chars() {
            let key = KeyEvent::from(Pressed::Text(letter.to_string()));
            self.stepper.runtime_mut().key(key);
        }
        self.wait(0.2);
    }

    fn draw(&mut self, name: &str) {
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let file = self.folder.join(format!("{name}.png"));
        write_png(&file, frame.width, frame.height, &frame.bytes).unwrap();
    }
}

fn bytes(seed: u32, words: u32) -> Vec<u8> {
    let mixed = seed.wrapping_mul(0x9E37_79B9);
    (0..words).flat_map(|i| (i ^ mixed).to_le_bytes()).collect()
}

fn key_of(bytes: &[u8]) -> Key {
    Key::of_content(&fake::sha1_of(bytes).parse().unwrap())
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("the folder of the pictures"));
    let window = std::env::args().nth(2).unwrap_or("360x800@3".into());
    let (size, scale) = window.split_once('@').unwrap_or((&window, "1"));
    let (width, height) = size.split_once('x').expect("a width and a height");
    let number = |text: &str| text.parse::<f32>().unwrap();
    let window = (number(width), number(height), number(scale));
    fs::create_dir_all(&folder).unwrap();

    let device = tempfile::tempdir().unwrap();
    let games = |name: &str, vault: Arc<dyn Vault>| {
        let cache = device.path().join("cache");
        Games::new(device.path().join(name), cache, vault)
    };
    let nobody = || Arc::new(Memory::default());

    fs::write(device.path().join("no-folder"), b"").unwrap();
    let mut screen = Screen::open(games("no-folder", nobody()), &folder, window);
    screen.until("unreadable");
    screen.draw("folder-unreadable");

    // Signing in.
    let server = FakeRomm::start();
    let mut screen = Screen::open(games("empty", nobody()), &folder, window);
    screen.until("add-first");
    screen.draw("first-launch");
    screen.click("add-first");
    screen.rest();
    screen.draw("choice");
    screen.click("from-server");
    screen.draw("address");
    screen.types("127.0.0.1:1");
    screen.click("find-server");
    screen.until("try-plain");
    screen.draw("address-wrong");
    screen.click("back");
    screen.click("from-server");
    screen.types(&server.address);
    screen.click("find-server");
    screen.until("go-on");
    screen.draw("not-private");
    screen.click("go-on");
    screen.until("user-code");
    screen.draw("code");
    server.state().player = Player::Denies;
    screen.until("new-code");
    screen.draw("code-refused");

    // Files.
    let mut screen = Screen::open(games("files", nobody()), &folder, window);
    screen.click("add-first");
    screen.click("from-device");
    let large = FileHandle::from_bytes("Comet Drift.nds", bytes(99, 40_000_000));
    let files = vec![
        large,
        FileHandle::from_bytes("holidays.mp4", b"a film".to_vec()),
        FileHandle::from_bytes("Old backup.zip", b"not a zip".to_vec()),
    ];
    let picked = screen.stepper.runtime_mut();
    picked.resolve_file_dialog_handles(Some(files)).unwrap();
    screen.until("adding-name");
    screen.wait(0.5);
    screen.draw("adding");
    screen.until("files-done");
    screen.draw("files-refused");

    // The home, with games of both.
    let invented = invented::few(&std::env::temp_dir().join("cartouche-pictures")).unwrap();
    let mut covers = Vec::new();
    let mut here = Vec::new();
    for (i, game) in invented.games().iter().enumerate() {
        let is_ds = game.console == cartouche_app::library::Console::Ds;
        let name = format!("{}.{}", game.title, if is_ds { "nds" } else { "gba" });
        let content = bytes(i as u32, 700_000 + 90_000 * i as u32);
        server.has(i as u64, &name, &content);
        covers.push(fs::read(game.cover.as_ref().unwrap()).unwrap());
        if i % 3 == 0 {
            let file = device.path().join(&name);
            fs::write(&file, &content).unwrap();
            here.push((file, key_of(&content)));
        }
    }
    let library = Library::open(&device.path().join("both")).unwrap();
    let files = Files::new(here.iter().map(|(file, _)| file.clone()));
    library.add(&files).unwrap();
    let now = std::time::SystemTime::now();
    let two_hours_ago = now - Duration::from_secs(2 * 3600);
    library.set_played(&here[0].1, two_hours_ago).unwrap();
    library.write().unwrap();
    drop(library);
    let with_covers = move |request: &Request| {
        let (_, path) = request.path.split_once("/resources/roms/")?;
        let id: usize = path.split('/').nth(1)?.parse().ok()?;
        Some(Answer::new(200, covers.get(id)?.clone()))
    };
    server.instead(with_covers.clone());
    let mut screen = Screen::open(games("both", server.signed_in()), &folder, window);
    screen.until("resume");
    screen.rest();
    screen.rest();
    // The second and the third are not here: one is cut on its way, the other is under way.
    let cover = |i: u32| {
        let key = key_of(&bytes(i, 700_000 + 90_000 * i));
        format!("home/content/grid/{key}")
    };
    // On a phone on its side they are under the edge of the window.
    let scroll = |screen: &mut Screen, by: f32| {
        if window.1 < 480.0 {
            let at = (window.0 / 2.0, window.1 * 0.9);
            screen.stepper.runtime_mut().wheel(at.0, at.1, by);
            screen.wait(0.6);
        }
    };
    scroll(&mut screen, -260.0);
    for (i, cut) in [(1, 1_300_000), (2, 1_900_000)] {
        server.state().cut_next_file = Some(cut);
        let key = cover(i);
        screen.click(&key);
        screen.rest();
    }
    server.instead(move |request| {
        if request.path.contains("/content/") {
            std::thread::sleep(Duration::from_secs(3));
        }
        with_covers(request)
    });
    let key = cover(2);
    screen.click(&key);
    scroll(&mut screen, 1000.0);
    // Until the notice of the connection leaves.
    screen.wait(4.0);
    screen.draw("home-both");
    screen.click("search");
    screen.rest();
    screen.draw("all-games");
    screen.types("zz");
    screen.draw("no-match");
    drop(screen);

    server.instead(|_| Some(Answer::detail(503, "Busy")));
    let mut screen = Screen::open(games("both", server.signed_in()), &folder, window);
    screen.until("server-line");
    screen.rest();
    screen.draw("home-offline");
    server.state().instead = None;
    server.state().token_is_good = false;
    let mut screen = Screen::open(games("both", server.signed_in()), &folder, window);
    screen.until("server-line");
    screen.rest();
    screen.draw("home-signed-out");
}
