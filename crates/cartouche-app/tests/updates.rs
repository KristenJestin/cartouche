//! The updates, against a local server that stands for GitHub.

mod github;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

use cartouche_app::library::{self, Console, Game, Library};
use cartouche_app::update::{Check, Installer, Place, Step, Updates, Version, Way};
use cartouche_app::{Source, State, app_with, strings};
use github::{Server, until};
use rune::{Env, Key, KeyEvent, Runtime};
use tempfile::TempDir;

const APK: &[u8] = b"a whole new version, made up";

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

impl Server {
    /// Publishes these tags, each with its APK.
    fn publish_apks(&self, tags: &[&str]) {
        self.publish(tags, ".apk", APK);
        for tag in tags {
            self.serve(&format!("/{tag}.apk"), APK);
        }
    }
}

/// Stands for Android: keeps what it was handed.
#[derive(Clone, Default)]
struct System {
    handed: Arc<Mutex<Vec<Vec<u8>>>>,
    broken: bool,
    /// How many times it learnt that the player pressed "Install".
    wanted: Arc<Mutex<usize>>,
    /// Those of an app in which a game starts while the system takes the file.
    interrupted: Arc<Mutex<Option<Updates>>>,
    /// It does not let go of what an earlier launch gave it.
    installs: Arc<AtomicBool>,
}

impl Installer for System {
    fn is_installing(&self) -> bool {
        self.installs.load(Ordering::Relaxed)
    }

    fn wanted(&self) {
        *self.wanted.lock().unwrap() += 1;
    }

    fn prepare(&self, _: &Path) -> Result<(), String> {
        if let Some(updates) = self.interrupted.lock().unwrap().take() {
            assert!(updates.set_playing(true), "nothing is being replaced yet");
        }
        Ok(())
    }

    fn install(&self, apk: &Path) -> Result<(), String> {
        if self.broken {
            return Err("no room left".to_owned());
        }
        self.handed.lock().unwrap().push(fs::read(apk).unwrap());
        Ok(())
    }
}

struct Phone {
    folder: TempDir,
    server: Server,
    system: System,
}

impl Phone {
    fn new() -> Self {
        Self {
            folder: TempDir::new().unwrap(),
            server: Server::start(),
            system: System::default(),
        }
    }

    fn download(&self) -> PathBuf {
        self.folder.path().join("cache/update")
    }

    fn memory(&self) -> PathBuf {
        self.folder.path().join("files/updates.json")
    }

    /// Opens the app at this version.
    fn open(&self, installed: &str) -> Updates {
        let place = Place {
            memory: self.memory(),
            download: self.download(),
        };
        let releases = format!("{}/releases", self.server.address);
        let updates = Updates::new(version(installed), releases, place, self.system.clone());
        updates.start();
        updates
    }

    fn handed(&self) -> Vec<Vec<u8>> {
        self.system.handed.lock().unwrap().clone()
    }

    /// Waits for a look to have had its answer and been remembered.
    fn looked(&self, times: usize) {
        until("a look", || {
            self.server.asked("/releases") >= times && self.memory().exists()
        });
        thread::sleep(Duration::from_millis(50));
    }
}

fn reaches(updates: &Updates, step: &Step) {
    until(&format!("{step:?}, but {:?}", updates.step()), || {
        updates.step() == *step
    });
}

#[test]
fn a_release_is_above_its_betas_and_the_betas_are_counted() {
    let rising = [
        "0.1.0-beta.2",
        "0.1.0-beta.10",
        "0.1.0",
        "0.1.1-beta.1",
        "0.2.0-beta.1",
        "1.0.0",
    ];
    for pair in rising.windows(2) {
        assert!(version(pair[0]) < version(pair[1]), "{pair:?}");
    }
    for refused in [
        "cores-1",
        "0.0.0-local",
        "1.2",
        "1.2.3.4",
        "+1.2.3",
        "1.2.3-beta",
        "1.2.3-rc.1",
        "",
    ] {
        assert!(
            refused.parse::<Version>().is_err(),
            "{refused:?} is a version"
        );
    }
}

