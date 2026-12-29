//! The play screen, without a window, with a core that plays a script and writes down what
//! reaches it (`cartouche-emu/tests/fake-core`). No sound output is ever opened but a fake one.

mod gamepad;
mod logo;
mod moved;
mod page;
mod passage;
mod placing;
mod reach;
mod saves;
mod sharing;
mod updated;

use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rune::{AppHandle, BackGestureEvent, Env, Mods, PhysicalInput, PhysicalKeyCode, Runtime};

use super::sound::{Pipe, Speaker};
use super::*;
use crate::home::{Source, State};
use crate::library::Library;
use crate::{Games, app_that_plays, strings};

const PORTRAIT: (f32, f32) = (360.0, 800.0);
const LANDSCAPE: (f32, f32) = (800.0, 360.0);
const DESKTOP: (f32, f32) = (1280.0, 800.0);

const GBA: (&str, &str) = ("a-game.gba", "save=8\nwrite=20-28");
const DS: (&str, &str) = ("a-game.nds", "save=8\nscreen=ds");

/// An output that says how many of it are open.
#[derive(Default)]
struct Fake(Arc<AtomicU32>);

impl Speakers for Fake {
    fn open(&self, _: &Pipe, _: bool) -> Result<Box<dyn Speaker>, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Opened(self.0.clone())))
    }
}

struct Opened(Arc<AtomicU32>);

impl Speaker for Opened {
    fn rate(&self) -> u32 {
        48_000
    }
    fn burst(&self) -> u32 {
        480
    }
    fn is_lost(&self) -> bool {
        false
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// There is one core at a time in the program, and `cargo test` runs the tests on several threads.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Phone {
    // In this order: the game ends before its files go, and before another begins.
    screen: Runtime<State>,
    app: AppHandle<State>,
    speakers: Arc<AtomicU32>,
    folder: Arc<tempfile::TempDir>,
    now: f64,
    _one: MutexGuard<'static, ()>,
}

/// The pixels to a point of a phone, or of a computer.
fn scale_of((width, height): (f32, f32)) -> f32 {
    if width.max(height) > 1000.0 { 1.0 } else { 3.0 }
}

struct NoVault;

impl cartouche_library::Vault for NoVault {
    fn read(&self) -> Result<Option<cartouche_library::Secret>, cartouche_library::Error> {
        Ok(None)
    }

    fn write(&self, _: &cartouche_library::Secret) -> Result<(), cartouche_library::Error> {
        Ok(())
    }

    fn forget(&self) -> Result<(), cartouche_library::Error> {
        Ok(())
    }
}

/// The program ends as it does for the player: what it still writes is waited for.
impl Drop for Phone {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.app.update(State::quit);
            self.screen.frame(1.0 / 60.0);
        }
    }
}

impl Phone {
    fn playing((name, script): (&str, &str), window: (f32, f32)) -> Phone {
        let mut phone = Phone::opening((name, script), window, window != DESKTOP);
        phone.frame();
        phone.play().unwrap().computed.start();
        phone.until("the game runs", |phone| {
            phone.shows("top-screen") && phone.frames() > 0
        });
        phone
    }

    fn open_again(&mut self) {
        let games = std::fs::read_dir(self.folder.path()).unwrap().flatten();
        let mut names = games.map(|file| file.path());
        let file = names
            .find(|file| file.extension().is_some_and(|e| e == "gba" || e == "nds"))
            .unwrap();
        self.app
            .update(move |state, tx| state.open_game(file, None, tx));
        self.frame();
        self.play().unwrap().computed.start();
        self.until("the game runs again", |phone| phone.frames() > 0);
    }

    fn opening(game: (&str, &str), window: (f32, f32), touch_buttons: bool) -> Phone {
        Phone::with(game, window, touch_buttons, false)
    }

    fn with(
        game: (&str, &str),
        window: (f32, f32),
        touch_buttons: bool,
        in_library: bool,
    ) -> Phone {
        let folder = Arc::new(tempfile::tempdir().unwrap());
        let vault = in_library.then(|| Arc::new(NoVault) as Arc<dyn cartouche_library::Vault>);
        Phone::launch(folder, game, window, touch_buttons, vault)
    }

