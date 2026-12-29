//! The player's server: signing in, its games on the home, and what happens when it is not there.

mod player;

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cartouche_app::{Source, app};
use cartouche_library::{Error, Secret, Vault};
use player::fake::{Answer, FakeRomm, Memory, Player as Who, TOKEN};
use player::{DESKTOP, Device, PORTRAIT, Player, game_bytes, key_of};
use rune::{Env, Key, NetworkKind, NetworkStatus};
use serde_json::json;

/// The made-up server asks to wait five seconds between two questions: here, one.
fn is_quick(server: &FakeRomm) {
    server.instead(|request| {
        (request.path == "/api/auth/device/init").then(|| {
            let started = json!({
                "device_code": "made-up-device-code", "user_code": "K7QX2MPA",
                "verification_path": "/pair/device",
                "verification_path_complete": "/pair/device?user_code=K7QX2MPA",
                "expires_in": 600, "interval": 1,
            });
            Answer::json(201, &started)
        })
    });
}

fn asked(server: &FakeRomm, part: &str) -> usize {
    let state = server.state();
    let requests = state.requests.iter();
    requests
        .filter(|request| request.path.contains(part))
        .count()
}

/// Lets no such request be answered for as long as it holds.
#[derive(Clone, Default)]
struct Gate {
    is_open: Arc<AtomicBool>,
    is_reached: Arc<AtomicBool>,
}

impl Gate {
    fn on(server: &FakeRomm, part: &'static str) -> Self {
        let gate = Gate::default();
        let seen = gate.clone();
        server.instead(move |request| {
            while request.path.contains(part) && !seen.is_open.load(Ordering::SeqCst) {
                seen.is_reached.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        });
        gate
    }

    fn opens(&self) {
        self.is_open.store(true, Ordering::SeqCst);
    }
}

#[test]
fn signing_in_shows_the_code_opens_its_page_and_brings_the_games() {
    let server = FakeRomm::start();
    is_quick(&server);
    server.has(7, "Comet Drift.gba", &game_bytes(1, 500));
    let device = Device::new();
    let vault = Arc::new(Memory::default());
    let mut player = device.open(vault.clone(), PORTRAIT);
    player.asks_for_a_code(&server.address);

    player.click("open-page");
    let opened = player.0.take_url_requests();
    assert_eq!(
        opened,
        [format!("{}/pair/device?user_code=K7QX2MPA", server.address)]
    );
    assert!(vault.0.lock().unwrap().is_none());

    server.state().player = Who::Accepts;
    player.until_said("You are signed in.");
    player.until_said("Get this game, Comet Drift");
    assert!(vault.0.lock().unwrap().is_some());
    assert!(!device.holds(TOKEN.as_bytes()));
}

#[test]
fn the_server_is_not_asked_faster_than_it_says() {
    let server = FakeRomm::start();
    is_quick(&server);
    let device = Device::new();
    let mut player = device.open(Arc::new(Memory::default()), PORTRAIT);
    player.asks_for_a_code(&server.address);
    let before = asked(&server, "/device/token");
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2500) {
        player.wait_a_little();
    }
    let since = asked(&server, "/device/token") - before;
    assert!((1..=3).contains(&since), "{since} times in 2.5 seconds");
}

#[test]
fn a_connection_without_encryption_is_said_before_anything_is_sent() {
    let server = FakeRomm::start();
    let device = Device::new();
    let mut player = device.open(Arc::new(Memory::default()), PORTRAIT);
    player.goes_to_the_server();
    player.types(&server.address);
    player.click("find-server");
    player.until_said("Others on the network could read");
    assert_eq!(asked(&server, "/auth/"), 0);
    player.click("change-address");
    assert!(player.shows("address-field"));
    // What was typed is still there.
    player.click("find-server");
    player.until_said("This connection is not private");
}