#[test]
fn a_newer_beta_is_offered_downloaded_and_handed_to_the_system() {
    let phone = Phone::new();
    phone
        .server
        .publish_apks(&["v0.1.0-beta.4", "v0.1.0-beta.12", "v0.1.0-beta.5"]);
    let updates = phone.open("0.1.0-beta.4");
    let newest = version("0.1.0-beta.12");
    reaches(&updates, &Step::Offered(newest));
    assert_eq!(
        phone.server.asked("/v0.1.0-beta.12.apk"),
        0,
        "nothing is downloaded unasked"
    );

    updates.install();
    reaches(&updates, &Step::Installing(newest));
    until("installation", || phone.handed() == [APK]);
}

#[test]
fn the_release_of_the_emulators_is_never_offered() {
    let phone = Phone::new();
    phone
        .server
        .publish_apks(&["cores-1", "vcores-1", "cores-0.9.0"]);
    let updates = phone.open("0.1.0-beta.4");
    phone.looked(1);
    assert_eq!(updates.step(), Step::UpToDate);
}

#[test]
fn a_release_offers_no_beta_until_the_switch_is_on() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.2.0-beta.1", "v0.1.1"]);
    let updates = phone.open("0.1.0");
    assert!(!updates.betas());
    reaches(&updates, &Step::Offered(version("0.1.1")));

    updates.set_betas(true);
    reaches(&updates, &Step::Offered(version("0.2.0-beta.1")));
    assert!(phone.open("0.1.0").betas(), "the switch is forgotten");

    updates.set_betas(false);
    reaches(&updates, &Step::Offered(version("0.1.1")));
}

#[test]
fn a_beta_gets_the_next_betas_from_the_first_one() {
    let phone = Phone::new();
    assert!(phone.open("0.1.0-beta.1").betas());
}

#[test]
fn a_file_changed_on_the_way_is_never_handed_to_the_system() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    for wrong in [
        &b"a whole new version, by a thief"[..],
        &APK[..10],
        b"",
        &[7; 5000],
    ] {
        phone.server.serve("/v0.1.0-beta.5.apk", wrong);
        let updates = phone.open("0.1.0-beta.4");
        reaches(&updates, &Step::Offered(version("0.1.0-beta.5")));
        updates.install();
        reaches(&updates, &Step::Failed(version("0.1.0-beta.5")));
        assert_eq!(
            fs::read_dir(phone.download()).unwrap().count(),
            0,
            "it is kept"
        );
    }
    assert!(phone.handed().is_empty());
}

#[test]
fn a_release_without_a_sum_is_not_offered() {
    let phone = Phone::new();
    phone
        .server
        .publish_with(&["v0.1.0-beta.5"], ".apk", APK, "null");
    let updates = phone.open("0.1.0-beta.4");
    phone.looked(1);
    assert_eq!(updates.step(), Step::UpToDate);
}

#[test]
fn without_network_nothing_is_said_and_it_looks_again_at_the_next_launch() {
    let phone = Phone::new();
    let updates = phone.open("0.1.0-beta.4");
    until("a look", || phone.server.asked("/releases") == 1);
    thread::sleep(Duration::from_millis(50));
    assert_eq!(updates.step(), Step::UpToDate);

    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    reaches(
        &phone.open("0.1.0-beta.4"),
        &Step::Offered(version("0.1.0-beta.5")),
    );
}

#[test]
fn a_second_launch_does_not_look_again_but_remembers_the_offer() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    phone.open("0.1.0-beta.4");
    phone.looked(1);

    let updates = phone.open("0.1.0-beta.4");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(updates.step(), Step::Offered(version("0.1.0-beta.5")));
    assert_eq!(phone.server.asked("/releases"), 1);

    let updated = phone.open("0.1.0-beta.5");
    assert_eq!(updated.step(), Step::UpToDate, "it offers itself");
}

#[test]
fn the_look_says_nothing_about_the_player() {
    let phone = Phone::new();
    phone.server.publish_apks(&[]);
    phone.open("0.1.0-beta.4");
    phone.looked(1);
    let head = phone.server.asked.lock().unwrap()[0].to_lowercase();
    let names: Vec<_> = head
        .lines()
        .skip(1)
        .filter_map(|line| line.split(':').next())
        .collect();
    for name in &names {
        assert!(
            ["host", "user-agent", "accept", "accept-encoding"].contains(name),
            "{head}"
        );
    }
    assert!(head.contains("user-agent: cartouche\n") || head.ends_with("user-agent: cartouche"));
}