    /// One launch of the app on the device whose files are in `folder`. With a vault the game is one
    /// of the library, and nothing plays yet.
    fn launch(
        folder: Arc<tempfile::TempDir>,
        game: (&str, &str),
        window: (f32, f32),
        touch_buttons: bool,
        vault: Option<Arc<dyn cartouche_library::Vault>>,
    ) -> Phone {
        let one = one_at_a_time();
        let tests = std::env::current_exe().unwrap();
        let fake = tests.with_file_name(format!("{DLL_PREFIX}cartouche_fake_core{DLL_SUFFIX}"));
        for core in ["mgba", "melondsds"] {
            let name = format!("{DLL_PREFIX}{core}_libretro{DLL_SUFFIX}");
            std::fs::copy(&fake, folder.path().join(name)).unwrap();
        }
        let file = folder.path().join(game.0);
        std::fs::write(&file, game.1).unwrap();
        let speakers = Fake::default();
        let open = speakers.0.clone();
        let machine = Machine {
            folders: Folders {
                cores: folder.path().to_owned(),
                data: folder.path().join("data"),
            },
            speakers: Some(Arc::new(speakers)),
            touch_buttons,
        };
        let app = if let Some(vault) = vault {
            let library = folder.path().join("data/library");
            let kept = cartouche_library::Library::open(&library).unwrap();
            kept.add(&cartouche_library::Files::new([file])).unwrap();
            let games = Games::new(library, folder.path().join("cache"), vault);
            app_that_plays(Source::Games(games), None, machine, None)
        } else {
            let source = Source::Library(Library::default());
            app_that_plays(source, None, machine, Some(file))
        };
        Phone {
            app: app.handle(),
            screen: app.headless_runtime(window, Env::new(false, scale_of(window))),
            speakers: open,
            folder,
            now: 0.0,
            _one: one,
        }
    }

    fn frame(&mut self) {
        self.now += 1.0 / 60.0;
        self.screen.frame(1.0 / 60.0);
    }

