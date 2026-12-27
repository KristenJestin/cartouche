//! Alone in its program: a logger is for the whole of it.

mod fake;

use std::sync::{Arc, Mutex};

use cartouche_library::Source;
use cartouche_romm::{Answer, Device, Server};
use fake::{FakeRomm, Memory, Player, TOKEN};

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

#[test]
fn the_token_is_in_no_log_whatever_the_level() {
    log::set_logger(&Everything).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let server = FakeRomm::start();
    server.state().player = Player::Accepts;
    server.has(7, "Comet Drift.gba", b"made up");
    let device = Device {
        name: "Cartouche",
        platform: "Linux",
        version: "0.1.0",
    };
    let found = Server::find(&server.address).unwrap();
    let mut sign_in = found.sign_in(&device, Arc::new(Memory::default())).unwrap();
    let Answer::SignedIn(romm) = sign_in.check().unwrap() else {
        panic!("the player accepted");
    };
    romm.list().unwrap();

    let logged = LOGGED.lock().unwrap().to_lowercase();
    assert!(logged.contains("get http://"), "the requests are logged");
    // ureq writes bytes in rows of 16: 40 characters of hexadecimal by twos, then the text.
    let rows = logged.lines().filter_map(|line| line.get(..40));
    let rows: String = rows.flat_map(str::split_whitespace).collect();
    let hexadecimal: String = TOKEN.bytes().map(|byte| format!("{byte:02x}")).collect();
    assert!(!logged.contains(TOKEN) && !rows.contains(&hexadecimal));
}