#[test]
fn an_update_waits_for_the_end_of_the_game() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let next = version("0.1.0-beta.5");
    let updates = phone.open("0.1.0-beta.4");
    updates.set_playing(true);
    phone.looked(1);
    assert_eq!(
        updates.step(),
        Step::UpToDate,
        "it is offered during the game"
    );
    updates.set_playing(false);
    assert_eq!(updates.step(), Step::Offered(next));

    // A game started while the update downloads: the system asks nothing before its end.
    updates.install();
    updates.set_playing(true);
    until("download", || {
        phone.download().join("cartouche.apk").exists()
    });
    thread::sleep(Duration::from_millis(100));
    assert!(phone.handed().is_empty(), "the system asks during the game");
    updates.set_playing(false);
    until("installation", || phone.handed().len() == 1);
}

/// Without its window nothing of the system's stands between the installation and the game.
#[test]
fn a_game_started_while_the_system_takes_the_file_is_not_stopped_by_it() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let next = version("0.1.0-beta.5");
    let updates = phone.open("0.1.0-beta.4");
    reaches(&updates, &Step::Offered(next));
    *phone.system.interrupted.lock().unwrap() = Some(updates.clone());
    updates.install();
    until("the game", || {
        phone.system.interrupted.lock().unwrap().is_none()
    });
    thread::sleep(Duration::from_millis(100));
    assert!(phone.handed().is_empty(), "installed during the game");
    updates.set_playing(false);
    until("installation", || phone.handed().len() == 1);
}

#[test]
fn no_game_starts_once_the_system_replaces_the_app() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let next = version("0.1.0-beta.5");
    let updates = phone.open("0.1.0-beta.4");
    reaches(&updates, &Step::Offered(next));
    updates.install();
    until("installation", || phone.handed().len() == 1);
    until("the refusal of a game", || !updates.set_playing(true));
    assert_eq!(updates.step(), Step::Installing(next), "it still says so");

    // The player refused: the app stays, and plays.
    updates.not_installed(false);
    assert!(updates.set_playing(true));
}

#[test]
fn an_app_opened_again_during_an_installation_starts_no_game_until_it_ends() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let next = version("0.1.0-beta.5");
    let killed = phone.open("0.1.0-beta.4");
    reaches(&killed, &Step::Offered(next));
    killed.install();
    until("installation", || phone.handed().len() == 1);

    phone.system.installs.store(true, Ordering::Relaxed);
    let updates = phone.open("0.1.0-beta.4");
    assert!(!updates.set_playing(true), "a game starts and will be cut");
    assert_eq!(updates.step(), Step::Installing(next));
    updates.install();
    thread::sleep(Duration::from_secs(1));
    assert!(!updates.set_playing(true), "it is forgotten");
    assert_eq!(phone.handed().len(), 1, "it is installed twice");

    // It failed: a version that is in its place would have stopped the app.
    phone.system.installs.store(false, Ordering::Relaxed);
    reaches(&updates, &Step::Offered(next));
    assert!(updates.set_playing(true));
}

#[test]
fn an_installation_of_an_earlier_launch_that_never_ends_frees_the_player_after_two_minutes() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    phone.system.installs.store(true, Ordering::Relaxed);
    let next = version("0.1.0-beta.5");
    let updates = phone.open("0.1.0-beta.4");
    // What a look finds meanwhile may be what is being installed: it is not offered.
    reaches(&updates, &Step::Installing(next));
    updates.skip(MINUTE);
    thread::sleep(Duration::from_secs(1));
    assert!(!updates.set_playing(true), "too soon");
    updates.skip(MINUTE);
    reaches(&updates, &Step::Offered(next));
    assert!(updates.set_playing(true));
}

#[test]
fn the_system_is_told_that_the_player_wants_the_update_when_they_press_install() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let updates = phone.open("0.1.0-beta.4");
    reaches(&updates, &Step::Offered(version("0.1.0-beta.5")));
    assert_eq!(*phone.system.wanted.lock().unwrap(), 0, "at launch");
    updates.install();
    assert_eq!(*phone.system.wanted.lock().unwrap(), 1);
}

