//! The home screen, played without a window. What the games look like has its own tests.

use std::time::{Duration, SystemTime};

use cartouche_app::library::{Console, Game, Library, Place};
use cartouche_app::{Source, State, app};
use rune::{Env, Key, KeyEvent, Runtime, TouchPhase};

const PORTRAIT: (f32, f32) = (360.0, 800.0);
const LANDSCAPE: (f32, f32) = (800.0, 360.0);
const DESKTOP: (f32, f32) = (1280.0, 800.0);
const EVERY_WINDOW: [(f32, f32); 3] = [PORTRAIT, LANDSCAPE, DESKTOP];

/// Of both consoles; the first was played an hour ago.
fn library(count: usize) -> Library {
    let game = |i: usize| Game {
        key: None,
        title: format!("Game {}", i + 1),
        console: Console::ALL[i % 2],
        cover: None,
        last_played: (i == 0).then(|| SystemTime::now() - Duration::from_secs(3600)),
        picture: None,
        place: Place::OnDevice(None),
    };
    Library::new((0..count).map(game).collect())
}

/// One game that is on the server only.
fn on_server(done: u64, downloading: bool) -> Library {
    let mut game = library(1).games()[0].clone();
    game.last_played = None;
    game.place = Place::Elsewhere {
        done,
        total: 8_000_000,
        downloading,
    };
    Library::new(vec![game])
}

/// And its clock, in seconds.
struct Screen(Runtime<State>, f64);

impl Screen {
    fn new(library: Library, window: (f32, f32)) -> Self {
        let mut screen = Screen(
            app(Source::Library(library)).headless_runtime(window, Env::default()),
            0.0,
        );
        screen.wait();
        screen
    }