#[test]
fn an_address_typed_without_its_scheme_can_be_tried_without_encryption() {
    let server = FakeRomm::start();
    let device = Device::new();
    let mut player = device.open(Arc::new(Memory::default()), PORTRAIT);
    player.goes_to_the_server();
    player.types(server.address.strip_prefix("http://").unwrap());
    player.press(Key::Enter);
    player.until("the other way", |player| player.shows("try-plain"));
    assert!(player.shows("wrong"));
    player.wait_a_little();
    player.click("try-plain");
    player.until_said("This connection is not private");
}

#[test]
fn an_address_where_there_is_no_server_is_said_and_can_be_corrected() {
    let device = Device::new();
    let mut player = device.open(Arc::new(Memory::default()), PORTRAIT);
    player.goes_to_the_server();
    player.press(Key::Enter);
    assert!(player.says("Type the address of your server."));
    // Port 1 of this machine: nobody listens there.
    player.types("http://127.0.0.1:1");
    player.press(Key::Enter);
    player.until_said("Nothing answers at this address.");
    assert!(player.shows("address-field") && player.shows("find-server"));
    assert!(!player.shows("try-plain"));
}

#[test]
fn a_code_refused_or_too_old_can_be_asked_again() {
    let server = FakeRomm::start();
    is_quick(&server);
    let device = Device::new();
    let vault = Arc::new(Memory::default());
    let mut player = device.open(vault.clone(), PORTRAIT);
    player.asks_for_a_code(&server.address);
    server.state().player = Who::Denies;
    player.until_said("The code was refused on your server.");
    server.state().player = Who::Forgets;
    player.click("new-code");
    player.until_said("This connection is not private");
    player.click("go-on");
    player.until_said("This code is too old.");
    assert!(vault.0.lock().unwrap().is_none());
}

#[test]
fn a_sign_in_left_before_its_end_is_forgotten() {
    let server = FakeRomm::start();
    is_quick(&server);
    let device = Device::new();
    let vault = Arc::new(Memory::default());
    let mut player = device.open(vault.clone(), PORTRAIT);
    player.asks_for_a_code(&server.address);
    for _ in 0..3 {
        player.press(Key::Escape);
    }
    assert!(player.shows("add-first") && !player.shows("add-screen"));
    let before = asked(&server, "/device/token");
    server.state().player = Who::Accepts;
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        player.wait_a_little();
    }
    assert!(!player.says("You are signed in."));
    assert!(vault.0.lock().unwrap().is_none());
    assert_eq!(
        asked(&server, "/device/token"),
        before,
        "nobody asks any more"
    );
}

#[test]
fn a_server_that_goes_silent_during_the_sign_in_is_asked_again() {
    let server = FakeRomm::start();
    is_quick(&server);
    let device = Device::new();
    let mut player = device.open(Arc::new(Memory::default()), PORTRAIT);
    player.asks_for_a_code(&server.address);
    let silent = |request: &player::fake::Request| {
        let is_it = request.path.contains("/device/token");
        is_it.then(|| Answer::detail(503, "Busy"))
    };
    server.instead(silent);
    player.until_said("Still trying");
    assert!(player.says("K7QX2MPA"), "the code is still good");
    server.state().instead = None;
    server.state().player = Who::Accepts;
    player.until_said("You are signed in.");
}

/// A phone may kill the app while its player is in the browser.
#[test]
fn an_app_killed_during_the_sign_in_comes_back_with_the_address() {
    let device = Device::new();
    let new = || {
        let games = device.games(Arc::new(Memory::default()));
        app(Source::Games(games)).into_saved_state_runtime(PORTRAIT, Env::default())
    };
    let mut killed = new();
    assert_eq!(
        killed.save_state(),
        None,
        "nothing to find again on the home"
    );
    let mut player = Player::new(*killed.runtime);
    player.goes_to_the_server();
    player.types("games.example.com");
    killed.runtime = Box::new(player.0);
    let saved = killed.save_state().expect("the address");
    assert_eq!(saved, b"games.example.com");
    drop(killed);

    let mut opened = new();
    assert!(opened.restore_saved_state(&saved));
    assert_eq!(opened.save_state().as_ref(), Some(&saved));
    let mut player = Player::new(*opened.runtime);
    player.wait_a_little();
    assert!(player.shows("address-field") && player.shows("find-server"));
    assert!(player.says("The app was closed meanwhile."));
}

