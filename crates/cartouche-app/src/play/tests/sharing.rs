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
use crate::home::Screen;
use crate::library::{Game, Place};
use crate::logo::Ink;
use crate::play::menu::RESUME;
use crate::play::view::{STAY, TAKE, WITHOUT};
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
    signed_in_at(&server.address, device)
}

fn signed_in_at(address: &str, device: &str) -> Arc<dyn Vault> {
    let kept = json!({
        "address": address, "token": TOKEN, "device": device, "install": device, "who": "ToAsk",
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
        phone.until("the home", |phone| phone.shows("resume"));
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
        self.click("resume");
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
        self.click(key);
        self.frame();
    }

    fn leaves(&mut self) {
        if !self.shows("sheet") {
            self.back();
        }
        self.click("leave-game");
        self.until("the home", |phone| {
            phone.play().is_none() && phone.is_home_back() && phone.home_is_up_to_date()
        });
        self.rests();
    }

    /// The home shows what the library knows: its list is made on a thread.
    fn home_is_up_to_date(&self) -> bool {
        let known = self.games().state().library.as_ref().unwrap().games();
        let shown = self.screen.state.library.as_ref().unwrap();
        // The home has them in its own order.
        shown.games().len() == known.len()
            && known.iter().all(|known| {
                let mut shown = shown.games().iter();
                shown.any(|g| (g.key, g.last_played) == (Some(known.key), known.last_played))
            })
    }

    fn timeline_here(&self) -> Timeline {
        match self.play().and_then(Play::timeline) {
            Some(timeline) => timeline,
            None => {
                let library = self.screen.state.library.clone().unwrap();
                let crate::library::Place::OnDevice(Some(file)) = &library.games()[0].place else {
                    panic!("the game is on the device");
                };
                let machine = self.screen.state.machine.as_ref().unwrap();
                open_saves(file, &machine.folders).unwrap().1
            }
        }
    }

    /// Every entry, the newest first, while the game runs or not.
    fn list(&self) -> Vec<Entry> {
        let list = self.timeline_here().list().into_iter();
        list.map(|listed| match listed {
            Listed::Entry(entry) => entry,
            Listed::Unreadable { why, .. } => panic!("{why}"),
        })
        .collect()
    }

    fn causes(&self) -> Vec<Cause> {
        self.list().iter().map(|entry| entry.cause).collect()
    }

    /// As if the game had written it before the program was killed.
    fn leaves_another_save(&self, byte: u8) {
        let games = std::fs::read_dir(self.folder.path().join("data/saves")).unwrap();
        let game = games.flatten().next().unwrap().path();
        std::fs::write(game.join("game.sav"), there(byte)).unwrap();
    }

    fn line(&self) -> String {
        strings::unshared(&self.games().look().saves)
    }

    /// The program dies here: what is on the disk now is all there is.
    fn killed(self, server: &FakeRomm) -> Device {
        let after = Device::of(server, "phone");
        copy_all(self.folder.path(), after.folder.path());
        // This one goes on until it is dropped, and leaves the game: the server hears nothing of it.
        let answers = server.state().instead.take();
        is_down(server);
        let games = self.games();
        drop(self);
        let rests = || games.state().shared.values().all(|one| one.rests());
        while !rests() {
            std::thread::sleep(Duration::from_millis(5));
        }
        server.state().instead = answers;
        after
    }

    /// What the last start of the game went back to, if to any snapshot.
    fn last_start(&self) -> Option<String> {
        let log = self.log();
        let (_, start) = log.rsplit_once("load ").unwrap();
        let back = start.split("back to frame ").nth(1)?;
        back.lines().next().map(str::to_owned)
    }

    /// The first bytes of the saves that came from the server, in the order of the list, the oldest
    /// first.
    fn brought(&self) -> Vec<u8> {
        let list = self.list();
        let brought = list.iter().rev().filter(|entry| entry.from.is_some());
        let of = |entry: &Entry| entry.time.duration_since(UNIX_EPOCH).unwrap().as_secs();
        let times: Vec<u64> = brought.map(of).collect();
        let newest = *times.iter().max().unwrap();
        let days = |time: &u64| ((newest - time) / 86_400) as u8;
        times.iter().map(days).collect()
    }

    fn saved_here(&self) -> usize {
        let list = self.list();
        let is_here = |e: &&Entry| e.cause == Cause::Saved && e.from.is_none();
        list.iter().filter(is_here).count()
    }

    fn until_saved_here(&mut self) {
        self.until("the game saved", |phone| phone.saved_here() > 0);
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

/// Weeks of saves, one a day, the last of them an hour ago.
fn has_weeks(server: &FakeRomm, count: u8) {
    for n in 1..=count {
        let ago = u64::from(count - n) * 86_400 + 3600;
        has_made_at(server, 100 + u64::from(n), now() - ago, &there(n));
    }
}

/// Each save takes this long to come.
fn is_slow(server: &FakeRomm, time: Duration) {
    server.instead(move |request| {
        if request.path.contains("/saves/") && request.path.contains("/content") {
            std::thread::sleep(time);
        }
        None
    });
}

fn copy_all(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for file in std::fs::read_dir(from).unwrap().flatten() {
        let to = to.join(file.file_name());
        if file.path().is_dir() {
            copy_all(&file.path(), &to);
        } else {
            std::fs::copy(file.path(), to).unwrap();
        }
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
        phone.click("snapshot");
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
    phone.click("resume");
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
    phone.click("resume");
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
fn a_game_with_its_own_save_here_never_waits_for_the_server() {
    let server = server_with(SAVES_SOON);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    let _gate = Gate::on(&server);
    let start = Instant::now();
    phone.click("resume");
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
    let library = phone.screen.state.library.clone().unwrap();
    assert_eq!(library.games()[0].last_played, None, "it was not played");
    phone.opens_the_game();
    phone.is_offered();
}

/// Weeks of saves, on a server that takes its time for each.
#[test]
fn the_newest_save_is_fetched_first_and_offered_before_the_others_are_here() {
    for game in [QUIET, SAVES_SOON] {
        let server = server_with(game);
        has_weeks(&server, 40);
        is_slow(&server, Duration::from_millis(200));
        let device = Device::of(&server, "phone");
        let mut phone = device.opens(game);
        let start = Instant::now();
        phone.opens_the_game();
        phone.is_offered();
        assert!(start.elapsed() < Duration::from_secs(4));
        assert!(!phone.play().unwrap().has_started(), "before the game");
        phone.answers(TAKE);
        phone.until_it_plays();
        assert_eq!(phone.save().map(|save| save[100]), Some(40));
        is_back(&server);
        phone.rests();
        let expected: Vec<u8> = (0..40).rev().collect();
        assert_eq!(phone.brought(), expected, "in the order of their time");
        assert!(!phone.shows(TAKE));
    }
}

#[test]
fn a_save_known_to_be_on_its_way_is_waited_for_longer() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    is_slow(&server, Duration::from_secs(7));
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    let start = Instant::now();
    phone.opens_the_game();
    phone.until("it says that it looks", |phone| phone.shows(WITHOUT));
    phone.is_offered();
    assert!(!phone.play().unwrap().has_started());
    assert!(start.elapsed() > Duration::from_secs(6));
}

#[test]
fn a_game_that_saved_by_itself_before_any_answer_hides_and_sends_nothing() {
    let server = server_with(SAVES_SOON);
    let device = Device::of(&server, "phone");
    drop(device.opens(SAVES_SOON));
    is_down(&server);
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    drop(phone);

    // Every one of them is older than what the game wrote here.
    has_weeks(&server, 3);
    is_back(&server);
    let mut phone = device.opens(SAVES_SOON);
    assert_eq!(kept(&server), [1, 2, 3], "a fresh start is not sent");
    assert_eq!(phone.line(), "1 save not sent yet");
    phone.click("resume");
    phone.is_offered();
    // Away and back is no answer.
    phone.back();
    phone.until("the home", |phone| phone.play().is_none());
    phone.rests();
    assert_eq!(kept(&server), [1, 2, 3]);
    phone.click("resume");
    phone.is_offered();
    phone.answers(STAY);
    phone.until("it leaves after the answer", |_| {
        kept(&server) == [1, 2, 3, 0x5a]
    });
    phone.until_it_plays();
    phone.leaves();
    phone.click("resume");
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE), "asked once");
    assert_eq!(phone.line(), "");
}

/// Until the game saves again, what was made before would be the newest for the other devices.
#[test]
fn a_fresh_start_the_player_went_away_from_does_not_pass_for_the_newest() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    drop(device.opens(QUIET));
    is_down(&server);
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.leaves();
    phone.leaves_another_save(0x5a);
    drop(phone);
    has_weeks(&server, 3);
    is_back(&server);
    let mut phone = device.opens(QUIET);
    phone.click("resume");
    phone.is_offered();
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.leaves();
    assert_eq!(phone.save(), Some(there(3)));
    assert_eq!(kept(&server), [1, 2, 3]);
    assert_eq!(phone.line(), "1 save not sent yet");
    phone.leaves_another_save(0x66);
    drop(phone);
    drop(device.opens(QUIET));
    assert_eq!(kept(&server), [1, 2, 3, 0x5a, 0x66], "in order");
}

#[test]
fn a_server_with_no_save_that_can_be_read_keeps_nothing_from_leaving() {
    let server = server_with(SAVES_SOON);
    has_made_at(&server, 6, now() - 1000, BROKEN);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    assert_eq!(kept(&server), [b'P', 0x5a]);
    // What was made here since is newer, and can be read.
    assert_eq!(phone.line(), "");
}

const BROKEN: &[u8] = b"PK\x03\x04 not a zip";

#[test]
fn a_newest_save_that_cannot_be_read_is_said_until_a_newer_one_is() {
    let server = server_with(QUIET);
    has_made_at(&server, 5, now() - 90_000, &there(3));
    has_made_at(&server, 6, now() - 1000, BROKEN);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    assert!(phone.shows("unread-save"), "the offer says it");
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(3)));
    phone.leaves();
    let line = phone.line();
    let said = "1 save of your server cannot be read: ";
    assert!(line.starts_with(said) && line.len() > said.len(), "{line}");
    assert!(phone.shows("unshared-saves"));

    has_made_at(&server, 7, now() - 10, &there(4));
    phone.opens_the_game();
    phone.is_offered();
    assert!(!phone.shows("unread-save"));
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.leaves();
    assert_eq!(phone.line(), "");
}

