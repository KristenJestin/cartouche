//! The saves shared with a made-up server, as a player sees it: what is offered and when, what the
//! home says, and that nothing but a save sent ever writes on the server.

#[path = "../../../../cartouche-romm/tests/fake/mod.rs"]
mod fake;

use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use std::time::{SystemTime, UNIX_EPOCH};

use cartouche_core::{Cause, Entry, Kind, Listed};
use cartouche_input::Control;
use cartouche_library::{Secret, Vault};
use fake::{Answer, FakeRomm, Memory, Request, TOKEN};
use rune::{NetworkKind, NetworkStatus};
use serde_json::json;

use super::*;
use crate::play::view::{RESUME, STAY, TAKE, WITHOUT};
use crate::saves::SAVES;

/// It never saves by itself.
const QUIET: (&str, &str) = ("Comet Drift.gba", "save=512");
/// It saves a moment after each start.
const SAVES_SOON: (&str, &str) = ("Comet Drift.gba", "save=512\nwrite=20-28");

/// What `SAVES_SOON` saves, from nothing.
fn saved() -> Vec<u8> {
    let mut save = vec![0xff; 512];
    save[..8].fill(0x5a);
    save
}

fn there(byte: u8) -> Vec<u8> {
    vec![byte; 512]
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    since.as_secs()
}

fn server_with(game: (&str, &str)) -> FakeRomm {
    let server = FakeRomm::start();
    server.has(7, game.0, game.1.as_bytes());
    server
}

/// A save another Cartouche sent, made at this second.
fn has_made_at(server: &FakeRomm, id: u64, seconds: u64, bytes: &[u8]) {
    server.has_save(id, 7, "Comet Drift.sav", bytes);
    let mut state = server.state();
    let save = &mut state.saves.last_mut().unwrap().0;
    let md5 = save["content_hash"].as_str().unwrap().to_owned();
    save["file_name"] = json!(format!(
        "Comet Drift [cartouche {seconds} {md5} {id:032x}].sav"
    ));
}

/// The sign-in of a device the server calls so.
fn signed_in(server: &FakeRomm, device: &str) -> Arc<dyn Vault> {
    let kept = json!({
        "address": server.address, "token": TOKEN, "device": device, "install": device,
    });
    Arc::new(Memory(Mutex::new(Some(Secret::new(kept.to_string())))))
}

struct Device {
    folder: Arc<tempfile::TempDir>,
    vault: Arc<dyn Vault>,
}

impl Device {
    fn of(server: &FakeRomm, name: &str) -> Device {
        Device {
            folder: Arc::new(tempfile::tempdir().unwrap()),
            vault: signed_in(server, name),
        }
    }

    /// Until the home is there, and the server was asked for its games.
    fn opens(&self, game: (&str, &str)) -> Phone {
        let vault = Some(self.vault.clone());
        let mut phone = Phone::launch(self.folder.clone(), game, PORTRAIT, true, vault);
        phone.until("the home", |phone| phone.shows("GBA"));
        phone.until("the server was asked", |phone| {
            phone.server() != crate::games::Server::Silent
        });
        phone.rests();
        phone
    }
}

impl Phone {
    fn games(&self) -> Games {
        self.screen.state.games.clone().unwrap()
    }

    fn server(&self) -> crate::games::Server {
        self.games().look().server
    }

    /// Nothing is on its way any more.
    fn rests(&mut self) {
        self.until("nothing is on its way", |phone| {
            let games = phone.games();
            let state = games.state();
            !state.refreshing && !state.is_sharing && state.shared.values().all(|one| one.rests())
        });
        self.settle();
    }

    /// A tap on the game, whatever it does.
    fn opens_the_game(&mut self) {
        let library = self.screen.state.library.clone().unwrap();
        let key = library.games()[0].key.unwrap();
        self.screen.click(&format!("GBA/line/{key}"));
        self.frame();
    }

    fn is_playing(&self) -> bool {
        self.play()
            .is_some_and(|play| play.has_started() && matches!(play.mode, Mode::Playing))
    }

    fn until_it_plays(&mut self) {
        self.until("the game runs", Phone::is_playing);
        self.play().unwrap().computed.start();
        self.until("it is computed", |phone| phone.frames() > 0);
    }

    fn is_offered(&mut self) {
        self.until("the offer", |phone| phone.shows(TAKE));
        // An answer is not heard at once.
        self.settle();
    }

    fn answers(&mut self, key: &str) {
        self.screen.click(key);
        self.frame();
    }