    /// The game is on a thread of its own, in real time.
    fn until(&mut self, what: &str, is: impl Fn(&Phone) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            self.frame();
            if is(self) {
                return;
            }
            assert!(Instant::now() < limit, "never: {what}\n{}", self.log());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Its buttons are there again. After a game they come with its new picture, which is made on a
    /// thread, in real time.
    fn is_home_back(&self) -> bool {
        self.screen.state.passage.is_none() && self.shows("resume")
    }

    /// Long enough for every animation to end.
    fn settle(&mut self) {
        for _ in 0..40 {
            self.frame();
        }
    }

    /// A click, until the button did what it does.
    fn click(&mut self, key: &str) {
        self.screen.click(key);
        while self.screen.state.presses.has_to_act() {
            self.frame();
        }
    }

    fn shows(&self, key: &str) -> bool {
        self.screen.find(key).is_some()
    }

    /// x, y, width, height.
    fn place(&self, key: &str) -> [f32; 4] {
        let place = self.screen.presented(key);
        place.unwrap_or_else(|| panic!("{key} is on the screen")).0
    }

    fn middle(&self, key: &str) -> (f32, f32) {
        let [x, y, width, height] = self.place(key);
        (x + width / 2.0, y + height / 2.0)
    }

    fn touch(&mut self, id: u64, phase: TouchPhase, at: (f32, f32)) {
        self.screen.touch(id, phase, at.0, at.1, self.now);
        self.frame();
    }

    fn down(&mut self, id: u64, key: &str) {
        self.touch(id, TouchPhase::Started, self.middle(key));
    }

    fn tap(&mut self, key: &str) {
        let at = self.middle(key);
        self.touch(9, TouchPhase::Started, at);
        self.touch(9, TouchPhase::Ended, at);
        self.settle();
    }

    fn back(&mut self) {
        self.screen.back_gesture(BackGestureEvent::Committed);
        self.settle();
    }

    fn key(&mut self, key: PhysicalKeyCode, pressed: bool) {
        self.screen.physical_input(PhysicalInput::Key {
            key,
            mods: Mods::default(),
            pressed,
            repeat: false,
            text: None,
            consumed_mods: Mods::default(),
        });
        self.frame();
    }

    /// The app leaves the phone's screen, or comes back to it.
    fn seen(&mut self, seen: bool) {
        self.app.update(move |state, tx| state.seen(seen, tx));
        self.frame();
    }

    fn turn(&mut self, window: (f32, f32)) {
        self.screen.set_viewport(window, scale_of(window));
        self.settle();
    }

    /// What reached the game, in order.
    fn log(&self) -> String {
        let log = self.folder.path().join("data/emulators/files/log.txt");
        std::fs::read_to_string(log).unwrap_or_default()
    }

    /// What the game was last told is held: libretro's bits, then the stylus.
    fn held(&self) -> (u16, Option<(i32, i32)>) {
        let log = self.log();
        let last = log.lines().rfind(|line| line.starts_with("input"));
        let Some(last) = last else {
            return (0, None);
        };
        let words: Vec<&str> = last.split(' ').collect();
        let number = |at: usize| words[at].parse::<i32>().unwrap();
        let stylus = (number(5) != 0).then(|| (number(3), number(4)));
        (number(1) as u16, stylus)
    }

    fn holds(&mut self, buttons: &[u16]) {
        let wanted = buttons.iter().fold(0, |all, bit| all | 1 << bit);
        self.until(&format!("{buttons:?} are held"), |phone| {
            phone.held().0 == wanted
        });
    }

    /// The newest save: what a pause caught comes before what the game had finished.
    fn save(&self) -> Option<Vec<u8>> {
        let games = std::fs::read_dir(self.folder.path().join("data/saves")).ok()?;
        let game = games.flatten().next()?.path();
        std::fs::read(game.join("game.sav.unsettled"))
            .or_else(|_| std::fs::read(game.join("game.sav")))
            .ok()
    }

    fn play(&self) -> Option<&Play> {
        match &self.screen.state.screen {
            crate::home::Screen::Play(play) => Some(play),
            _ => None,
        }
    }

    /// How many frames the game computed since the screen opened.
    fn frames(&self) -> usize {
        self.play().map_or(0, |play| play.computed.count())
    }

    fn sounds(&self) -> bool {
        self.speakers.load(Ordering::SeqCst) > 0
    }

    /// Nothing moves in the game any more: no frame for a tenth of a second.
    fn is_still(&mut self) -> bool {
        self.settle();
        std::thread::sleep(Duration::from_millis(60));
        let before = self.frames();
        std::thread::sleep(Duration::from_millis(100));
        self.frames() == before
    }
}

// libretro's numbers.
const B: u16 = 0;
const START: u16 = 3;
const UP: u16 = 4;
const LEFT: u16 = 6;
const RIGHT: u16 = 7;
const A: u16 = 8;
const L: u16 = 10;

const SAVED: [u8; 8] = [0x5a; 8];

#[test]
fn a_back_gesture_pauses_the_game_and_never_closes_it() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.back();
    assert!(phone.shows("sheet") && phone.shows("leave-game"));
    assert!(phone.is_still());
    let before = phone.frames();
    phone.back();
    assert!(!phone.shows("sheet") && phone.shows("top-screen"));
    phone.until("the game goes on", |phone| phone.frames() > before);
    for _ in 0..5 {
        phone.back();
    }
    assert!(phone.shows("sheet"), "still there after many of them");
}

#[test]
fn a_back_gesture_under_a_thumb_lets_go_of_what_it_held() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.down(1, "a");
    phone.holds(&[A]);
    phone.back();
    phone.back();
    phone.holds(&[]);
}

#[test]
fn leaving_from_the_pause_writes_the_save_and_goes_back_to_the_games() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.until("the game saved", |phone| phone.frames() > 30);
    phone.back();
    phone.click("leave-game");
    phone.until("the home is back", |phone| phone.play().is_none());
    assert_eq!(phone.save().as_deref(), Some(&SAVED[..]));
    assert!(!phone.sounds());
    assert!(phone.log().ends_with("deinit\n"));
}