/// The home was only just there: the saves are still on their way.
#[test]
fn a_game_with_only_snapshots_waits_for_the_save_of_the_server() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.leaves();
    drop(phone);
    has_weeks(&server, 40);
    is_slow(&server, Duration::from_millis(1000));
    let vault = Some(device.vault.clone());
    let mut phone = Phone::launch(device.folder.clone(), QUIET, PORTRAIT, true, vault);
    phone.until("resume", |phone| phone.shows("resume"));
    phone.settle();
    phone.click("resume");
    phone.is_offered();
    assert!(!phone.play().unwrap().has_started(), "it did not resume");
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(40)));
    assert_eq!(phone.last_start(), None, "from the save");
    is_back(&server);
}

// Where the player left.

/// As a computer whose disk is slow, played for the first time.
fn left_on_a_slow_disk(device: &Device) -> Phone {
    let mut phone = device.opens(QUIET);
    phone.games().state().slow_disk = Duration::from_millis(500);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.leaves();
    phone
}

#[test]
fn resume_is_there_after_a_game_was_left_though_the_disk_is_slow() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let phone = left_on_a_slow_disk(&device);
    assert!(phone.shows("resume"));
}

#[test]
fn resume_is_there_when_the_app_opens_again_though_it_was_closed_just_after_the_game() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    drop(left_on_a_slow_disk(&device));
    let phone = device.opens(QUIET);
    assert!(phone.shows("resume"));
}