#[test]
fn an_update_refused_is_offered_again_and_not_downloaded_twice() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let next = version("0.1.0-beta.5");
    let updates = phone.open("0.1.0-beta.4");
    reaches(&updates, &Step::Offered(next));
    for times in 1..=2 {
        updates.install();
        until("installation", || phone.handed().len() == times);
        updates.not_installed(false);
        assert_eq!(updates.step(), Step::Offered(next));
    }
    assert_eq!(phone.server.asked("/v0.1.0-beta.5.apk"), 1);
    updates.install();
    until("installation", || phone.handed().len() == 3);
    updates.not_installed(true);
    assert_eq!(updates.step(), Step::Failed(next));
}

#[test]
fn a_system_that_cannot_take_the_update_says_so() {
    let mut phone = Phone::new();
    phone.system.broken = true;
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let updates = phone.open("0.1.0-beta.4");
    reaches(&updates, &Step::Offered(version("0.1.0-beta.5")));
    updates.install();
    reaches(&updates, &Step::Failed(version("0.1.0-beta.5")));
}

#[test]
fn an_update_never_touches_the_files_of_the_player() {
    let phone = Phone::new();
    let games = phone.folder.path().join("files/games");
    fs::create_dir_all(&games).unwrap();
    fs::write(games.join("made-up.save"), "a position").unwrap();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let updates = phone.open("0.1.0-beta.4");
    reaches(&updates, &Step::Offered(version("0.1.0-beta.5")));
    updates.install();
    until("installation", || phone.handed().len() == 1);

    phone.open("0.1.0-beta.5");
    assert!(!phone.download().exists(), "the APK stays once installed");
    assert_eq!(
        fs::read_to_string(games.join("made-up.save")).unwrap(),
        "a position"
    );
}

/// The home of an empty library, or of one game, at the size of a phone.
fn home(updates: Option<Updates>, games: usize) -> Runtime<State> {
    let game = Game {
        key: None,
        title: "Made up".to_owned(),
        console: Console::ALL[0],
        cover: None,
        logo: None,
        last_played: Some(SystemTime::now()),
        picture: None,
        place: library::Place::OnDevice(None),
    };
    let library = Source::Library(Library::new(vec![game; games]));
    let mut screen = app_with(library, updates).headless_runtime(PHONE, Env::default());
    frames(&mut screen);
    screen
}

/// Long enough for every animation to end.
fn frames(screen: &mut Runtime<State>) {
    for _ in 0..60 {
        screen.frame(1.0 / 60.0);
    }
}

const PHONE: (f32, f32) = (360.0, 800.0);

#[test]
fn the_home_offers_the_update_and_the_switch() {
    for games in [0, 1] {
        let phone = Phone::new();
        phone.server.publish_apks(&["v0.1.0-beta.12"]);
        let updates = phone.open("0.1.0-beta.4");
        let offered = Step::Offered(version("0.1.0-beta.12"));
        reaches(&updates, &offered);

        let mut screen = home(Some(updates.clone()), games);
        let button = screen.find_by_role("button", strings::UPDATE_INSTALL);
        let line = button.expect("no button").rect;
        assert!(
            line[0] >= 0.0 && line[0] + line[2] <= PHONE.0,
            "it is cut: {line:?}"
        );
        // With a few games it is under all of them.
        if games > 0 {
            screen.click("all-games");
            frames(&mut screen);
        }
        screen.click("betas");
        assert!(!updates.betas());
        frames(&mut screen);
        if games > 0 {
            screen.click("close-search");
            frames(&mut screen);
        }
        assert_eq!(screen.find("update"), None);
        updates.set_betas(true);
        reaches(&updates, &offered);
        frames(&mut screen);
        screen.click("update-install");
        frames(&mut screen);
        until("installation", || phone.handed().len() == 1);
    }
}