#[test]
fn a_game_of_the_library_plays_and_is_then_the_one_the_home_resumes() {
    let mut phone = Phone::with(("Comet Drift.gba", GBA.1), PORTRAIT, true, true);
    phone.until("the home", |phone| phone.shows("resume"));
    let named = |phone: &Phone, name| phone.screen.find_by_role("button", name).is_ok();
    assert!(named(&phone, "Play, Comet Drift"), "nothing was played yet");
    phone.click("resume");
    phone.until("the game runs", |phone| phone.shows("top-screen"));
    assert_eq!(phone.play().unwrap().title, "Comet Drift");
    phone.back();
    phone.click("leave-game");
    phone.until("the home resumes it", |phone| {
        phone.play().is_none() && named(phone, "Continue, Comet Drift")
    });
    phone.settle();
    phone.click("resume");
    phone.until("the game runs again", |phone| phone.shows("top-screen"));
}

#[test]
fn a_game_starts_where_it_was_left_and_from_its_save_when_it_saved_since() {
    // Always in the middle of a save, on however slow a machine.
    let mut phone = Phone::playing((GBA.0, "save=8\nwrite=0-1000000"), PORTRAIT);
    phone.back();
    phone.click("leave-game");
    phone.until("the home is back", |phone| phone.play().is_none());
    // The game ran on to finish its save, and went back.
    let left = phone
        .log()
        .split("back to frame ")
        .nth(1)
        .unwrap()
        .lines()
        .next()
        .map(str::to_owned);
    phone.open_again();
    let log = phone.log();
    let (_, started) = log.rsplit_once("load ").unwrap();
    let began = started
        .split("back to frame ")
        .nth(1)
        .and_then(|rest| rest.lines().next());
    assert_eq!(began, left.as_deref());

    // Killed long after it was left: what the game wrote since is newer.
    phone.app.update(|state, tx| state.close_game(tx));
    phone.frame();
    let saves = std::fs::read_dir(phone.folder.path().join("data/saves")).unwrap();
    let game = saves.flatten().next().unwrap().path();
    std::fs::remove_file(game.join("game.sav.unsettled")).ok();
    let save = game.join("game.sav");
    std::fs::write(&save, [7; 8]).unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    let file = std::fs::File::options().write(true).open(&save).unwrap();
    file.set_modified(later).unwrap();
    phone.open_again();
    let log = phone.log();
    let (_, started) = log.rsplit_once("load ").unwrap();
    assert!(!started.contains("back to frame"), "{started}");
}

#[test]
fn leaving_the_app_pauses_in_silence_with_the_save_written_and_coming_back_goes_on() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.until("the sound is on", |phone| {
        phone.sounds() && phone.frames() > 30
    });
    phone.down(1, "a");
    phone.holds(&[A]);
    phone.seen(false);
    phone.until("the save is on the disk", |phone| {
        phone.save().as_deref() == Some(&SAVED[..])
    });
    phone.until("the sound is off", |phone| !phone.sounds());
    assert!(phone.is_still());
    let before = phone.frames();
    phone.seen(true);
    phone.until("it goes on by itself", |phone| {
        phone.frames() > before && phone.sounds()
    });
    assert!(!phone.shows("sheet"));
    phone.holds(&[]);
    assert!(!phone.log().contains("deinit"), "it is the same game");
}

#[test]
fn a_game_paused_by_the_player_stays_paused_when_the_app_comes_back() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.back();
    phone.seen(false);
    phone.seen(true);
    assert!(phone.shows("sheet"));
    assert!(phone.is_still());
    assert!(!phone.sounds());
}

#[test]
fn rotating_keeps_the_game_running_with_no_key_stuck_and_no_sound_cut() {
    let mut phone = Phone::playing(DS, PORTRAIT);
    phone.until("the sound is on", Phone::sounds);
    phone.down(1, "a");
    phone.holds(&[A]);
    let before = phone.frames();
    phone.turn(LANDSCAPE);
    phone.holds(&[]);
    assert!(phone.sounds());
    phone.until("the game goes on", |phone| phone.frames() > before);
    // The finger that stayed down is on something else now: it holds nothing until lifted.
    let at = phone.middle("b");
    phone.touch(1, TouchPhase::Moved, at);
    phone.touch(1, TouchPhase::Ended, at);
    phone.down(2, "a");
    phone.holds(&[A]);
    assert!(!phone.log().contains("deinit"), "it is the same game");
}