// A program that dies.

#[test]
fn a_save_that_was_accepted_is_where_the_game_starts_after_a_crash() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.leaves();
    drop(phone);
    // Long before the game was left here.
    has_weeks(&server, 5);
    let mut phone = device.opens(QUIET);
    phone.click("resume");
    phone.is_offered();
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.rests();
    let device = phone.killed(&server);

    let mut phone = device.opens(QUIET);
    phone.click("resume");
    phone.until_it_plays();
    phone.rests();
    assert_eq!(phone.last_start(), None, "not from the old snapshot");
    assert_eq!(phone.save(), Some(there(5)));
    assert!(!phone.shows(TAKE));
    // From there on, where the player leaves it.
    phone.leaves();
    phone.click("resume");
    phone.until_it_plays();
    assert!(phone.last_start().is_some());
}

#[test]
fn a_save_accepted_over_the_game_is_where_it_starts_after_a_crash() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.until_it_plays();
    has_weeks(&server, 2);
    phone.seen(false);
    // An app is killed long after it left the screen, not while it writes that it was played.
    phone.games().played_is_written();
    phone.seen(true);
    phone.is_offered();
    phone.answers(TAKE);
    phone.until("it is there", |phone| phone.save() == Some(there(2)));
    phone.until_it_plays();
    phone.rests();
    let device = phone.killed(&server);
    let mut phone = device.opens(QUIET);
    phone.click("resume");
    phone.until_it_plays();
    assert_eq!(phone.last_start(), None);
    assert_eq!(phone.save(), Some(there(2)));
}

/// As it was found on a real first use: weeks of play in another app, and a DS game opened here from
/// nothing a few times.
#[test]
fn weeks_of_play_elsewhere_are_found_again_from_resume_and_after_a_crash() {
    let game = ("Comet Drift.nds", "save=512\nscreen=ds");
    let server = server_with(game);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(game);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.back();
    for _ in 0..4 {
        let before = phone.list().len();
        phone.click("snapshot");
        phone.until("it is kept", |phone| phone.list().len() > before);
        phone.settle();
    }
    phone.leaves();
    assert_eq!(phone.list().len(), 5);
    drop(phone);

    for n in 1..=30 {
        server.has_save(n, 7, "Comet Drift.sav", &there(n as u8));
        // As another app sends them: the server alone says when.
        let date = format!("2026-01-{n:02}T03:04:05.123456+00:00");
        server.state().saves.last_mut().unwrap().0["updated_at"] = json!(date);
    }
    is_slow(&server, Duration::from_millis(200));
    let vault = Some(device.vault.clone());
    let mut phone = Phone::launch(device.folder.clone(), game, PORTRAIT, true, vault);
    phone.until("resume", |phone| phone.shows("resume"));
    phone.settle();
    phone.click("resume");
    phone.is_offered();
    assert!(!phone.play().unwrap().has_started());
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(30)));
    is_back(&server);
    phone.rests();
    let device = phone.killed(&server);

    let mut phone = device.opens(game);
    phone.click("resume");
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE));
    assert_eq!((phone.save(), phone.last_start()), (Some(there(30)), None));
    let list = phone.list();
    let snapshots = list.iter().filter(|e| e.kind == Kind::Snapshot).count();
    assert_eq!((snapshots, list.len()), (5, 35), "nothing is gone");
}