struct Nothing;

impl Vault for Nothing {
    fn read(&self) -> Result<Option<Secret>, Error> {
        Err(Error::Vault)
    }

    fn write(&self, _: &Secret) -> Result<(), Error> {
        Err(Error::Vault)
    }

    fn forget(&self) -> Result<(), Error> {
        Err(Error::Vault)
    }
}

#[test]
fn without_a_secure_storage_the_sign_in_ends_with_the_app_and_is_written_nowhere() {
    let server = FakeRomm::start();
    is_quick(&server);
    server.has(7, "Comet Drift.gba", &game_bytes(1, 500));
    server.state().player = Who::Accepts;
    let device = Device::new();
    let mut player = device.open(Arc::new(Nothing), PORTRAIT);
    player.goes_to_the_server();
    player.types(&server.address);
    player.press(Key::Enter);
    player.until_said("This connection is not private");
    player.click("go-on");
    player.until_said("Signed in until you close Cartouche");
    player.until_said("Comet Drift");
    player.click("server-action");
    assert!(!player.says("Signed in until you close Cartouche"));
    assert!(!device.holds(TOKEN.as_bytes()));
    drop(player);

    let mut player = device.open(Arc::new(Nothing), PORTRAIT);
    player.until_said("Your server asks you to sign in again.");
    assert!(player.says("Comet Drift"), "its games are still listed");
}

#[test]
fn a_server_that_ended_the_sign_in_erases_nothing_and_offers_to_sign_in_again() {
    let server = FakeRomm::start();
    let device = Device::new();
    device.has("Tide Runner.nds", &game_bytes(2, 500));
    server.has(7, "Comet Drift.gba", &game_bytes(1, 500));
    let vault = server.signed_in();
    let mut player = device.open(vault.clone(), PORTRAIT);
    player.until_said("Comet Drift");
    drop(player);

    is_quick(&server);
    server.state().token_is_good = false;
    let mut player = device.open(vault, PORTRAIT);
    player.until_said("Your server asks you to sign in again.");
    assert!(player.says("Comet Drift") && player.says("Tide Runner"));

    // Its address is known: the button goes straight to the code.
    player.click("server-action");
    player.until_said("This connection is not private");
    player.click("go-on");
    player.until_said("K7QX2MPA");
    server.state().token_is_good = true;
    server.state().player = Who::Accepts;
    player.until_said("You are signed in.");
    player.wait();
    assert!(!player.shows("server-line"));
}

#[test]
fn without_network_the_games_are_there_with_one_line_until_it_is_back() {
    let server = FakeRomm::start();
    let device = Device::new();
    device.has("Tide Runner.nds", &game_bytes(2, 500));
    let vault = server.signed_in();
    server.instead(|_| Some(Answer::detail(503, "Busy")));
    let mut player = device.open(vault, PORTRAIT);
    player.until_said("Server away");
    assert!(player.says("Tide Runner"));
    player.0.set_network_status(NetworkStatus::OFFLINE);
    player.wait_a_little();

    server.state().instead = None;
    server.has(7, "Comet Drift.gba", &game_bytes(1, 500));
    player
        .0
        .set_network_status(NetworkStatus::online_with(NetworkKind::Wifi));
    player.until_said("Comet Drift");
    player.wait();
    assert!(!player.shows("server-line"));
}