#[test]
fn the_offer_leaves_the_buttons_of_the_last_game_free() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.12"]);
    let updates = phone.open("0.1.0-beta.4");
    reaches(&updates, &Step::Offered(version("0.1.0-beta.12")));
    for window in [PHONE, (PHONE.1, PHONE.0), (1280.0, 800.0)] {
        let mut screen = home(Some(updates.clone()), 1);
        screen.set_viewport(window, 1.0);
        frames(&mut screen);
        let install = screen.find_by_role("button", strings::UPDATE_INSTALL);
        let [_, y, _, height] = install.expect("no button").rect;
        let (title, _) = screen.presented("title").expect("the game's name");
        assert!(
            y >= 0.0 && y + height <= title[1],
            "in {window:?} the offer, down to {}, covers {title:?}",
            y + height
        );
    }
}

/// A gamepad's directions are the same keys.
#[test]
fn the_arrows_reach_the_line_at_the_top_and_come_back() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.12"]);
    let updates = phone.open("0.1.0-beta.4");
    reaches(&updates, &Step::Offered(version("0.1.0-beta.12")));
    for games in [1, 3] {
        let mut screen = home(Some(updates.clone()), games);
        let press = |screen: &mut Runtime<State>, key: Key| {
            screen.key(KeyEvent::from(key));
            frames(screen);
            let mut all = screen.elements().into_iter();
            let focused = all.find(|each| each.focused);
            focused.and_then(|each| each.key).unwrap_or_default()
        };
        assert_eq!(press(&mut screen, Key::Down), "resume");
        assert_eq!(press(&mut screen, Key::Up), "update-install");
        assert_eq!(press(&mut screen, Key::Up), "update-install");
        assert_eq!(press(&mut screen, Key::Down), "resume");
        assert_eq!(press(&mut screen, Key::Right), "saves");
        assert_eq!(press(&mut screen, Key::Up), "update-install");
    }
}

#[test]
fn an_app_that_does_not_update_itself_shows_nothing_about_it() {
    let screen = home(None, 1);
    assert_eq!(screen.find("betas"), None);
    assert_eq!(screen.find("update"), None);
}

/// Stands for a computer: a version that puts itself in place, or that may not.
#[derive(Clone)]
struct Computer {
    way: Way,
    did: Arc<Mutex<Vec<&'static str>>>,
    /// Those of an app in which a game starts while the new version is prepared.
    interrupted: Arc<Mutex<Option<Updates>>>,
}

impl Computer {
    fn new(way: Way) -> Self {
        Self {
            way,
            did: Arc::default(),
            interrupted: Arc::default(),
        }
    }

    fn did(&self) -> Vec<&'static str> {
        self.did.lock().unwrap().clone()
    }
}

impl Installer for Computer {
    fn way(&self) -> Way {
        self.way
    }

    fn prepare(&self, _: &Path) -> Result<(), String> {
        self.did.lock().unwrap().push("prepare");
        if let Some(updates) = self.interrupted.lock().unwrap().take() {
            updates.set_playing(true);
        }
        Ok(())
    }

    fn install(&self, _: &Path) -> Result<(), String> {
        self.did.lock().unwrap().push("install");
        Ok(())
    }

    fn restart(&self) {
        self.did.lock().unwrap().push("restart");
    }
}

fn open_on(phone: &Phone, computer: &Computer) -> Updates {
    let place = Place {
        memory: phone.memory(),
        download: phone.download(),
    };
    let releases = format!("{}/releases", phone.server.address);
    let updates = Updates::new(version("0.1.0-beta.4"), releases, place, computer.clone());
    updates.start();
    updates
}

#[test]
fn on_a_computer_update_then_restart_closes_the_app() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let computer = Computer::new(Way::Itself);
    let updates = open_on(&phone, &computer);
    let next = version("0.1.0-beta.5");
    reaches(&updates, &Step::Offered(next));
    assert!(!updates.restart(), "there is nothing to restart as");

    let mut screen = home(Some(updates.clone()), 1);
    assert!(screen.find_by_role("button", strings::UPDATE).is_ok());
    assert_eq!(phone.server.asked("/v0.1.0-beta.5.apk"), 0);
    screen.click("update-install");
    frames(&mut screen);
    reaches(&updates, &Step::Ready(next));
    assert_eq!(computer.did(), ["prepare", "install"]);
    assert!(!phone.download().exists(), "the archive stays");
    // Neither the switch nor a look offers it again.
    updates.set_betas(false);
    phone.looked(2);
    assert_eq!(updates.step(), Step::Ready(next));

    frames(&mut screen);
    let restart = screen.find_by_role("button", strings::UPDATE_RESTART);
    assert!(restart.is_ok(), "it does not say how to use it");
    screen.click("update-install");
    frames(&mut screen);
    assert_eq!(computer.did(), ["prepare", "install", "restart"]);
    assert_eq!(
        format!("{:?}", screen.take_shell_request()),
        "Some(Quit)",
        "the app stays open"
    );
}