/// Killed later, after the game saved: that save is where it goes on.
#[test]
fn a_save_made_after_the_accepted_one_is_where_the_game_starts_after_a_crash() {
    let server = server_with(SAVES_SOON);
    let device = Device::of(&server, "phone");
    has_weeks(&server, 2);
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.is_offered();
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.until_saved_here();
    phone.rests();
    let device = phone.killed(&server);
    let mut phone = device.opens(SAVES_SOON);
    // It was never left: the home has nothing to resume.
    phone.opens_the_game();
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE));
    assert_eq!(phone.last_start(), None);
    let save = phone.save().unwrap();
    assert_eq!((save[0], save[100]), (0x5a, 2));
}

// Another account.

#[test]
fn what_was_made_for_an_account_is_not_sent_to_another() {
    let (first, second) = (server_with(SAVES_SOON), server_with(SAVES_SOON));
    let mut device = Device::of(&first, "phone");
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    assert_eq!(kept(&first), [0x5a]);
    drop(phone);

    device.vault = signed_in(&second, "someone-else");
    let phone = device.opens(SAVES_SOON);
    assert!(kept(&second).is_empty());
    assert_eq!(phone.line(), "1 save kept only here");
    assert_eq!(
        phone
            .causes()
            .iter()
            .filter(|c| **c == Cause::Saved)
            .count(),
        1
    );
    // What is made from now on is for this one.
    phone.leaves_another_save(0x66);
    drop(phone);
    let phone = device.opens(SAVES_SOON);
    assert_eq!(kept(&second), [0x66]);
    drop(phone);

    // Back to the first.
    device.vault = signed_in(&first, "phone");
    let phone = device.opens(SAVES_SOON);
    assert_eq!(kept(&first), [0x5a]);
    assert_eq!(phone.line(), "1 save kept only here");
}

/// The same server under the other name of this machine.
fn elsewhere(server: &FakeRomm) -> String {
    server.address.replace("127.0.0.1", "localhost")
}

/// Everything works but saying who the player is.
fn says_not_who(server: &FakeRomm) {
    server.instead(|request| {
        let is_it = request.path == "/api/users/me";
        is_it.then(|| Answer::detail(503, "Busy"))
    });
}

/// Without the server, the game saves once.
fn has_one_waiting(server: &FakeRomm) -> Device {
    let device = Device::of(server, "phone");
    drop(device.opens(SAVES_SOON));
    is_down(server);
    plays_until_saved(&device);
    is_back(server);
    device
}

fn plays_until_saved(device: &Device) {
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
}

#[test]
fn the_same_player_signing_in_again_finds_what_waited_and_what_they_answered() {
    for by_address in [true, false] {
        let server = server_with(SAVES_SOON);
        let again = || match by_address {
            true => signed_in_at(&elsewhere(&server), "phone"),
            false => signed_in(&server, "phone-again"),
        };
        let mut device = has_one_waiting(&server);
        device.vault = again();
        let phone = device.opens(SAVES_SOON);
        assert_eq!(kept(&server), [0x5a], "by address: {by_address}");
        assert_eq!(phone.line(), "");
        drop(phone);

        let server = server_with(QUIET);
        server.has_save(3, 7, "Comet Drift.srm", &there(1));
        let mut device = Device::of(&server, "phone");
        let mut phone = device.opens(QUIET);
        phone.opens_the_game();
        phone.is_offered();
        phone.answers(STAY);
        phone.until_it_plays();
        phone.leaves();
        drop(phone);
        device.vault = match by_address {
            true => signed_in_at(&elsewhere(&server), "phone"),
            false => signed_in(&server, "phone-again"),
        };
        let mut phone = device.opens(QUIET);
        phone.click("resume");
        phone.until_it_plays();
        phone.rests();
        assert!(!phone.shows(TAKE), "by address: {by_address}");
    }
}

#[test]
fn two_players_of_one_server_are_two_accounts() {
    let server = server_with(SAVES_SOON);
    let mut device = has_one_waiting(&server);
    let first = std::mem::replace(&mut server.state().user, fake::user(2, 3000));
    device.vault = signed_in(&server, "phone-of-two");
    let phone = device.opens(SAVES_SOON);
    assert!(kept(&server).is_empty());
    assert_eq!(phone.line(), "1 save kept only here");
    drop(phone);
    server.state().user = first;
    device.vault = signed_in(&server, "phone");
    drop(device.opens(SAVES_SOON));
    assert_eq!(kept(&server), [0x5a]);
}

#[test]
fn nothing_leaves_and_nothing_is_lost_until_the_server_says_who_the_player_is() {
    let server = server_with(SAVES_SOON);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let mut device = Device::of(&server, "phone");
    says_not_who(&server);
    plays_until_saved(&device);
    assert_eq!(kept(&server), [1]);
    // Known during a session: the first question is asked, and then only it all leaves.
    let mut phone = device.opens(SAVES_SOON);
    assert_eq!(phone.server(), crate::games::Server::Reached);
    is_back(&server);
    phone.has_network(false);
    phone.has_network(true);
    phone.rests();
    phone.click("resume");
    phone.is_offered();
    assert_eq!(kept(&server), [1]);
    phone.answers(STAY);
    phone.until_it_plays();
    phone.rests();
    assert_eq!(kept(&server), [1, 0x5a]);
    phone.leaves();
    drop(phone);

    // Another install, whose player is not known at once: they are the same in the end.
    says_not_who(&server);
    device.vault = signed_in(&server, "phone-again");
    let phone = device.opens(SAVES_SOON);
    phone.leaves_another_save(0x66);
    drop(phone);
    drop(device.opens(SAVES_SOON));
    assert_eq!(kept(&server), [1, 0x5a]);
    is_back(&server);
    let phone = device.opens(SAVES_SOON);
    assert_eq!(kept(&server), [1, 0x5a, 0x66]);
    assert_eq!(phone.line(), "");
    drop(phone);

    // Once known, it is known without the server.
    is_down(&server);
    let phone = device.opens(SAVES_SOON);
    assert!(phone.games().state().account.is_some());
}