    fn leaves(&mut self) {
        if !self.shows("sheet") {
            self.back();
        }
        self.screen.click("leave-game");
        self.until("the home", |phone| phone.play().is_none());
        self.rests();
    }

    /// Every entry, the newest first, while the game runs or not.
    fn list(&self) -> Vec<Entry> {
        let timeline = match self.play().and_then(Play::timeline) {
            Some(timeline) => timeline,
            None => {
                let library = self.screen.state.library.clone().unwrap();
                let crate::library::Place::OnDevice(Some(file)) = &library.games()[0].place else {
                    panic!("the game is on the device");
                };
                let machine = self.screen.state.machine.as_ref().unwrap();
                open_saves(file, &machine.folders).unwrap().1
            }
        };
        let list = timeline.list().into_iter();
        list.map(|listed| match listed {
            Listed::Entry(entry) => entry,
            Listed::Unreadable { why, .. } => panic!("{why}"),
        })
        .collect()
    }

    fn causes(&self) -> Vec<Cause> {
        self.list().iter().map(|entry| entry.cause).collect()
    }

    fn line(&self) -> String {
        strings::unshared(&self.games().look().saves)
    }

    fn until_saved_here(&mut self) {
        self.until("the game saved", |phone| {
            let list = phone.list();
            list.iter()
                .any(|e| e.cause == Cause::Saved && e.from.is_none())
        });
    }

    fn has_network(&mut self, has: bool) {
        self.screen.set_network_status(if has {
            NetworkStatus::online_with(NetworkKind::Wifi)
        } else {
            NetworkStatus::OFFLINE
        });
        self.frame();
    }
}

/// Lets no request for the saves be answered for as long as it holds.
struct Gate(Arc<AtomicBool>);

impl Gate {
    fn on(server: &FakeRomm) -> Gate {
        let is_open = Arc::new(AtomicBool::new(false));
        let seen = is_open.clone();
        server.instead(move |request| {
            while request.path.contains("/saves") && !seen.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        });
        Gate(is_open)
    }

    fn opens(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.opens();
    }
}

/// The saves on the server, by their first byte, in the order of arrival.
fn kept(server: &FakeRomm) -> Vec<u8> {
    let state = server.state();
    state.saves.iter().map(|(_, bytes)| bytes[0]).collect()
}

fn is_down(server: &FakeRomm) {
    server.instead(|_| Some(Answer::detail(503, "Busy")));
}

fn is_back(server: &FakeRomm) {
    server.state().instead = None;
}

// The first use.

#[test]
fn a_game_never_opened_here_is_offered_the_save_of_the_server_before_it_starts() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    server.has_save(4, 7, "Comet Drift 2.srm", &there(2));
    has_made_at(&server, 5, now() - 1000, &there(3));
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    assert!(!phone.play().unwrap().has_started(), "it waits");
    assert!(!phone.shows("top-screen"));
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(3)));
    assert!(!phone.shows(TAKE));
    phone.leaves();
    // From there on it is a game like any other.
    phone.opens_the_game();
    phone.until_it_plays();
    phone.settle();
    assert!(!phone.shows(TAKE));
    assert_eq!(kept(&server), [1, 2, 3], "nothing was sent back");
}

#[test]
fn a_game_with_only_snapshots_is_offered_the_save_of_the_server_before_it_resumes() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.back();
    for _ in 0..4 {
        let before = phone.list().len();
        phone.screen.click("snapshot");
        phone.until("it is kept", |phone| phone.list().len() > before);
        phone.settle();
    }
    phone.leaves();
    assert_eq!(phone.list().len(), 5);
    assert!(phone.list().iter().all(|e| e.kind == Kind::Snapshot));
    drop(phone);

    // Made long before those snapshots, by another app.
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let mut phone = device.opens(QUIET);
    let before = phone.log().matches("back to frame").count();
    phone.screen.click("resume");
    phone.is_offered();
    assert!(!phone.play().unwrap().has_started(), "it did not resume");
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(1)));
    let after = phone.log().matches("back to frame").count();
    assert_eq!(after, before, "from the save, not from a snapshot");
    assert_eq!(phone.list().len(), 6, "all five snapshots are still there");
    // What was left before is no longer where the game resumes.
    phone.leaves();
    phone.screen.click("resume");
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(1)));
}