#[test]
fn on_a_computer_nothing_is_put_in_place_during_a_game() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let computer = Computer::new(Way::Itself);
    let updates = open_on(&phone, &computer);
    let next = version("0.1.0-beta.5");
    reaches(&updates, &Step::Offered(next));
    updates.install();
    updates.set_playing(true);
    until("download", || {
        phone.download().join("cartouche.apk").exists()
    });
    thread::sleep(Duration::from_millis(100));
    assert!(!computer.did().contains(&"install"), "during the game");
    assert!(!updates.restart(), "it restarts during the game");
    updates.set_playing(false);
    reaches(&updates, &Step::Ready(next));

    updates.set_playing(true);
    assert!(!updates.restart(), "it restarts during the game");
}

#[test]
fn a_game_started_while_the_new_version_is_prepared_keeps_it_out_of_its_place() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let computer = Computer::new(Way::Itself);
    let updates = open_on(&phone, &computer);
    let next = version("0.1.0-beta.5");
    reaches(&updates, &Step::Offered(next));
    *computer.interrupted.lock().unwrap() = Some(updates.clone());
    updates.install();
    until("preparation", || computer.did() == ["prepare"]);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(computer.did(), ["prepare"], "put in place during the game");
    updates.set_playing(false);
    reaches(&updates, &Step::Ready(next));
}

#[test]
fn a_program_that_may_not_replace_itself_opens_the_page_of_the_version() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    let computer = Computer::new(Way::Page);
    let updates = open_on(&phone, &computer);
    let offered = Step::Offered(version("0.1.0-beta.5"));
    reaches(&updates, &offered);
    let mut screen = home(Some(updates.clone()), 1);
    assert!(screen.find_by_role("button", strings::UPDATE_PAGE).is_ok());
    screen.click("update-install");
    frames(&mut screen);
    assert_eq!(
        screen.take_url_requests(),
        ["https://github.com/KristenJestin/cartouche/releases/tag/v0.1.0-beta.5"]
    );
    updates.install();
    assert_eq!(updates.step(), offered);
    assert_eq!(phone.server.asked("/v0.1.0-beta.5.apk"), 0);
    assert!(computer.did().is_empty());
}

const MINUTE: Duration = Duration::from_secs(60);

impl Phone {
    /// As if the last look had its answer that long ago.
    fn last_looked(&self, ago: Duration) {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let looked = now.unwrap().saturating_sub(ago).as_secs();
        fs::create_dir_all(self.memory().parent().unwrap()).unwrap();
        fs::write(self.memory(), format!("{{\"looked\":{looked}}}")).unwrap();
    }

    /// Nothing more is asked than `times`, once what may be on its way has had the time to leave.
    fn asked_stays(&self, times: usize) {
        thread::sleep(Duration::from_millis(100));
        assert_eq!(self.server.asked("/releases"), times);
    }
}

fn says(updates: &Updates, check: Option<Check>) {
    until(&format!("{check:?}, but {:?}", updates.check()), || {
        updates.check() == check
    });
}

#[test]
fn an_app_opened_again_after_five_minutes_looks() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    phone.last_looked(6 * MINUTE);
    reaches(
        &phone.open("0.1.0-beta.4"),
        &Step::Offered(version("0.1.0-beta.5")),
    );
}

#[test]
fn an_app_opened_again_sooner_does_not_look() {
    let phone = Phone::new();
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    phone.last_looked(4 * MINUTE);
    phone.open("0.1.0-beta.4");
    phone.asked_stays(0);
}