#[test]
fn what_was_made_before_a_player_is_known_is_theirs_alone() {
    let (first, second) = (server_with(SAVES_SOON), server_with(SAVES_SOON));
    let mut device = has_one_waiting(&first);
    says_not_who(&second);
    device.vault = signed_in(&second, "someone-else");
    let phone = device.opens(SAVES_SOON);
    phone.leaves_another_save(0x66);
    drop(phone);
    drop(device.opens(SAVES_SOON));
    assert!(kept(&second).is_empty());
    is_back(&second);
    drop(device.opens(SAVES_SOON));
    assert_eq!(kept(&second), [0x66]);
    device.vault = signed_in(&first, "phone");
    drop(device.opens(SAVES_SOON));
    assert_eq!(kept(&first), [0x5a]);
}

#[test]
fn a_sign_in_of_a_beta_shares_at_once_and_stays_the_same_player_at_the_next() {
    let server = server_with(SAVES_SOON);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    server.state().may_ask_who = false;
    let mut device = Device::of(&server, "phone");
    // The device is the one the next sign-in finds again.
    device.vault = server.signed_in();
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.is_offered();
    phone.answers(STAY);
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    assert_eq!(kept(&server), [1, 0x5a]);
    is_down(&server);
    phone.leaves_another_save(0x66);
    drop(phone);
    drop(device.opens(SAVES_SOON));
    is_back(&server);

    server.state().may_ask_who = true;
    device.vault = signed_in_at(&elsewhere(&server), fake::DEVICE);
    let mut phone = device.opens(SAVES_SOON);
    assert_eq!(kept(&server), [1, 0x5a, 0x66]);
    assert_eq!(phone.line(), "");
    phone.click("resume");
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE), "answered already");
}

#[test]
fn the_answer_given_with_a_sign_in_of_a_beta_holds_after_the_next() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let mut device = Device::of(&server, "phone");
    device.vault = server.signed_in();
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    phone.answers(STAY);
    phone.until_it_plays();
    phone.leaves();
    drop(phone);
    device.vault = signed_in(&server, fake::DEVICE);
    let mut phone = device.opens(QUIET);
    phone.click("resume");
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE));
}

#[test]
fn a_lost_list_of_accounts_gives_nothing_away() {
    let (first, second) = (server_with(SAVES_SOON), server_with(SAVES_SOON));
    let mut device = Device::of(&first, "phone");
    plays_until_saved(&device);
    assert_eq!(kept(&first), [0x5a]);
    let file = device.folder.path().join("data/shared/accounts.json");
    std::fs::remove_file(file).unwrap();
    device.vault = signed_in(&second, "someone-else");
    let phone = device.opens(SAVES_SOON);
    assert!(kept(&second).is_empty());
    assert_eq!(phone.line(), "1 save kept only here");
}

#[test]
fn a_run_for_the_account_before_says_and_sends_nothing_to_the_next() {
    let (first, second) = (server_with(QUIET), server_with(QUIET));
    has_weeks(&first, 10);
    let device = Device::of(&first, "phone");
    let mut phone = device.opens(QUIET);
    // Its newest save is here long before that run ends.
    let gate = Gate(Arc::new(AtomicBool::new(false)));
    let is_open = gate.0.clone();
    first.instead(move |request| {
        while request.path.contains("/saves") && !is_open.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if request.path.contains("/content") {
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    });
    phone.opens_the_game();
    phone.until("it says that it looks", |phone| phone.shows(WITHOUT));
    phone.answers(WITHOUT);
    phone.until_it_plays();
    let next = crate::server::open(&signed_in(&second, "someone-else"));
    phone.games().has(next.unwrap().unwrap());
    let is_running = |phone: &Phone| {
        let games = phone.games();
        let state = games.state();
        state.shared.values().any(|one| !one.rests())
    };
    assert!(is_running(&phone), "the first run still is the only one");
    gate.opens();
    phone.rests();
    assert!(!phone.shows(TAKE), "the save of the account before");
    let asked = |server: &FakeRomm| {
        let state = server.state();
        state.requests.iter().any(|r| r.path.contains("/saves"))
    };
    assert!(asked(&second), "then one for the next");
}

// Where the game goes on.

#[test]
fn the_same_save_come_again_later_does_not_skip_where_the_player_left() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.leaves();
    drop(phone);
    has_made_at(&server, 9, now() + 60, &there(1));
    let mut phone = device.opens(QUIET);
    phone.click("resume");
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE), "it is the save of the game already");
    assert!(phone.last_start().is_some(), "where they left");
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
    phone.click("resume");
    phone.until_it_plays();
    phone.rests();
    phone.seen(false);
    phone.seen(true);
    phone.rests();
    assert!(phone.is_playing() && !phone.shows(TAKE));
    phone.leaves();

    let list = phone.list();
    let brought = list.iter().find(|entry| entry.from.is_some()).unwrap();
    phone.click(SAVES);
    let row = crate::saves::list::key_of(&brought.id);
    phone.until("the list", |phone| phone.shows(&row));
    phone.settle();
    let go = crate::saves::view::go_key(&brought.id);
    if !phone.shows(&go) {
        phone.click(&row);
        phone.settle();
    }
    phone.click(&go);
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
    phone.click(RESUME);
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