#[test]
fn a_server_that_does_not_answer_can_be_left_at_once_and_its_save_is_offered_when_it_comes() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let mut phone = device.opens(QUIET);
    let gate = Gate::on(&server);
    phone.opens_the_game();
    phone.until("it says that it looks", |phone| phone.shows(WITHOUT));
    assert!(!phone.play().unwrap().has_started());
    let start = Instant::now();
    phone.answers(WITHOUT);
    phone.until_it_plays();
    assert!(start.elapsed() < Duration::from_secs(2));

    gate.opens();
    phone.is_offered();
    assert!(phone.is_still(), "the game waits for the answer");
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(1)));
    assert!(
        phone.causes().contains(&Cause::BeforeGoingBack),
        "where the player was is kept first"
    );
}

#[test]
fn a_server_that_does_not_answer_is_waited_for_a_few_seconds_and_no_more() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    let _gate = Gate::on(&server);
    let start = Instant::now();
    phone.opens_the_game();
    phone.until_it_plays();
    assert!(start.elapsed() < Duration::from_secs(8));
    assert!(start.elapsed() > Duration::from_secs(4));
}

#[test]
fn a_game_already_opened_here_never_waits_for_the_server() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.leaves();
    let _gate = Gate::on(&server);
    let start = Instant::now();
    phone.screen.click("resume");
    phone.until("the game runs", |phone| {
        assert!(!phone.shows(WITHOUT), "nobody waits");
        phone.is_playing()
    });
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn leaving_before_the_game_starts_goes_back_to_the_home_and_answers_nothing() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    phone.back();
    phone.until("the home", |phone| phone.play().is_none());
    assert!(!phone.shows("resume"), "it was not played");
    phone.opens_the_game();
    phone.is_offered();
}

// The answer.

#[test]
fn a_no_is_remembered_and_the_save_can_still_be_found_in_the_list() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    phone.answers(STAY);
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE));
    phone.leaves();
    drop(phone);

    let mut phone = device.opens(QUIET);
    phone.screen.click("resume");
    phone.until_it_plays();
    phone.rests();
    phone.seen(false);
    phone.seen(true);
    phone.rests();
    assert!(phone.is_playing() && !phone.shows(TAKE));
    phone.leaves();

    let list = phone.list();
    let brought = list.iter().find(|entry| entry.from.is_some()).unwrap();
    phone.screen.click(SAVES);
    let go = crate::saves::view::go_key(&brought.id);
    phone.until("the list", |phone| phone.shows(&go));
    phone.settle();
    phone.screen.click(&go);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(1)));

    // Another save is news.
    has_made_at(&server, 9, now() + 100, &there(2));
    phone.seen(false);
    phone.seen(true);
    phone.is_offered();
}

#[test]
fn a_press_meant_for_the_game_is_no_answer_and_a_gamepad_answers() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.plug();
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    phone.seen(false);
    phone.seen(true);
    phone.until("the offer", |phone| phone.shows(TAKE));
    // The player was hammering it.
    phone.hit(Control::East);
    assert!(phone.shows(TAKE) && phone.play().unwrap().asked().is_none());
    assert!(!phone.causes().contains(&Cause::BeforeGoingBack));
    // Back: the menu, and no answer.
    phone.hit(Control::South);
    phone.until("the menu", |phone| phone.shows("sheet"));
    phone.settle();
    phone.screen.click(RESUME);
    phone.is_offered();
    assert_eq!(phone.focus(), TAKE);
    phone.hit(Control::Dpad(cartouche_input::Way::Down));
    phone.hit(Control::East);
    phone.until("it stays", Phone::is_playing);
    phone.rests();
    assert!(!phone.shows(TAKE));
    assert!(!phone.causes().contains(&Cause::BeforeGoingBack));
}

#[test]
fn an_offer_that_cannot_be_played_says_why_and_the_game_is_where_it_was() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.until_it_plays();
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    phone.seen(false);
    phone.seen(true);
    phone.is_offered();
    let list = phone.list();
    let brought = list.iter().find(|entry| entry.from.is_some()).unwrap();
    let games = std::fs::read_dir(phone.folder.path().join("data/saves")).unwrap();
    let entries = games.flatten().next().unwrap().path().join("entries");
    for entry in std::fs::read_dir(entries).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.contains(&brought.id.to_string()) {
            std::fs::write(entry.path(), "damaged").unwrap();
        }
    }
    phone.answers(TAKE);
    phone.until("it is said", |phone| {
        let notice = phone.screen.state.notice.as_deref();
        notice.is_some_and(|notice| notice.starts_with("Nothing changed"))
    });
    phone.answers(STAY);
    phone.until_it_plays();
}