#[test]
fn several_fingers_reach_the_game_together() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    let [x, y, side, _] = phone.place("dpad");
    // Up and left at once, a thumb on A, a finger on L.
    phone.touch(1, TouchPhase::Started, (x + side * 0.2, y + side * 0.2));
    phone.holds(&[UP, LEFT]);
    phone.down(2, "a");
    phone.down(3, "l");
    phone.holds(&[UP, LEFT, A, L]);
    // From A to B without lifting, then lifted outside of any button.
    phone.touch(2, TouchPhase::Moved, phone.middle("b"));
    phone.holds(&[UP, LEFT, B, L]);
    phone.touch(2, TouchPhase::Moved, (180.0, 790.0));
    phone.touch(2, TouchPhase::Ended, (180.0, 790.0));
    phone.holds(&[UP, LEFT, L]);
    // Android takes the others back.
    phone.touch(1, TouchPhase::Cancelled, (x, y));
    phone.touch(3, TouchPhase::Cancelled, (x, y));
    phone.holds(&[]);
}

#[test]
fn the_stylus_follows_the_finger_and_stays_on_the_edge_it_left_by() {
    let mut phone = Phone::playing(DS, PORTRAIT);
    let [x, y, width, height] = phone.place("bottom-screen");
    phone.touch(1, TouchPhase::Started, (x + width / 2.0, y + height / 2.0));
    phone.until("the stylus is down", |phone| phone.held().1.is_some());
    let middle = phone.held().1.unwrap();
    phone.touch(1, TouchPhase::Moved, (x + width + 40.0, y + height / 2.0));
    phone.until("the stylus moved", |phone| {
        phone.held().1.is_some_and(|at| at != middle)
    });
    let edge = phone.held().1.unwrap();
    assert!(edge.0 > 32_400, "the last column: {edge:?}");
    assert!((edge.1 - middle.1).abs() < 200, "{edge:?} {middle:?}");
    assert_eq!(phone.held().0, 0, "the button beside is not pressed");
    phone.touch(1, TouchPhase::Ended, (x + width + 40.0, y));
    phone.until("the stylus is up", |phone| phone.held().1.is_none());
}

#[test]
fn one_tap_swaps_the_two_screens_and_the_stylus_goes_with_them() {
    let mut phone = Phone::playing(DS, LANDSCAPE);
    let (top, bottom) = (phone.place("top-screen"), phone.place("bottom-screen"));
    assert!(top[2] > bottom[2] * 2.0, "the main screen is the large one");
    phone.tap("swap");
    // To a pixel: each is put on whole ones.
    let same = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0);
    assert!(same(phone.place("top-screen"), bottom));
    assert!(same(phone.place("bottom-screen"), top));
    phone.down(1, "bottom-screen");
    phone.until("the stylus is down", |phone| phone.held().1.is_some());
    phone.touch(1, TouchPhase::Ended, (0.0, 0.0));
    phone.tap("swap");
    assert!(same(phone.place("top-screen"), top));
}

#[test]
fn the_menu_button_pauses() {
    for (game, window) in [(GBA, PORTRAIT), (DS, LANDSCAPE), (GBA, DESKTOP)] {
        let mut phone = Phone::playing(game, window);
        phone.tap("menu");
        assert!(phone.shows("sheet"), "in {window:?}");
        phone.click("resume-game");
        phone.settle();
        assert!(!phone.shows("sheet"), "in {window:?}");
    }
}