#[test]
fn the_games_of_the_device_are_shown_before_the_server_answers() {
    let server = FakeRomm::start();
    let device = Device::new();
    device.has("Tide Runner.nds", &game_bytes(2, 500));
    server.has(7, "Comet Drift.gba", &game_bytes(1, 500));
    let gate = Gate::on(&server, "/api/");
    let mut player = device.open(server.signed_in(), PORTRAIT);
    player.until_said("Tide Runner");
    assert!(!player.says("Comet Drift"));
    gate.opens();
    player.until_said("Comet Drift");
}

#[test]
fn a_download_is_shown_stopped_and_goes_on_from_where_it_was() {
    let server = FakeRomm::start();
    // Over a megabyte, so that a part of it has reached the disk.
    let bytes = game_bytes(1, 500_000);
    server.has(7, "Comet Drift.gba", &bytes);
    let device = Device::new();
    let mut player = device.open(server.signed_in(), PORTRAIT);
    player.until_said("Get this game, Comet Drift");
    player.until_said("2 MB");

    server.state().cut_next_file = Some(1_200_000);
    player.click("resume");
    player.until_said("The connection was cut. Tap the game to go on.");
    player.until_said("Get the rest, Comet Drift");
    assert!(player.says("60%"));

    let gate = Gate::on(&server, "/content/");
    player.click("resume");
    player.until("the request", |_| gate.is_reached.load(Ordering::SeqCst));
    player.until("the way", |player| player.has("Stop, Comet Drift"));
    assert!(player.says("60%"));
    // The network says nothing yet: it is shown as stopped all the same.
    player.click("resume");
    player.until("the stop", |player| player.has("Get the rest, Comet Drift"));
    gate.opens();

    player.click("resume");
    player.until("the game", |player| player.has("Play, Comet Drift"));
    let state = server.state();
    let of_file = state.requests.iter().rev();
    let last = of_file
        .clone()
        .find(|request| request.path.contains("/content/"));
    let from = &last.unwrap().headers["range"];
    assert_eq!(from, "bytes=1200000-");
}

#[test]
fn a_game_tapped_while_signed_out_says_to_sign_in_first() {
    let server = FakeRomm::start();
    let bytes = game_bytes(1, 500);
    server.has(7, "Comet Drift.gba", &bytes);
    let device = Device::new();
    let vault = server.signed_in();
    let mut player = device.open(vault.clone(), PORTRAIT);
    player.until_said("Comet Drift");
    drop(player);
    vault.forget().unwrap();
    let mut player = device.open(vault, PORTRAIT);
    player.until_said("Your server asks you to sign in again.");
    player.click("resume");
    assert!(player.says("Sign in to your server to get this game."));
}

#[test]
fn the_server_is_no_longer_away_once_it_gave_its_games_however_long_the_covers_take() {
    let server = FakeRomm::start();
    let device = Device::new();
    device.has("Tide Runner.nds", &game_bytes(2, 500));
    let vault = server.signed_in();
    server.has(7, "Comet Drift.gba", &game_bytes(1, 500));
    server.instead(|_| Some(Answer::detail(503, "Busy")));
    let mut player = device.open(vault, PORTRAIT);
    player.until_said("Server away");

    let (gives_covers, waits) = std::sync::mpsc::channel::<()>();
    server.instead(move |request| {
        if request.path.starts_with("/assets") {
            // Until the test is over.
            let _ = waits.recv();
        }
        None
    });
    player.0.set_live_visible(false);
    player.wait_a_little();
    player.0.set_live_visible(true);
    player.until_said("Comet Drift");
    player.until("the server", |player| !player.shows("server-line"));
    drop(gives_covers);
}