// The exact moment.

const DS: (&str, &str) = ("Comet Drift.nds", "save=512\nscreen=ds");
/// What the offer says of how the game opens.
const ON_ITS_TITLE: &str = "opens-on-title";
const ON_THE_MOMENT: &str = "opens-on-moment";

/// A state of melonDS DS by another app, which holds this save.
fn state_of_another_app(save: &[u8]) -> Vec<u8> {
    let mut state = b"MELN".to_vec();
    state.extend([14, 0, 0, 0]);
    state.extend((save.len() as u32 + 16).to_le_bytes());
    state.extend([0; 4]);
    state.extend(save);
    state
}

#[test]
fn a_save_is_offered_with_how_to_go_on_from_the_title_screen() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let mut phone = Device::of(&server, "phone").opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    assert!(phone.shows(ON_ITS_TITLE) && !phone.shows(ON_THE_MOMENT));
}

#[test]
fn the_exact_moment_goes_from_a_device_to_another_and_back() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let (first, second) = (
        Device::of(&server, "phone"),
        Device::of(&server, "other-device"),
    );
    let mut phone = first.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    phone.answers(TAKE);
    phone.until_it_plays();
    // The app leaves the screen, and never comes back.
    phone.seen(false);
    phone.until("the moment is there", |_| server.state().states.len() == 1);
    phone.rests();
    drop(phone);

    let mut phone = second.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    assert!(phone.shows(ON_THE_MOMENT) && !phone.shows(ON_ITS_TITLE));
    phone.answers(TAKE);
    phone.until_it_plays();
    assert!(phone.last_start().is_some(), "not from the title screen");
    assert_eq!(phone.save(), Some(there(1)));
    // What is offered is dated to the second.
    std::thread::sleep(Duration::from_millis(1100));
    phone.leaves();
    assert_eq!(server.state().states.len(), 2);
    drop(phone);

    let mut phone = first.opens(QUIET);
    phone.click("resume");
    phone.is_offered();
    assert!(phone.shows(ON_THE_MOMENT));
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE), "one offer, not two");
    assert_eq!(phone.save(), Some(there(1)));
    assert_eq!(kept(&server), [1], "no save was sent back");
}

#[test]
fn a_moment_that_does_not_open_gives_way_to_its_save() {
    let server = server_with(DS);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    // It is what it says, and the emulator refuses it all the same.
    server.has_state(4, 7, "Comet Drift.state", &state_of_another_app(&there(1)));
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(DS);
    phone.opens_the_game();
    phone.is_offered();
    assert!(phone.shows(ON_THE_MOMENT));
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(1)));
    assert_eq!(
        phone.screen.state.notice.as_deref(),
        Some(strings::NOT_WHERE_LEFT)
    );
    phone.rests();
    assert!(!phone.shows(TAKE));
}

#[test]
fn a_moment_that_does_not_open_over_the_game_changes_nothing_and_its_save_is_offered() {
    let server = server_with(DS);
    let mut phone = Device::of(&server, "phone").opens(DS);
    phone.opens_the_game();
    phone.until_it_plays();
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    server.has_state(4, 7, "Comet Drift.state", &state_of_another_app(&there(1)));
    phone.seen(false);
    phone.seen(true);
    phone.is_offered();
    assert!(phone.shows(ON_THE_MOMENT));
    phone.answers(TAKE);
    phone.until("the save is offered", |phone| phone.shows(ON_ITS_TITLE));
    phone.settle();
    phone.answers(TAKE);
    phone.until("the save is there", |phone| phone.save() == Some(there(1)));
}

/// The file of a moment of ours, whose state is not one the emulator opens.
fn that_does_not_open(file: &[u8]) -> Vec<u8> {
    use sha2::Digest;
    use std::io::{Cursor, Read, Write};
    let mut from = zip::ZipArchive::new(Cursor::new(file)).unwrap();
    let mut header = String::new();
    let mut entry = from.by_name("entry.txt").unwrap();
    entry.read_to_string(&mut header).unwrap();
    let state = b"not a state";
    let sha256 = sha2::Sha256::digest(state);
    let sha256: String = sha256.iter().map(|byte| format!("{byte:02x}")).collect();
    let lines = header.lines().map(|line| match line.split_once('=') {
        Some(("sha256", _)) => format!("sha256={sha256}\n"),
        Some(("size", _)) => format!("size={}\n", state.len()),
        _ => format!("{line}\n"),
    });
    let header: String = lines.collect();
    let mut to = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in [
        ("entry.txt", header.as_bytes()),
        ("snapshot.state", &state[..]),
    ] {
        to.start_file(name, options).unwrap();
        to.write_all(bytes).unwrap();
    }
    to.finish().unwrap().into_inner()
}

