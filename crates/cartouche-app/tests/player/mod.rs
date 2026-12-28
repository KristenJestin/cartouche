//! The app as a player has it, without a window: its library in a temporary folder, and the made-up
//! server of cartouche-romm's own tests.
#![allow(dead_code, reason = "each program of tests uses a part of it")]

#[path = "../../../cartouche-romm/tests/fake/mod.rs"]
pub mod fake;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cartouche_app::{Games, Source, State, app};
use cartouche_library::{Files, Key, Library, Vault};
use rune::{Env, Key as Pressed, KeyEvent, Runtime};
use serde_json::Value;
use tempfile::TempDir;

pub const PORTRAIT: (f32, f32) = (360.0, 800.0);
pub const DESKTOP: (f32, f32) = (1280.0, 800.0);

/// Bytes that no other seed gives.
pub fn game_bytes(seed: u32, words: u32) -> Vec<u8> {
    let mixed = seed.wrapping_mul(0x9E37_79B9);
    (0..words).flat_map(|i| (i ^ mixed).to_le_bytes()).collect()
}

pub fn key_of(bytes: &[u8]) -> Key {
    Key::of_content(&fake::sha1_of(bytes).parse().unwrap())
}

/// A folder that outlives the app, as the device's does.
pub struct Device(pub TempDir);

impl Device {
    pub fn new() -> Self {
        Device(tempfile::tempdir().unwrap())
    }

    pub fn library(&self) -> PathBuf {
        self.0.path().join("library")
    }

    /// A game already there.
    pub fn has(&self, name: &str, bytes: &[u8]) {
        let file = self.file(name, bytes);
        let library = Library::open(&self.library()).unwrap();
        library.add(&Files::new([file])).unwrap();
    }

    /// A file outside of the library.
    pub fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let folder = self.0.path().join("downloads");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(name), bytes).unwrap();
        folder.join(name)
    }

    pub fn games(&self, vault: Arc<dyn Vault>) -> Games {
        Games::new(self.library(), self.0.path().join("cache"), vault)
    }

    pub fn open(&self, vault: Arc<dyn Vault>, window: (f32, f32)) -> Player {
        let app = app(Source::Games(self.games(vault)));
        Player::new(app.headless_runtime(window, Env::default()))
    }

    /// Whether a file of the app holds these bytes.
    pub fn holds(&self, needle: &[u8]) -> bool {
        fn look(folder: &Path, needle: &[u8]) -> bool {
            fs::read_dir(folder).unwrap().flatten().any(|entry| {
                let path = entry.path();
                if path.is_dir() {
                    return look(&path, needle);
                }
                let bytes = fs::read(path).unwrap();
                bytes.windows(needle.len()).any(|part| part == needle)
            })
        }
        look(self.0.path(), needle)
    }
}

pub struct Player(pub Runtime<State>, String);

impl Player {
    pub fn new(runtime: Runtime<State>) -> Self {
        Player(runtime, String::new())
    }

    fn frame(&mut self) {
        self.0.frame(1.0 / 60.0);
        for (words, _) in self.0.take_announcements() {
            self.1 += &format!("{words}\n");
        }
    }

    /// Long enough for every animation to end.
    pub fn wait(&mut self) {
        for _ in 0..60 {
            self.frame();
        }
    }

    /// Plays the app until this is so: other threads work in real time.
    pub fn until(&mut self, what: &str, mut is_so: impl FnMut(&Self) -> bool) {
        let start = Instant::now();
        while !is_so(self) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "never came: {what}\n{}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(4));
            self.frame();
        }
    }

    pub fn until_said(&mut self, words: &str) {
        self.until(words, |player| player.says(words));
        self.wait_a_little();
    }

    /// For a screen to take its place, not for a notice to leave.
    pub fn wait_a_little(&mut self) {
        for _ in 0..30 {
            self.frame();
        }
    }

    /// What a screen reader would say of the screen, and the notices since the launch.
    pub fn says(&self, words: &str) -> bool {
        self.text().contains(words) || self.1.contains(words)
    }

    fn text(&self) -> String {
        // An element has its text whole, or in the lines it was cut in.
        fn read(value: &Value, text: &mut String) {
            match value {
                Value::Array(all) => all.iter().for_each(|one| read(one, text)),
                Value::Object(of) => {
                    let words = ["t", "v"].iter().filter_map(|name| of.get(*name)?.as_str());
                    words.for_each(|words| *text += words);
                    of.get("u").into_iter().for_each(|lines| read(lines, text));
                    if of.contains_key("k") {
                        *text += "\n";
                    }
                }
                _ => {}
            }
        }
        let mut text = String::new();
        read(
            &serde_json::from_str(&self.0.a11y_json()).unwrap(),
            &mut text,
        );
        text
    }

    pub fn shows(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }

    /// Now, and not among what was said since the launch.
    pub fn has(&self, button: &str) -> bool {
        self.0.find_by_role("button", button).is_ok()
    }

    pub fn click(&mut self, key: &str) {
        assert!(self.shows(key), "{key} is not on the screen");
        self.0.click(key);
        self.wait_a_little();
    }

    pub fn press(&mut self, key: Pressed) {
        self.0.key(KeyEvent::from(key));
        self.wait_a_little();
    }

    pub fn types(&mut self, words: &str) {
        for letter in words.chars() {
            self.0
                .key(KeyEvent::from(Pressed::Text(letter.to_string())));
        }
        self.wait_a_little();
    }

    /// From the home to the field of the address.
    pub fn goes_to_the_server(&mut self) {
        self.until("the home", |player| {
            player.shows("add-first") || player.shows("add")
        });
        let add = if self.shows("add-first") {
            "add-first"
        } else {
            "add"
        };
        self.click(add);
        self.click("from-server");
    }

    /// Up to the code, on a server without encryption, as the made-up one is.
    pub fn asks_for_a_code(&mut self, address: &str) {
        self.goes_to_the_server();
        self.types(address);
        self.press(Pressed::Enter);
        self.until_said("This connection is not private");
        self.click("go-on");
        self.until_said("K7QX2MPA");
    }
}