#[test]
fn a_refresh_of_a_large_library_keeps_the_place_in_the_grid() {
    let server = FakeRomm::start();
    for i in 0..300_u32 {
        let name = format!("M {i:03}.gba");
        server.has(u64::from(i), &name, &game_bytes(i, 20));
    }
    let device = Device::new();
    let vault = server.signed_in();
    let mut player = device.open(vault.clone(), DESKTOP);
    player.until("the games", |player| player.says("M 010"));
    drop(player);

    server.instead(|_| Some(Answer::detail(503, "Busy")));
    let mut player = device.open(vault, DESKTOP);
    player.until_said("Server away");
    player.click("all-games");
    player.0.wheel(1000.0, 600.0, -3000.0);
    player.wait();
    let place = |player: &Player, i: u32| {
        let key = format!("results/grid/{}", key_of(&game_bytes(i, 20)));
        player.0.presented(&key).map(|place| place.0)
    };
    let seen = (0..300).find(|i| place(&player, *i).is_some_and(|[_, y, ..]| y > 300.0));
    let seen = seen.expect("a cover in the middle");
    let before = place(&player, seen).unwrap();

    // Above those on the screen.
    for i in 0..40_u32 {
        let name = format!("A {i:03}.gba");
        server.has(u64::from(1000 + i), &name, &game_bytes(1000 + i, 20));
    }
    server.state().instead = None;
    // Back to the app.
    player.0.set_live_visible(false);
    player.wait_a_little();
    player.0.set_live_visible(true);
    player.until("the server", |player| !player.shows("server-line"));
    player.wait();
    let after = place(&player, seen).expect("the same game is still on the screen");
    // The line about the server left above the grid.
    assert!((after[1] - before[1]).abs() < 60.0, "{before:?} {after:?}");
    player.0.wheel(1000.0, 600.0, 100_000.0);
    player.wait();
    assert!(player.says("A 000"));
}

/// Every button of the page is large enough for a finger, inside the window, and reached by the
/// arrows, which are what a gamepad gives.
fn all_is_reached(player: &mut Player, page: &str, window: (f32, f32)) {
    player.wait();
    let elements = player.0.elements().into_iter();
    let buttons = elements
        .filter(|each| each.focusable && !each.inert && !each.exiting && each.role == "button");
    let buttons: Vec<_> = buttons
        .filter_map(|each| Some((each.key?, each.rect)))
        .collect();
    assert!(buttons.len() > 1, "{page}");
    for (key, [x, _, width, height]) in &buttons {
        let place = format!("{key} of {page} in {window:?}: {x}, {width}x{height}");
        assert!(*width >= 48.0 && *height >= 48.0, "{place}");
        assert!(*x >= 0.0 && x + width <= window.0, "{place}");
    }
    let mut seen = HashSet::new();
    for way in [
        Key::Down,
        Key::Up,
        Key::Left,
        Key::Up,
        Key::Down,
        Key::Right,
    ] {
        for _ in 0..buttons.len() {
            player.press(way.clone());
            let mut all = player.0.elements().into_iter();
            seen.extend(all.find(|each| each.focused).and_then(|each| each.key));
        }
    }
    for (key, _) in buttons {
        assert!(
            seen.contains(&key),
            "{key} of {page} in {window:?}: {seen:?}"
        );
    }
}

#[test]
fn everything_of_adding_a_game_is_reached_whatever_the_window() {
    for window in [
        PORTRAIT,
        (800.0, 360.0),
        DESKTOP,
        (320.0, 568.0),
        (568.0, 320.0),
    ] {
        let server = FakeRomm::start();
        is_quick(&server);
        let device = Device::new();
        let mut player = device.open(Arc::new(Memory::default()), window);
        player.until("the home", |player| player.shows("add-first"));
        player.click("add-first");
        all_is_reached(&mut player, "the choice", window);
        player.click("from-server");
        player.types(server.address.strip_prefix("http://").unwrap());
        player.press(Key::Enter);
        player.until("the other way", |player| player.shows("try-plain"));
        all_is_reached(&mut player, "the address", window);
        player.click("try-plain");
        player.until_said("This connection is not private");
        all_is_reached(&mut player, "a connection that is not private", window);
        player.click("go-on");
        player.until_said("K7QX2MPA");
        all_is_reached(&mut player, "the code", window);
        server.state().player = Who::Denies;
        player.until_said("The code was refused on your server.");
        all_is_reached(&mut player, "a refused code", window);
    }
}