#[test]
fn a_moment_without_a_save_that_does_not_open_gives_way_to_a_start_and_is_not_offered_again() {
    let server = server_with(DS);
    // Left without ever saving.
    let mut phone = Device::of(&server, "other-device").opens(DS);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.leaves();
    drop(phone);
    {
        let mut state = server.state();
        let (listed, bytes) = &mut state.states[0];
        *bytes = that_does_not_open(bytes);
        listed["file_size_bytes"] = json!(bytes.len());
    }
    let mut phone = Device::of(&server, "phone").opens(DS);
    phone.opens_the_game();
    phone.is_offered();
    assert!(phone.shows(ON_THE_MOMENT));
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE));
    phone.leaves();
    phone.click("resume");
    phone.until_it_plays();
    phone.rests();
    assert!(!phone.shows(TAKE), "it would fail each time");
}

#[test]
fn a_save_that_is_here_is_offered_when_its_moment_takes_too_long() {
    let server = server_with(DS);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    server.has_state(4, 7, "Comet Drift.state", &state_of_another_app(&there(1)));
    let is_over = Arc::new(AtomicBool::new(false));
    let seen = is_over.clone();
    server.instead(move |request| {
        let is_it = request.path.contains("/states/");
        while is_it && !seen.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    });
    let mut phone = Device::of(&server, "phone").opens(DS);
    phone.opens_the_game();
    phone.until("it says that it looks", |phone| phone.shows(WITHOUT));
    phone.is_offered();
    assert!(!phone.play().unwrap().has_started());
    assert!(phone.shows(ON_ITS_TITLE));
    phone.answers(TAKE);
    phone.until_it_plays();
    assert_eq!(phone.save(), Some(there(1)));
    is_over.store(true, Ordering::SeqCst);
}