#[test]
fn coming_back_from_a_game_does_not_count_as_a_look_of_its_own() {
    let phone = Phone::new();
    phone.server.publish_apks(&[]);
    let updates = phone.open("0.1.0-beta.4");
    phone.looked(1);
    updates.set_playing(true);
    updates.skip(20 * MINUTE);
    updates.set_playing(false);
    phone.asked_stays(1);
}

#[test]
fn an_app_left_open_looks_every_thirty_minutes() {
    let phone = Phone::new();
    phone.server.publish_apks(&[]);
    let updates = phone.open("0.1.0-beta.4");
    phone.looked(1);
    updates.skip(29 * MINUTE);
    updates.wonder();
    assert_eq!(phone.server.asked("/releases"), 1);
    updates.skip(2 * MINUTE);
    updates.wonder();
    assert_eq!(phone.server.asked("/releases"), 2);
    assert_eq!(updates.check(), None);
}

#[test]
fn a_press_looks_at_once_even_right_after_another_look() {
    let phone = Phone::new();
    phone.server.publish_apks(&[]);
    let updates = phone.open("0.1.0-beta.4");
    phone.looked(1);
    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    updates.check_now();
    reaches(&updates, &Step::Offered(version("0.1.0-beta.5")));
    assert_eq!(phone.server.asked("/releases"), 2);
}

#[test]
fn two_presses_make_one_request() {
    let phone = Phone::new();
    phone.server.publish_apks(&[]);
    phone.last_looked(MINUTE);
    let updates = phone.open("0.1.0-beta.4");
    let held = phone.server.gate.lock().unwrap();
    updates.check_now();
    updates.check_now();
    assert_eq!(updates.check(), Some(Check::Looking));
    until("the request", || phone.server.asked("/releases") == 1);
    drop(held);
    says(&updates, Some(Check::Latest));
    phone.asked_stays(1);
}

#[test]
fn a_press_says_that_the_version_is_the_latest_or_what_is_newer() {
    let phone = Phone::new();
    phone.server.publish_apks(&[]);
    phone.last_looked(MINUTE);
    let updates = phone.open("0.1.0-beta.4");
    updates.check_now();
    says(&updates, Some(Check::Latest));

    phone.server.publish_apks(&["v0.1.0-beta.5"]);
    updates.check_now();
    let newer = version("0.1.0-beta.5");
    says(&updates, Some(Check::Found(newer)));
    assert_eq!(updates.step(), Step::Offered(newer));
}

#[test]
fn a_failure_asked_for_by_the_player_is_said_and_an_automatic_one_is_not() {
    let phone = Phone::new();
    let updates = phone.open("0.1.0-beta.4");
    until("a look", || phone.server.asked("/releases") == 1);
    phone.asked_stays(1);
    assert_eq!(updates.check(), None, "an automatic look says nothing");
    assert_eq!(updates.step(), Step::UpToDate);

    updates.check_now();
    says(&updates, Some(Check::Unanswered));
}

/// Every answer is on the screen beside the button, with the version that runs.
#[test]
fn each_answer_is_said_beside_the_button() {
    let phone = Phone::new();
    phone.last_looked(MINUTE);
    let updates = phone.open("0.1.0-beta.4");
    let mut screen = alone(&updates);
    let shows = |screen: &mut Runtime<State>, words: &str| {
        frames(screen);
        let said = screen.elements();
        let said = said.iter().any(|each| each.text.as_deref() == Some(words));
        assert!(said, "{words:?} is not said");
    };
    shows(&mut screen, &strings::version(version("0.1.0-beta.4")));

    let held = phone.server.gate.lock().unwrap();
    screen.click(CHECK);
    frames(&mut screen);
    shows(&mut screen, strings::CHECK_LOOKING);
    drop(held);
    says(&updates, Some(Check::Unanswered));
    shows(&mut screen, strings::CHECK_UNANSWERED);

    phone.server.publish_apks(&[]);
    screen.click(CHECK);
    frames(&mut screen);
    says(&updates, Some(Check::Latest));
    shows(&mut screen, strings::CHECK_LATEST);
}

const CHECK: &str = "check-updates";

/// The home of a library without a game.
fn alone(updates: &Updates) -> Runtime<State> {
    home(Some(updates.clone()), 0)
}