// Two devices, and the network.

#[test]
fn two_devices_one_after_the_other_go_on_from_each_other() {
    let server = server_with(SAVES_SOON);
    let (first, second) = (
        Device::of(&server, "phone"),
        Device::of(&server, "other-device"),
    );
    let mut phone = first.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.until("it is on the server", |_| kept(&server) == [0x5a]);
    phone.leaves();
    drop(phone);

    // The same game, never opened there.
    let mut phone = second.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.is_offered();
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(saved()));
    phone.leaves();
    drop(phone);

    // It went further there.
    has_made_at(&server, 9, now() + 5, &there(9));
    let mut phone = first.opens(SAVES_SOON);
    phone.screen.click("resume");
    phone.is_offered();
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save().map(|save| save[100]), Some(9));
    let mut there: Vec<_> = kept(&server);
    there.truncate(2);
    assert_eq!(there, [0x5a, 9], "both are still there");
}

#[test]
fn two_devices_without_network_keep_both_saves_and_share_them_once_it_is_back() {
    let server = server_with(SAVES_SOON);
    let (first, second) = (
        Device::of(&server, "phone"),
        Device::of(&server, "other-device"),
    );
    // Both know the game before the network goes.
    drop(first.opens(SAVES_SOON));
    drop(second.opens(SAVES_SOON));
    is_down(&server);
    for device in [&first, &second] {
        let mut phone = device.opens(SAVES_SOON);
        phone.opens_the_game();
        phone.until_it_plays();
        phone.until_saved_here();
        phone.leaves();
        assert_eq!(phone.line(), "1 save not sent yet");
        assert!(phone.shows("unshared-saves"));
        // Two saves of the same second would be of the same moment.
        std::thread::sleep(Duration::from_millis(1100));
    }
    // One made something else of it.
    let bytes = there(0x77);
    let folder = second.folder.path().join("data/saves");
    let game = std::fs::read_dir(folder).unwrap().flatten().next().unwrap();
    std::fs::write(game.path().join("game.sav"), &bytes).unwrap();
    is_back(&server);

    let mut phone = first.opens(SAVES_SOON);
    assert_eq!(kept(&server), [0x5a]);
    assert_eq!(phone.line(), "");
    assert!(!phone.shows("server-line"));
    phone.has_network(false);
    drop(phone);
    let phone = second.opens(SAVES_SOON);
    assert!(kept(&server).contains(&0x77), "{:?}", kept(&server));
    assert_eq!(phone.line(), "");
    drop(phone);
    let mut phone = first.opens(SAVES_SOON);
    phone.screen.click("resume");
    phone.is_offered();
    assert!(phone.play().unwrap().timeline().is_none());
}

#[test]
fn what_waits_leaves_as_soon_as_the_network_is_back() {
    let server = server_with(SAVES_SOON);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(SAVES_SOON);
    is_down(&server);
    phone.has_network(false);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    assert!(kept(&server).is_empty());
    assert_eq!(phone.line(), "1 save not sent yet");
    is_back(&server);
    phone.has_network(true);
    phone.until("it left", |_| kept(&server) == [0x5a]);
    phone.rests();
    assert_eq!(phone.line(), "");
}

#[test]
fn a_program_closed_while_a_save_leaves_sends_it_the_next_time() {
    let server = server_with(SAVES_SOON);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(SAVES_SOON);
    server.instead(|request: &Request| {
        (request.method == "POST").then(|| Answer {
            cut_after: Some(0),
            ..Answer::new(200, "cut")
        })
    });
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.app.update(State::quit);
    phone.frame();
    phone.rests();
    drop(phone);
    assert!(kept(&server).is_empty());
    is_back(&server);
    // Without opening the game.
    let phone = device.opens(SAVES_SOON);
    assert_eq!(kept(&server), [0x5a]);
    assert_eq!(phone.line(), "");
}

#[test]
fn a_sign_in_that_ended_keeps_the_saves_waiting_and_says_so() {
    let server = server_with(SAVES_SOON);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(SAVES_SOON);
    server.state().token_is_good = false;
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    assert_eq!(phone.server(), crate::games::Server::SignedOut);
    assert!(phone.shows("server-action"), "to sign in again");
    assert_eq!(phone.line(), "1 save not sent yet");
    let asked = server.state().requests.len();
    phone.opens_the_game();
    phone.until_it_plays();
    phone.leaves();
    assert_eq!(
        server.state().requests.len(),
        asked,
        "it is not asked again"
    );
    drop(phone);
    server.state().token_is_good = true;
    let phone = device.opens(SAVES_SOON);
    assert_eq!(kept(&server), [0x5a]);
    assert_eq!(phone.line(), "");
}

