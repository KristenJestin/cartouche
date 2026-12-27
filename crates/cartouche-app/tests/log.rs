//! Alone in its program: a logger is for the whole of it.

mod player;

use std::sync::{Arc, Mutex};

use player::fake::{FakeRomm, Memory, Player as Who, TOKEN};
use player::{Device, PORTRAIT, game_bytes, key_of};
use rune::Key;

static LOGGED: Mutex<String> = Mutex::new(String::new());

struct Everything;

impl log::Log for Everything {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        *LOGGED.lock().unwrap() += &format!("{}\n", record.args());
    }

    fn flush(&self) {}
}

/// ureq writes the address of the server at the level "debug". A log is only written by an app that
/// asks for one, and this one does not: whatever listens hears nothing of the server.
#[test]
fn neither_the_token_nor_the_address_of_the_server_is_in_a_file_or_a_log() {
    log::set_logger(&Everything).unwrap();
    let server = FakeRomm::start();
    let bytes = game_bytes(1, 5000);
    server.has(7, "Comet Drift.gba", &bytes);
    server.state().player = Who::Accepts;
    let device = Device::new();
    let mut player = device.open(Arc::new(Memory::default()), PORTRAIT);
    player.goes_to_the_server();
    player.types(&server.address);
    player.press(Key::Enter);
    player.until_said("This connection is not private");
    player.click("go-on");
    player.until_said("Comet Drift, not on this device");
    player.click(&format!("GBA/line/{}", key_of(&bytes)));
    player.until("the game", |player| {
        !player.says("not on this device") && !player.says("downloading")
    });

    assert_eq!(log::max_level(), log::LevelFilter::Off);
    let host = server.address.strip_prefix("http://").unwrap();
    let logged = LOGGED.lock().unwrap();
    assert!(
        !logged.contains(TOKEN) && !logged.contains(host),
        "{logged}"
    );
    assert!(!device.holds(TOKEN.as_bytes()) && !device.holds(host.as_bytes()));
}