#[test]
fn a_moment_of_another_emulator_is_never_offered() {
    let server = server_with(DS);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let mut state = state_of_another_app(&there(1));
    state[4] = 9;
    server.has_state(4, 7, "Comet Drift.state", &state);
    let mut phone = Device::of(&server, "phone").opens(DS);
    phone.opens_the_game();
    phone.is_offered();
    assert!(phone.shows(ON_ITS_TITLE) && !phone.shows(ON_THE_MOMENT));
    assert_eq!(server.state().states.len(), 1, "it is still there");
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
    phone.click("resume");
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
    let mut phone = second.opens(SAVES_SOON);
    // It never said anything of what is there.
    assert_eq!(kept(&server), [0x5a]);
    phone.click("resume");
    phone.is_offered();
    phone.answers(STAY);
    phone.until_it_plays();
    phone.leaves();
    assert!(kept(&server).contains(&0x77), "{:?}", kept(&server));
    assert_eq!(phone.line(), "");
    drop(phone);
    let mut phone = first.opens(SAVES_SOON);
    phone.click("resume");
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

/// The only thing that changes anything there is a save or a moment that is added.
#[test]
fn a_whole_evening_of_play_only_adds_to_the_server() {
    let server = server_with(SAVES_SOON);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    server.has_save(4, 7, "Comet Drift.state", b"not a save");
    has_made_at(&server, 5, now() - 1000, BROKEN);
    let mut device = Device::of(&server, "phone");

    // A first start without network, which saves by itself.
    drop(device.opens(SAVES_SOON));
    is_down(&server);
    let mut phone = device.opens(SAVES_SOON);
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.leaves();
    drop(phone);
    is_back(&server);
    let before = server.state().saves.clone();

    let mut phone = device.opens(SAVES_SOON);
    assert_eq!(server.state().uploads, 0, "it waits for the answer");
    phone.opens_the_game();
    phone.is_offered();
    // The one of the first start is there already: a save made here after another device's is no
    // reason to offer that one.
    let before_it = phone.saved_here();
    phone.answers(TAKE);
    phone.until_it_plays();
    phone.until("it saved again", |phone| phone.saved_here() > before_it);
    phone.back();
    phone.click("snapshot");
    phone.settle();
    phone.click(RESUME);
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
    phone.click("reset-game");
    phone.settle();
    phone.click("do-reset");
    phone.until("it starts again", Phone::is_playing);
    phone.leaves();
    // An old save, from the list; then the network goes and comes back.
    let list = phone.list();
    phone.click(SAVES);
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
    // Someone else, on the same device.
    let second = server_with(SAVES_SOON);
    device.vault = signed_in(&second, "someone-else");
    drop(device.opens(SAVES_SOON));
    assert!(kept(&second).is_empty());

    let state = server.state();
    let kinds: BTreeSet<String> = state.requests.iter().map(kind_of).collect();
    let expected = [
        "GET /api/devices",
        "GET /api/platforms",
        "GET /api/roms",
        "GET /api/saves",
        "GET /api/saves/N/content",
        "GET /api/states",
        "GET /api/users/me",
        "GET /assets/romm/resources/roms/N/N/cover/big.png",
        "POST /api/saves",
        "POST /api/states",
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
    let there = (state.saves.len() + state.states.len()) as u64;
    assert_eq!(
        there,
        before.len() as u64 + 1 + state.uploads,
        "each is one more"
    );
}

#[test]
fn the_offer_is_answered_from_every_window() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    phone.opens_the_game();
    phone.is_offered();
    for window in super::reach::SHAPES {
        phone.turn(window);
        phone.settle();
        phone.focus_on(TAKE);
        phone.all_is_reached("the offer", window);
        assert!(phone.shows("opens-on-title"));
    }
}

// What the logo says of it.

fn is_lit(phone: &Phone) -> bool {
    let pose = phone.screen.state.front_logo.pose();
    pose.is_some_and(|pose| pose.inks.contains(&Ink::Lit))
}

/// No request with this in its path, of this method, is answered for as long as it holds.
fn holds_back(server: &FakeRomm, method: &'static str, part: &'static str) -> Gate {
    let is_open = Arc::new(AtomicBool::new(false));
    let seen = is_open.clone();
    server.instead(move |request| {
        let is_one = request.method == method && request.path.contains(part);
        while is_one && !seen.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    });
    Gate(is_open)
}

#[test]
fn the_logo_looks_around_while_a_save_is_looked_for_and_is_never_over_a_game() {
    let server = server_with(QUIET);
    server.has_save(3, 7, "Comet Drift.srm", &there(1));
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    let gate = Gate::on(&server);
    phone.opens_the_game();
    phone.until("it says that it looks", |phone| phone.shows(WITHOUT));
    let looks = |phone: &Phone| phone.screen.state.large_logo.pose();
    // The home is still there, under what plays.
    let is_over_the_game = |phone: &Phone| {
        let all = phone.screen.elements().into_iter();
        let mut over = all.skip_while(|each| each.key.as_deref() != Some("play"));
        over.any(|each| each.key.as_deref() == Some("logo"))
    };
    phone.until("the logo looks around", |phone| {
        is_over_the_game(phone) && looks(phone).is_some_and(|pose| pose.look.0 != 0)
    });
    gate.opens();
    phone.is_offered();
    assert!(!is_over_the_game(&phone), "it does not look any more");
    phone.answers(TAKE);
    phone.until_it_plays();
    assert!(!is_over_the_game(&phone));
    assert_eq!(looks(&phone), None);
}

#[test]
fn the_logo_shows_a_save_that_leaves_and_one_that_comes() {
    let server = server_with(SAVES_SOON);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(SAVES_SOON);
    let gate = holds_back(&server, "POST", "/saves");
    phone.opens_the_game();
    phone.until_it_plays();
    phone.until_saved_here();
    phone.back();
    phone.click("leave-game");
    phone.until("a light", is_lit);
    gate.opens();
    phone.rests();
    assert!(!is_lit(&phone));

    has_made_at(&server, 9, now() + 60, &there(9));
    let gate = holds_back(&server, "GET", "/content");
    phone.has_network(false);
    phone.has_network(true);
    phone.until("a light", is_lit);
    gate.opens();
    phone.rests();
    assert!(!is_lit(&phone));
}

#[test]
fn the_logo_sleeps_out_of_its_slot_while_the_server_is_away() {
    let server = server_with(QUIET);
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    let pose = |phone: &Phone| phone.screen.state.front_logo.pose().unwrap();
    let before = pose(&phone);
    is_down(&server);
    phone.games().refresh();
    phone.until("it is out and asleep", |phone| {
        pose(phone).slot > 0 && pose(phone).lids == 2
    });
    is_back(&server);
    phone.games().refresh();
    phone.until("it is back", |phone| pose(phone) == before);
}

#[test]
fn the_logo_leans_when_a_download_failed_and_trying_again_blows_on_it() {
    let server = server_with(QUIET);
    server.has(8, "Paper Kites.gba", b"save=512\nanother");
    let device = Device::of(&server, "phone");
    let mut phone = device.opens(QUIET);
    let elsewhere = |phone: &Phone| {
        let games = phone.screen.state.library.as_ref()?.games().iter();
        let is_there = |game: &&Game| matches!(game.place, Place::Elsewhere { .. });
        games.clone().find(is_there).cloned()
    };
    phone.until("the other game", |phone| elsewhere(phone).is_some());
    let game = elsewhere(&phone).unwrap();
    phone
        .screen
        .update(move |state, tx| state.open_card(&game, tx));
    let pose = |phone: &Phone| match &phone.screen.state.screen {
        Screen::Game(page) => page.logo.pose().unwrap(),
        _ => panic!("no page"),
    };
    phone.settle();
    server.instead(|request: &Request| {
        let is_file = request.path.contains("/files/");
        is_file.then(|| Answer::detail(404, "Not found"))
    });
    let press = |phone: &mut Phone| {
        let Screen::Game(page) = &phone.screen.state.screen else {
            panic!("no page");
        };
        let game = page.game.clone();
        phone
            .screen
            .update(move |state, tx| state.press_game(&game, tx));
    };
    press(&mut phone);
    phone.until("it leans", |phone| pose(phone).is_tilted);
    is_back(&server);
    press(&mut phone);
    phone.until("it blows", |phone| pose(phone).puff > 0);
    phone.until("it is in its slot", |phone| {
        !pose(phone).is_tilted && pose(phone).slot == 0
    });
}