    /// Long enough for every animation to end.
    fn wait(&mut self) {
        for _ in 0..60 {
            self.0.frame(1.0 / 60.0);
            self.1 += 1.0 / 60.0;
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

    fn focus(&self) -> String {
        self.0.presented_focus_key().unwrap_or_default().to_string()
    }

    fn has(&self, button: &str) -> bool {
        self.0.find_by_role("button", button).is_ok()
    }

    fn text(&self, key: &str) -> String {
        let all = self.0.elements().into_iter();
        let mut found = all.filter(|each| each.key.as_deref() == Some(key));
        let found = found.next().unwrap_or_else(|| panic!("no {key}"));
        found.text.or(found.label).unwrap_or_default()
    }

    /// Which game is shown large, by its rank.
    fn page(&self) -> usize {
        let (width, _) = self.0.viewport();
        let shown = (0..9).find(|page| {
            let place = self.0.presented(&format!("page-{page}"));
            place.is_some_and(|place| place.0[0].abs() < 1.0 && place.0[2] == width)
        });
        shown.expect("a page is right on the window")
    }

    /// A finger that goes from one point to another in a sixth of a second.
    fn swipe(&mut self, from: (f32, f32), to: (f32, f32)) {
        let start = self.1;
        self.0.touch(1, TouchPhase::Started, from.0, from.1, start);
        for i in 1..=10 {
            let gone = i as f32 / 10.0;
            let at = (
                from.0 + (to.0 - from.0) * gone,
                from.1 + (to.1 - from.1) * gone,
            );
            self.1 += 1.0 / 60.0;
            self.0.touch(1, TouchPhase::Moved, at.0, at.1, self.1);
            self.0.frame(1.0 / 60.0);
        }
        self.0.touch(1, TouchPhase::Ended, to.0, to.1, self.1);
        self.wait();
        self.wait();
    }

    /// x, y, width, height.
    fn place(&self, key: &str) -> [f32; 4] {
        let place = self.0.presented(key);
        place.unwrap_or_else(|| panic!("{key} is on the screen")).0
    }
}

/// The key of a game in the grid of the home, by its rank.
fn tile(rank: usize) -> String {
    format!("home/content/grid/{rank}")
}

/// The same behind "All games", and among the ones that are found.
fn result(rank: usize) -> String {
    format!("results/grid/{rank}")
}

#[test]
fn an_empty_library_offers_to_add_a_game() {
    for window in EVERY_WINDOW {
        let screen = Screen::new(library(0), window);
        assert!(!screen.shows("resume"), "in {window:?}");
        let [x, y, width, height] = screen.place("add-first");
        assert!(x >= 0.0 && x + width <= window.0, "in {window:?}");
        assert!(y >= 0.0 && y + height <= window.1, "in {window:?}");
    }
}

#[test]
fn one_two_or_thirty_games_have_what_can_be_done_with_them_in_the_window() {
    for window in EVERY_WINDOW {
        for count in [1, 2, 6, 7, 30] {
            let screen = Screen::new(library(count), window);
            let what = format!("{count} games in {window:?}");
            assert_eq!(screen.shows("grid"), count >= 7, "{what}");
            for key in ["title", "resume", "saves", "add", "change-keys"] {
                let [x, y, width, height] = screen.place(key);
                assert!(
                    x >= 0.0 && x + width <= window.0,
                    "{key}, {what}: {x} {width}"
                );
                assert!(
                    y >= 0.0 && y + height <= window.1,
                    "{key}, {what}: {y} {height}"
                );
            }
            let to_all = if count >= 7 { "search" } else { "all-games" };
            assert!(screen.shows(to_all), "{what}");
        }
    }
}

#[test]
fn a_very_long_name_stays_in_the_window_and_above_the_buttons() {
    for window in EVERY_WINDOW {
        for count in [2, 30] {
            let mut games = library(count).games().to_vec();
            games[0].title = "The Extraordinarily Long Adventures of the Lighthouse \
                Keepers: Chapter Two, The Return"
                .into();
            let screen = Screen::new(Library::new(games), window);
            let [x, y, width, height] = screen.place("title");
            let what = format!("{count} games in {window:?}: {y} {height}");
            assert!(x + width <= window.0 && y >= 0.0, "{what}");
            assert!(y + height <= screen.place("resume")[1], "{what}");
        }
    }
}

#[test]
fn each_state_of_a_game_has_its_words_and_its_press() {
    let said = |library: Library, window| {
        let screen = Screen::new(library, window);
        let progress = screen.shows("progress");
        (screen.text("line"), screen.text("resume"), progress)
    };
    let mut never = library(1).games().to_vec();
    never[0].last_played = None;
    for window in EVERY_WINDOW {
        let (line, press, progress) = said(library(1), window);
        assert!(line.contains(':'), "the time it was left at: {line}");
        assert_eq!((press.as_str(), progress), ("Continue, Game 1", false));
        let (line, press, _) = said(Library::new(never.clone()), window);
        assert_eq!(
            (line.as_str(), press.as_str()),
            ("Never played", "Play, Game 1")
        );
        let (line, press, progress) = said(on_server(0, false), window);
        assert!(line.contains("8 MB"), "{line}");
        assert_eq!((press.as_str(), progress), ("Get this game, Game 1", false));
        let (line, press, progress) = said(on_server(2_000_000, true), window);
        assert!(line.contains("25%"), "{line}");
        assert_eq!((press.as_str(), progress), ("Stop, Game 1", true));
        let (line, press, progress) = said(on_server(2_000_000, false), window);
        assert!(line.contains("25%"), "{line}");
        assert_eq!((press.as_str(), progress), ("Get the rest, Game 1", true));
    }
}

#[test]
fn a_swipe_goes_to_the_next_game_and_one_back_to_the_first() {
    for window in [PORTRAIT, LANDSCAPE] {
        let mut screen = Screen::new(library(3), window);
        let (left, right, y) = (window.0 * 0.3, window.0 * 0.8, window.1 * 0.3);
        assert_eq!(screen.page(), 0);
        screen.swipe((right, y), (left, y));
        assert_eq!(screen.page(), 1);
        assert_eq!(screen.text("resume"), "Play, Game 2");
        screen.swipe((right, y), (left, y));
        // There is none after the last one.
        screen.swipe((right, y), (left, y));
        assert_eq!(screen.page(), 2);
        screen.swipe((left, y), (right, y));
        assert_eq!(screen.page(), 1);
    }
}

#[test]
fn a_swipe_that_starts_on_the_button_does_not_press_it() {
    let mut screen = Screen::new(library(3), PORTRAIT);
    let [x, y, width, height] = screen.place("resume");
    let y = y + height / 2.0;
    screen.swipe((x + width - 10.0, y), (x + 10.0, y));
    assert!(!screen.shows("notice"));
    assert_eq!(screen.page(), 1);
}

#[test]
fn what_shows_of_the_next_game_leads_to_it() {
    for window in EVERY_WINDOW {
        let mut screen = Screen::new(library(2), window);
        assert!(screen.has("Next game, Game 2"));
        let edge = (window.0 - 6.0, window.1 * 0.4);
        screen.swipe(edge, edge);
        assert_eq!(screen.page(), 1, "in {window:?}");
        assert!(!screen.has("Next game, Game 3"));
    }
}

#[test]
fn the_arrows_change_the_game_and_go_along_its_buttons() {
    for window in EVERY_WINDOW {
        let mut screen = Screen::new(library(3), window);
        screen.press(Key::Left);
        assert_eq!(screen.page(), 0);
        screen.press(Key::Right);
        assert_eq!(screen.page(), 1);
        screen.press(Key::Down);
        assert_eq!(screen.focus(), "resume");
        screen.press(Key::Down);
        assert_eq!(screen.focus(), "saves");
        // The focus follows to the button of the other game.
        screen.press(Key::Right);
        assert_eq!((screen.page(), screen.focus()), (2, "resume".into()));
        screen.press(Key::Right);
        assert_eq!(screen.page(), 2);
        screen.press(Key::Enter);
        assert!(screen.shows("notice"), "it was pressed");
    }
}

#[test]
fn every_key_that_a_computer_shows_does_what_it_says() {
    let text = |letter: &str| Key::Text(letter.into());
    for (key, opens) in [
        (Key::Enter, "notice"),
        (text("s"), "notice"),
        (text("g"), "search-screen"),
        (text("/"), "search-screen"),
        (text("k"), "keys-screen"),
    ] {
        for count in [1, 30] {
            let mut screen = Screen::new(library(count), DESKTOP);
            assert!(!screen.shows(opens));
            screen.press(key.clone());
            assert!(screen.shows(opens), "{key:?} with {count} games");
        }
    }
}

#[test]
fn every_button_of_the_home_does_what_it_says() {
    for window in EVERY_WINDOW {
        for (key, opens) in [
            ("resume", "notice"),
            ("saves", "notice"),
            ("all-games", "search-screen"),
            ("change-keys", "keys-screen"),
        ] {
            let mut screen = Screen::new(library(2), window);
            screen.click(key);
            assert!(screen.shows(opens), "{key} in {window:?}");
        }
    }
    let mut screen = Screen::new(library(3), DESKTOP);
    screen.click("next");
    assert_eq!(screen.page(), 1);
    screen.click("previous");
    assert_eq!(screen.page(), 0);
}

#[test]
fn turning_the_phone_keeps_the_game_that_is_shown() {
    let mut screen = Screen::new(library(5), PORTRAIT);
    screen.press(Key::Right);
    screen.press(Key::Right);
    for window in [LANDSCAPE, PORTRAIT] {
        screen.turn(window);
        assert_eq!(screen.page(), 2);
        assert_eq!(screen.text("resume"), "Play, Game 3");
    }
}

#[test]
fn a_library_of_200_games_only_builds_the_tiles_near_the_screen() {
    for window in EVERY_WINDOW {
        let screen = Screen::new(library(200), window);
        assert_eq!(screen.text("resume"), "Continue, Game 1");
        assert!(!screen.shows(&tile(0)), "the last one is above the others");
        let built = (1..200).filter(|i| screen.shows(&tile(*i))).count();
        assert!((1..60).contains(&built), "{built} tiles in {window:?}");
    }
}

#[test]
fn the_wheel_and_a_finger_reach_the_last_of_200_games() {
    for window in EVERY_WINDOW {
        let mut screen = Screen::new(library(200), window);
        assert!(!screen.shows(&tile(199)));
        screen.scroll(-100_000.0);
        let [_, y, _, height] = screen.place(&tile(199));
        assert!(y + height <= window.1, "in {window:?}");
    }
    let mut screen = Screen::new(library(200), PORTRAIT);
    screen.swipe((180.0, 700.0), (180.0, 200.0));
    assert!(screen.place("head")[1] < -400.0);
}

#[test]
fn a_tile_of_the_grid_is_pressed_with_a_finger_and_with_the_keyboard() {
    let mut screen = Screen::new(library(30), DESKTOP);
    screen.click(&tile(2));
    assert!(screen.shows("notice"));

    let mut screen = Screen::new(library(30), DESKTOP);
    for _ in 0..12 {
        screen.press(Key::Tab);
        if screen.focus() == "1" {
            break;
        }
    }
    screen.press(Key::Right);
    assert_eq!(screen.focus(), "2");
    screen.press(Key::Enter);
    assert!(screen.shows("notice"));
}

#[test]
fn turning_the_phone_keeps_the_place_in_the_grid() {
    let mut screen = Screen::new(library(200), LANDSCAPE);
    screen.scroll(-3000.0);
    let on_screen = |screen: &Screen, i: &usize| {
        let place = screen.0.presented(&tile(*i));
        place.is_some_and(|place| (0.0..200.0).contains(&place.0[1]))
    };
    let seen = (1..200).find(|i| on_screen(&screen, i)).expect("a tile");
    let before = screen.place(&tile(seen));
    screen.turn(PORTRAIT);
    let [_, y, ..] = screen.place(&tile(seen));
    assert!((-200.0..PORTRAIT.1).contains(&y), "{y}");
    screen.turn(LANDSCAPE);
    let after = screen.place(&tile(seen));
    assert!((after[1] - before[1]).abs() < 2.0, "{before:?} {after:?}");
}

#[test]
fn turning_the_phone_at_the_top_stays_at_the_top() {
    let mut screen = Screen::new(library(200), LANDSCAPE);
    screen.turn(PORTRAIT);
    let expected = Screen::new(library(200), PORTRAIT).place("title");
    assert_eq!(screen.place("title"), expected);
}

#[test]
fn turning_the_phone_keeps_the_place_in_a_search() {
    let mut screen = Screen::new(library(200), PORTRAIT);
    screen.click("search");
    screen.scroll(-1810.0);
    let seen = (0..200).find(|i| {
        let place = screen.0.presented(&result(*i));
        place.is_some_and(|place| place.0[1] > 200.0)
    });
    let seen = seen.expect("a tile");
    screen.turn(LANDSCAPE);
    let [_, y, ..] = screen.place(&result(seen));
    assert!((-200.0..LANDSCAPE.1).contains(&y), "{y}");
}

#[test]
fn a_search_finds_a_game_and_escape_goes_back_to_the_same_place() {
    let mut screen = Screen::new(library(200), PORTRAIT);
    screen.scroll(-3000.0);
    let before = screen.place("grid");
    screen.press(Key::Text("/".into()));
    assert!(screen.shows("search-screen"));
    for letter in "me 150".chars() {
        screen.press(Key::Text(letter.to_string()));
    }
    assert!(screen.shows(&result(149)));
    assert!(!screen.shows(&result(0)));
    for letter in "zz".chars() {
        screen.press(Key::Text(letter.to_string()));
    }
    assert!(screen.shows("no-match"));
    screen.press(Key::Escape);
    assert!(!screen.shows("search-screen"));
    assert_eq!(screen.place("grid"), before);
}

#[test]
fn a_few_games_are_all_together_behind_all_games() {
    let mut screen = Screen::new(library(3), PORTRAIT);
    screen.click("all-games");
    for i in 0..3 {
        assert!(screen.shows(&result(i)));
    }
    assert_ne!(screen.focus(), "search-field", "no keyboard over them");
    screen.click("close-search");
    assert_eq!(screen.page(), 0);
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
    // The image goes under it, and nothing that is pressed.
    screen.0.set_safe_area([40.0, 0.0, 48.0, 0.0]);
    screen.wait();
    assert_eq!(screen.place("page-0")[1], 0.0);
    let [_, y, _, height] = screen.place("all-games");
    assert!(y + height <= PORTRAIT.1 - 48.0);
    screen.click("all-games");
    assert!(screen.place("close-search")[1] >= 40.0);
}

#[test]
fn five_presses_on_the_name_open_the_measure_and_escape_leaves_it() {
    let mut screen = Screen::new(library(3), PORTRAIT);
    for press in 1..=5 {
        assert!(!screen.shows("measure-screen"), "at press {press}");
        screen.0.click("title");
        screen.0.frame(0.2);
    }
    screen.wait();
    assert!(screen.shows("measure-screen"));
    screen.press(Key::Escape);
    assert!(!screen.shows("measure-screen"));
}
