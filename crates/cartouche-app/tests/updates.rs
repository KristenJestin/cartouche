//! The updates, against a local server that stands for GitHub.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use cartouche_app::library::{self, Console, Game, Library};
use cartouche_app::update::{Installer, Place, Step, Updates, Version};
use cartouche_app::{Source, State, app_with, strings};
use rune::{Env, Key, KeyEvent, Runtime};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const APK: &[u8] = b"a whole new version, made up";

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

/// Answers what it is told to, and remembers what it was asked, head included.
#[derive(Clone)]
struct Server {
    address: String,
    pages: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self {
            address: format!("http://{}", listener.local_addr().unwrap()),
            pages: Arc::default(),
            asked: Arc::default(),
        };
        let shared = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let head: Vec<String> = lines
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let path = head[0].split(' ').nth(1).unwrap().to_owned();
                shared.asked.lock().unwrap().push(head.join("\n"));
                let page = shared.pages.lock().unwrap().get(&path).cloned();
                let status = if page.is_some() {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let body = page.unwrap_or_default();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        server
    }

    fn serve(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.pages.lock().unwrap().insert(path.into(), body.into());
    }

    /// Publishes these tags, each with its APK.
    fn publish(&self, tags: &[&str]) {
        let sum = format!("{:x}", Sha256::digest(APK));
        self.publish_with(tags, &format!("\"sha256:{sum}\""));
        for tag in tags {
            self.serve(&format!("/{tag}.apk"), APK);
        }
    }

    fn publish_with(&self, tags: &[&str], digest: &str) {
        let releases: Vec<String> = tags
            .iter()
            .map(|tag| {
                let name = format!("cartouche-{}.apk", tag.trim_start_matches('v'));
                format!(
                    r#"{{"tag_name":"{tag}","draft":false,"assets":[{{"name":"{name}","size":{},"digest":{digest},"browser_download_url":"{}/{tag}.apk"}}]}}"#,
                    APK.len(),
                    self.address
                )
            })
            .collect();
        self.serve("/releases", format!("[{}]", releases.join(",")));
    }

    fn asked(&self, path: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        let start = format!("GET {path} ");
        asked.iter().filter(|head| head.starts_with(&start)).count()
    }
}

/// Stands for Android: keeps what it was handed.
#[derive(Clone, Default)]
struct System {
    handed: Arc<Mutex<Vec<Vec<u8>>>>,
    broken: bool,
}

impl Installer for System {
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

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "no {what}");
        thread::sleep(Duration::from_millis(5));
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
        .publish(&["v0.1.0-beta.4", "v0.1.0-beta.12", "v0.1.0-beta.5"]);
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
        .publish(&["cores-1", "vcores-1", "cores-0.9.0"]);
    let updates = phone.open("0.1.0-beta.4");
    phone.looked(1);
    assert_eq!(updates.step(), Step::UpToDate);
}

#[test]
fn a_release_offers_no_beta_until_the_switch_is_on() {
    let phone = Phone::new();
    phone.server.publish(&["v0.2.0-beta.1", "v0.1.1"]);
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
    phone.server.publish(&["v0.1.0-beta.5"]);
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
    phone.server.publish_with(&["v0.1.0-beta.5"], "null");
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

    phone.server.publish(&["v0.1.0-beta.5"]);
    reaches(
        &phone.open("0.1.0-beta.4"),
        &Step::Offered(version("0.1.0-beta.5")),
    );
}

#[test]
fn a_second_launch_does_not_look_again_but_remembers_the_offer() {
    let phone = Phone::new();
    phone.server.publish(&["v0.1.0-beta.5"]);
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
    phone.server.publish(&[]);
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
    phone.server.publish(&["v0.1.0-beta.5"]);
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

#[test]
fn an_update_refused_is_offered_again_and_not_downloaded_twice() {
    let phone = Phone::new();
    phone.server.publish(&["v0.1.0-beta.5"]);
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
    phone.server.publish(&["v0.1.0-beta.5"]);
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
    phone.server.publish(&["v0.1.0-beta.5"]);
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
        phone.server.publish(&["v0.1.0-beta.12"]);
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
        until("installation", || phone.handed().len() == 1);
    }
}

#[test]
fn the_offer_leaves_the_buttons_of_the_last_game_free() {
    let phone = Phone::new();
    phone.server.publish(&["v0.1.0-beta.12"]);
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
    phone.server.publish(&["v0.1.0-beta.12"]);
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
        assert_eq!(press(&mut screen, Key::Down), "saves");
        assert_eq!(press(&mut screen, Key::Up), "resume");
    }
}

#[test]
fn an_app_that_does_not_update_itself_shows_nothing_about_it() {
    let screen = home(None, 1);
    assert_eq!(screen.find("betas"), None);
    assert_eq!(screen.find("update"), None);
}
