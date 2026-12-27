//! The home screen, played without a window. The covers have their own tests.

use std::time::{Duration, SystemTime};

use cartouche_app::library::{Console, Game, Library, Place};
use cartouche_app::{Source, State, app};
use rune::{Env, Key, KeyEvent, Runtime};

const PORTRAIT: (f32, f32) = (360.0, 800.0);
const LANDSCAPE: (f32, f32) = (800.0, 360.0);
const DESKTOP: (f32, f32) = (1280.0, 800.0);
const EVERY_WINDOW: [(f32, f32); 3] = [PORTRAIT, LANDSCAPE, DESKTOP];

/// Half on each console; the first was played an hour ago.
fn library(count: usize) -> Library {
    let game = |i: usize| Game {
        key: None,
        title: format!("Game {}", i + 1),
        console: Console::ALL[usize::from(i > 0 && i >= count / 2)],
        cover: None,
        last_played: (i == 0).then(|| SystemTime::now() - Duration::from_secs(3600)),
        picture: None,
        place: Place::OnDevice(None),
    };
    Library::new((0..count).map(game).collect())
}

struct Screen(Runtime<State>);

impl Screen {
    fn new(library: Library, window: (f32, f32)) -> Self {
        let mut screen =
            Screen(app(Source::Library(library)).headless_runtime(window, Env::default()));
        screen.wait();
        screen
    }

    /// Long enough for every animation to end.
    fn wait(&mut self) {
        for _ in 0..60 {
            self.0.frame(1.0 / 60.0);
        }
    }

    fn turn(&mut self, window: (f32, f32)) {
        self.0.set_viewport(window, 1.0);
        self.wait();
    }

    fn click(&mut self, key: &str) {
        self.0.click(key);
        self.wait();
    }

    fn press(&mut self, key: Key) {
        self.0.key(KeyEvent::from(key));
        self.wait();
    }

    fn scroll(&mut self, by: f32) {
        let (width, height) = self.0.viewport();
        self.0.wheel(width - 60.0, height - 60.0, by);
        self.wait();
    }

    fn shows(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }

    /// The key of a game, by its shelf and its rank there.
    fn cover(&self, shelf: usize, rank: usize) -> String {
        if self.0.viewport() == DESKTOP {
            format!("home/content/grid/{shelf}-{rank}")
        } else {
            format!("{}/line/{rank}", ["DS", "GBA"][shelf])
        }
    }

    /// x, y, width, height.
    fn place(&self, key: &str) -> [f32; 4] {
        let place = self.0.presented(key);
        place.unwrap_or_else(|| panic!("{key} is on the screen")).0
    }
}

#[test]
fn an_empty_library_offers_to_add_a_game() {
    for window in EVERY_WINDOW {
        let screen = Screen::new(library(0), window);
        assert!(screen.shows("add-first"), "in {window:?}");
        assert!(!screen.shows("card"), "in {window:?}");
    }
}

#[test]
fn a_library_of_one_game_shows_it_on_the_card_and_on_its_shelf() {
    for window in EVERY_WINDOW {
        let screen = Screen::new(library(1), window);
        assert!(screen.shows("resume"), "in {window:?}");
        assert!(!screen.shows("add-first"), "in {window:?}");
    }
    let screen = Screen::new(library(1), PORTRAIT);
    assert!(screen.shows("DS"));
    assert!(
        !screen.shows("GBA"),
        "a console without a game has no shelf"
    );
}

#[test]
fn a_library_of_200_games_only_builds_the_covers_near_the_screen() {
    for window in EVERY_WINDOW {
        let screen = Screen::new(library(200), window);
        assert!(screen.shows("resume"), "in {window:?}");
        let built = (0..100)
            .filter(|i| screen.shows(&screen.cover(0, *i)))
            .count();
        assert!(
            (1..60).contains(&built),
            "{built} covers of the first shelf in {window:?}"
        );
    }
}

#[test]
fn a_phone_on_its_side_has_the_card_beside_the_shelves_and_nothing_taller_than_the_screen() {
    let screen = Screen::new(library(200), LANDSCAPE);
    let [x, y, width, height] = screen.place("card");
    assert!(y >= 0.0 && y + height <= LANDSCAPE.1, "{y} + {height}");
    let [shelf_x, shelf_y, _, shelf_height] = screen.place("DS");
    assert!(shelf_x >= x + width);
    assert!(shelf_y + shelf_height <= LANDSCAPE.1);
}