#[test]
fn a_save_the_server_refuses_is_said_with_its_reason() {
    let server = server_with(SAVES_SOON);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(SAVES_SOON);
    server.instead(|request: &Request| {
        (request.method == "POST").then(|| Answer::detail(403, "Forbidden"))
    });
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    let line = phone.line();
    assert!(
        line.starts_with("1 save not taken by your server: "),
        "{line}"
    );
    assert!(phone.shows("unshared-saves"));
}

#[test]
fn a_game_added_from_a_file_stays_on_the_device_without_a_word() {
    let server = FakeRomm::start();
    server.has(7, "Another.gba", b"save=512\n");
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.until("the game runs", |phone| {
        assert!(!phone.shows(WITHOUT));
        phone.is_playing()
    });
    phone.until_saved_here();
    phone.leaves();
    assert!(!phone.shows("server-line"));
    let state = server.state();
    let asked = state.requests.iter().any(|r| r.path.contains("/saves"));
    assert!(!asked);
}

// What the server hears.

/// Without what names a game, a save or a cover.
fn kind_of(request: &Request) -> String {
    let path = request.path.split('?').next().unwrap();
    let is_number = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    let parts = path
        .split('/')
        .map(|part| if is_number(part) { "N" } else { part });
    format!("{} {}", request.method, parts.collect::<Vec<_>>().join("/"))
}

/// The only thing that changes anything there is a save that is added.
#[test]
fn a_whole_evening_of_play_only_adds_saves_to_the_server() {
    let server = server_with(SAVES_SOON);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    server.has_save(4, 7, "Comet Drift.state", b"not a save");
    let before = server.state().saves.clone();
    let device = Device::of(&server, "phone");

    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.is_offered();
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.until_saved_here();
    phone.back();
    phone.screen.click("snapshot");
    phone.settle();
    phone.screen.click(RESUME);
    phone.until("it goes on", Phone::is_playing);
    phone.seen(false);
    phone.seen(true);
    // Another device plays meanwhile.
    has_made_at(&server, 9, now() + 100, &there(2));
    phone.seen(false);
    phone.seen(true);
    phone.is_offered();
    phone.answers(STAY);
    phone.until("it stays", Phone::is_playing);
    phone.back();
    phone.screen.click("reset-game");
    phone.settle();
    phone.screen.click("do-reset");
    phone.until("it starts again", Phone::is_playing);
    phone.leaves();
    // An old save, from the list; then the network goes and comes back.
    let list = phone.list();
    phone.screen.click(SAVES);
    let old = list.iter().rfind(|entry| entry.from.is_some()).unwrap();
    let old = old.id.clone();
    phone.until("the list", |phone| phone.shows("saves-list"));
    // It may be far down the list.
    phone.app.update(|state, tx| state.go_back(Some(old), tx));
    phone.until("the game runs", |phone| {
        phone.play().is_some_and(Play::has_started)
    });
    phone.leaves();
    phone.has_network(false);
    phone.has_network(true);
    phone.rests();
    drop(phone);
    drop(device.opens(SAVES_SOON));

    let state = server.state();
    let kinds: BTreeSet<String> = state.requests.iter().map(kind_of).collect();
    let expected = [
        "GET /api/platforms",
        "GET /api/roms",
        "GET /api/saves",
        "GET /api/saves/N/content",
        "GET /assets/romm/resources/roms/N/N/cover/big.png",
        "POST /api/saves",
    ];
    assert_eq!(kinds, expected.map(str::to_owned).into());
    let sent = state.requests.iter().filter(|r| r.method == "POST");
    for request in sent {
        assert_eq!(request.query("rom_id"), Some("7"));
        assert_eq!(
            (request.query("overwrite"), request.query("slot")),
            (None, None)
        );
    }
    // Reading never names this device in a way that would move it there.
    for save in &before {
        assert!(state.saves.contains(save), "what was there did not change");
    }
    assert!(state.uploads > 0);
    let there = state.saves.len() as u64;
    assert_eq!(
        there,
        before.len() as u64 + 1 + state.uploads,
        "each is one more"
    );
}