#[test]
fn the_button_is_reached_with_a_gamepad_and_with_a_finger_in_every_shape() {
    for window in [PHONE, (PHONE.1, PHONE.0), (1280.0, 800.0)] {
        // Alone on the home, and in "All games".
        for (games, open) in [(0, None), (1, Some("all-games")), (30, Some("all-games"))] {
            let phone = Phone::new();
            phone.server.publish_apks(&[]);
            phone.last_looked(MINUTE);
            let updates = phone.open("0.1.0-beta.4");
            let mut screen = home(Some(updates.clone()), games);
            screen.set_viewport(window, 1.0);
            frames(&mut screen);
            let at = format!("in {window:?} with {games} games, after {open:?}");
            if let Some(open) = open {
                screen.click(open);
                frames(&mut screen);
                // They are after the last game.
                screen.wheel(window.0 / 2.0, window.1 * 0.7, -100_000.0);
                frames(&mut screen);
            }
            {
                for words in [
                    strings::CHECK_FOR_UPDATES,
                    &strings::version(version("0.1.0-beta.4")),
                    strings::GET_THE_BETAS,
                ] {
                    let mut all = screen.elements().into_iter();
                    let seen =
                        all.find(|each| each.text.as_deref() == Some(words) && each.rect[3] > 0.0);
                    let [_, y, _, height] = seen.expect(words).rect;
                    assert!(
                        y >= 0.0 && y + height <= window.1,
                        "{words} is not seen {at}"
                    );
                }
            }

            let found = screen.find_by_role("button", strings::CHECK_FOR_UPDATES);
            let found = found.unwrap_or_else(|_| panic!("no button {at}"));
            let [x, y, width, height] = found.rect;
            assert!(
                x >= 0.0 && x + width <= window.0,
                "cut {at}: {:?}",
                found.rect
            );
            assert!(height >= 44.0, "too low for a finger {at}");

            // From the top of the list, as a player comes to it.
            let switch_y = screen.find_by_role("switch", strings::GET_THE_BETAS);
            let is_beside = (switch_y.expect("no switch").rect[1] - y).abs() < 20.0;
            if open.is_some() {
                screen.wheel(window.0 / 2.0, window.1 * 0.7, 100_000.0);
                frames(&mut screen);
            }

            // A gamepad's directions are the same keys: down to its line, then along it.
            let focused = |screen: &mut Runtime<State>, key: Key| {
                screen.key(KeyEvent::from(key));
                frames(screen);
                let mut all = screen.elements().into_iter();
                let focused = all.find(|each| each.focused);
                focused.and_then(|each| each.key).unwrap_or_default()
            };
            // Beside the switch where both fit on one line, under it elsewhere.
            let along = if is_beside { Key::Right } else { Key::Down };
            let (mut reached, mut last) = (false, String::new());
            for _ in 0..40 {
                let mut now = focused(&mut screen, Key::Down);
                // The keys, at the bottom of the screen without a game, are before the switch.
                if now == last && now == "change-keys" {
                    now = focused(&mut screen, Key::Right);
                }
                if now == "betas" {
                    now = focused(&mut screen, along.clone());
                }
                if now == CHECK {
                    reached = true;
                    break;
                }
                last = now;
            }
            assert!(reached, "the arrows do not reach it {at}");
            // What a press answers is beside or under it, and seen.
            let version = strings::version(version("0.1.0-beta.4"));
            let mut all = screen.elements().into_iter();
            let said = all.find(|each| {
                each.text.as_deref() == Some(&*version) && {
                    let [_, y, _, height] = each.rect;
                    height > 0.0 && y >= 0.0 && y + height <= window.1
                }
            });
            assert!(said.is_some(), "the version is not seen {at}");
            screen.key(KeyEvent::from(Key::Enter));
            frames(&mut screen);
            says(&updates, Some(Check::Latest));

            frames(&mut screen);
            // Under "All games" the home is still there, with its own: the one that is seen.
            screen.click_by_role("button", strings::CHECK_FOR_UPDATES);
            frames(&mut screen);
            says(&updates, Some(Check::Latest));
            until("the two looks", || phone.server.asked("/releases") == 2);
        }
    }
}