#[test]
fn the_keyboard_plays_on_a_computer() {
    let mut phone = Phone::playing(GBA, DESKTOP);
    assert!(!phone.shows("a") && !phone.shows("dpad"), "no touch button");
    phone.key(PhysicalKeyCode::ArrowRight, true);
    phone.key(PhysicalKeyCode::KeyX, true);
    phone.key(PhysicalKeyCode::Enter, true);
    phone.holds(&[RIGHT, A, START]);
    phone.key(PhysicalKeyCode::KeyX, false);
    phone.holds(&[RIGHT, START]);
    // Another window comes in front: the keys are lifted there.
    phone.screen.physical_input(PhysicalInput::FocusLost);
    phone.holds(&[]);
    phone.screen.key(rune::KeyEvent::from(rune::Key::Escape));
    phone.settle();
    assert!(phone.shows("sheet"));
    phone.key(PhysicalKeyCode::KeyX, true);
    phone.click("resume-game");
    phone.settle();
    phone.holds(&[]);
}

#[test]
fn a_mouse_is_a_stylus_on_a_computer() {
    let mut phone = Phone::playing(DS, DESKTOP);
    let (x, y) = phone.middle("bottom-screen");
    phone.screen.pointer_down(x, y);
    phone.until("the stylus is down", |phone| phone.held().1.is_some());
    phone.screen.pointer_up(x, y);
    phone.until("the stylus is up", |phone| phone.held().1.is_none());
}

#[test]
fn nothing_is_under_the_camera_nor_the_system_bars() {
    // The top, the right, the bottom, the left: a camera above, then on the left.
    let cases = [
        (PORTRAIT, [40.0, 0.0, 24.0, 0.0]),
        (LANDSCAPE, [0.0, 0.0, 16.0, 40.0]),
    ];
    for (window, safe) in cases {
        for game in [GBA, DS] {
            let mut phone = Phone::playing(game, window);
            phone.screen.set_safe_area(safe);
            phone.settle();
            let buttons = ["a", "b", "l", "r", "start", "select", "dpad", "menu"];
            for key in buttons {
                let [x, y, width, height] = phone.place(key);
                assert!(
                    y >= safe[0]
                        && x >= safe[3]
                        && x + width <= window.0 - safe[1]
                        && y + height <= window.1 - safe[2],
                    "{key} of {game:?} in {window:?}"
                );
            }
        }
    }
}

#[test]
fn a_file_that_is_no_game_says_so_and_goes_back_to_the_games() {
    for game in [("notes.txt", "hello"), ("broken.gba", "refuse")] {
        let mut phone = Phone::opening(game, PORTRAIT, true);
        phone.until("it says why", |phone| phone.shows("failed"));
        phone.back();
        assert!(phone.play().is_none());
        assert!(phone.shows("add-first"));
    }
}

#[test]
fn a_save_that_cannot_be_written_is_said() {
    let mut phone = Phone::playing(("a-game.gba", "save=8\nwrite=60-68"), PORTRAIT);
    // A file stands where the folder of the saves goes.
    let games = phone.folder.path().join("data/saves");
    std::fs::remove_dir_all(&games).ok();
    std::fs::write(&games, "").unwrap();
    phone.until("it is said", |phone| {
        phone.screen.state.notice == Some(strings::SAVE_FAILED.into())
    });
}

#[test]
fn while_the_game_runs_the_view_is_not_built_again() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.settle();
    phone.screen.check_live_only(true);
    phone.down(1, "a");
    phone.down(2, "dpad");
    phone.touch(1, TouchPhase::Ended, (0.0, 0.0));
    phone.settle();
    assert_eq!(phone.screen.live_only_warnings(), &[] as &[String]);
}

#[test]
fn five_presses_on_the_title_of_the_pause_measure_the_three_cases() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.back();
    for _ in 0..5 {
        phone.click("game-title");
        phone.frame();
    }
    phone.settle();
    assert!(phone.shows("instruction"));
    phone.down(1, "a");
    // The clock of the test runs ahead of the game's: the figures are those of a few frames.
    for _ in 0..12 * 60 {
        phone.frame();
    }
    assert!(phone.shows("instruction"), "lift the finger");
    phone.touch(1, TouchPhase::Ended, (0.0, 0.0));
    for _ in 0..25 * 60 {
        phone.frame();
    }
    assert!(phone.shows("figures"));
    phone.click("close-figures");
    phone.settle();
    assert!(!phone.shows("figures"));
    phone.play().unwrap().computed.start();
    let before = phone.frames();
    phone.until("the game goes on", |phone| phone.frames() > before);
}