#[test]
fn turning_the_phone_keeps_the_place_in_the_shelves() {
    let mut screen = Screen::new(library(200), LANDSCAPE);
    screen.scroll(-10_000.0);
    // Far along the second shelf.
    let [x, y, ..] = screen.place("GBA");
    screen.0.wheel_xy(x + 60.0, y + 100.0, -2240.0, 0.0);
    screen.wait();
    let before = (screen.place("GBA"), screen.place(&screen.cover(1, 21)));
    assert!((0.0..LANDSCAPE.0).contains(&before.1[0]), "{before:?}");

    screen.turn(PORTRAIT);
    let [_, y, _, height] = screen.place("GBA");
    assert!(
        y >= 0.0 && y + height <= PORTRAIT.1,
        "the shelf is there: {y}"
    );
    let [x, ..] = screen.place(&screen.cover(1, 21));
    assert!((0.0..PORTRAIT.0).contains(&x), "with the same games: {x}");

    screen.turn(LANDSCAPE);
    let after = (screen.place("GBA"), screen.place(&screen.cover(1, 21)));
    assert_eq!(after, before);
}

#[test]
fn turning_the_phone_at_the_top_stays_at_the_top() {
    let mut screen = Screen::new(library(200), LANDSCAPE);
    screen.turn(PORTRAIT);
    let expected = Screen::new(library(200), PORTRAIT).place("card");
    assert_eq!(screen.place("card"), expected);
}

#[test]
fn turning_the_phone_keeps_the_place_in_a_search() {
    let mut screen = Screen::new(library(200), PORTRAIT);
    screen.click("search");
    // Ten lines of three covers.
    screen.scroll(-1810.0);
    assert!(screen.shows("results/grid/33"));
    screen.turn(LANDSCAPE);
    let [_, y, ..] = screen.place("results/grid/33");
    assert!((-200.0..LANDSCAPE.1).contains(&y), "{y}");
}

#[test]
fn a_search_finds_a_game_and_escape_goes_back_to_the_same_place() {
    let mut screen = Screen::new(library(200), PORTRAIT);
    screen.scroll(-10_000.0);
    let before = screen.place("GBA");
    screen.press(Key::Text("/".into()));
    assert!(screen.shows("search-screen"));
    for letter in "me 150".chars() {
        screen.press(Key::Text(letter.to_string()));
    }
    assert!(screen.shows("results/grid/149"));
    assert!(!screen.shows("results/grid/0"));
    for letter in "zz".chars() {
        screen.press(Key::Text(letter.to_string()));
    }
    assert!(screen.shows("no-match"));
    screen.press(Key::Escape);
    assert!(!screen.shows("search-screen"));
    assert_eq!(screen.place("GBA"), before);
}

#[test]
fn a_wheel_reaches_the_last_game_of_a_wide_window() {
    let mut screen = Screen::new(library(200), DESKTOP);
    assert!(!screen.shows(&screen.cover(1, 99)));
    screen.scroll(-100_000.0);
    assert!(screen.shows(&screen.cover(1, 99)));
}

#[test]
fn the_keyboard_reaches_the_resume_button() {
    let mut screen = Screen::new(library(3), DESKTOP);
    for _ in 0..10 {
        screen.press(Key::Tab);
        if screen
            .0
            .presented_focus_key()
            .is_some_and(|key| key.ends_with("resume"))
        {
            screen.press(Key::Enter);
            assert!(screen.shows("notice"));
            return;
        }
    }
    panic!("ten times Tab, and not on Resume");
}

#[test]
fn a_notice_leaves_by_itself() {
    let mut screen = Screen::new(library(1), PORTRAIT);
    screen.click("saves");
    assert!(screen.shows("notice"));
    for _ in 0..3 {
        screen.wait();
    }
    assert!(!screen.shows("notice"));
}

#[test]
fn the_camera_of_the_phone_hides_nothing() {
    let mut screen = Screen::new(library(3), PORTRAIT);
    let [x, y, ..] = screen.place("app-name");
    screen.0.set_safe_area([40.0, 0.0, 0.0, 0.0]);
    screen.wait();
    let [x_after, y_after, ..] = screen.place("app-name");
    assert_eq!((x_after, y_after), (x, y + 40.0));
}

#[test]
fn five_presses_on_the_name_open_the_measure_and_escape_leaves_it() {
    let mut screen = Screen::new(library(3), PORTRAIT);
    for press in 1..=5 {
        assert!(!screen.shows("measure-screen"), "at press {press}");
        screen.0.click("app-name");
        screen.0.frame(0.2);
    }
    screen.wait();
    assert!(screen.shows("measure-screen"));
    screen.press(Key::Escape);
    assert!(!screen.shows("measure-screen"));
}
