//! The home screen, played without a window. What the games look like has its own tests.

use std::time::{Duration, SystemTime};

use cartouche_app::library::{Console, Game, Library, Place};
use cartouche_app::{Source, State, app};
use rune::{Env, Key, KeyEvent, Runtime, TouchPhase};

const PORTRAIT: (f32, f32) = (360.0, 800.0);
const LANDSCAPE: (f32, f32) = (800.0, 360.0);
const DESKTOP: (f32, f32) = (1280.0, 800.0);
const EVERY_WINDOW: [(f32, f32); 6] = [
    PORTRAIT,
    (360.0, 640.0),
    LANDSCAPE,
    (640.0, 360.0),
    DESKTOP,
    (1900.0, 1030.0),
];
/// What is always there, whatever the games.
const ALWAYS: [&str; 5] = ["resume", "saves", "all-games", "add", "change-keys"];

/// Of both consoles; the first was played an hour ago.
fn library(count: usize) -> Library {
    let game = |i: usize| Game {
        key: None,
        title: format!("Game {}", i + 1),
        console: Console::ALL[i % 2],
        cover: None,
        logo: None,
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
        self.0.wheel(width - 60.0, height * 0.7, by);
        self.wait();
    }

    fn shows(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }

    fn focus(&self) -> String {
        self.0.presented_focus_key().unwrap_or_default().to_string()
    }

    fn text(&self, key: &str) -> String {
        let all = self.0.elements().into_iter();
        let mut found = all.filter(|each| each.key.as_deref() == Some(key));
        let found = found.next().unwrap_or_else(|| panic!("no {key}"));
        found.text.or(found.label).unwrap_or_default()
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

/// The key of the card of a game on the home, by its rank. The last one played has none.
fn card(rank: usize) -> String {
    format!("card-{rank}")
}

/// The same of a game behind "All games", and among the ones that are found.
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

/// Whether the first is whole in the second.
fn is_in([x, y, width, height]: [f32; 4], within: [f32; 4]) -> bool {
    x >= within[0] - 0.01
        && y >= within[1] - 0.01
        && x + width <= within[0] + within[2] + 0.01
        && y + height <= within[1] + within[3] + 0.01
}

fn overlap(one: [f32; 4], other: [f32; 4]) -> bool {
    let along = |side: usize| {
        one[side] < other[side] + other[side + 2] - 0.01
            && other[side] < one[side] + one[side + 2] - 0.01
    };
    along(0) && along(1)
}

/// How many games are on the home, the large one included.
fn shown(count: usize, screen: &Screen) -> usize {
    1 + (1..count).filter(|i| screen.shows(&card(*i))).count()
}

#[test]
fn one_two_six_and_thirty_games_are_neither_cut_nor_covered() {
    for window in EVERY_WINDOW {
        for count in [1, 2, 3, 6, 7, 30] {
            let mut screen = Screen::new(library(count), window);
            let what = format!("{count} games in {window:?}");
            let whole = [0.0, 0.0, window.0, window.1];
            // At the opening, without a scroll.
            for key in ALWAYS {
                assert!(is_in(screen.place(key), whole), "{key}, {what}");
            }
            assert!(shown(count, &screen) >= count.min(11), "{what}");
            // The names of the buttons are written, not only said.
            for name in ["Continue", "Saves", "All games", "Add", "Keys"] {
                // On the narrowest one, the saves have their icon alone.
                if name == "Saves" && window == (640.0, 360.0) {
                    continue;
                }
                let mut all = screen.0.elements().into_iter();
                let written =
                    all.any(|each| each.text.as_deref() == Some(name) && is_in(each.rect, whole));
                assert!(written, "{name}, {what}");
            }
            let mut keys: Vec<_> = (1..count).map(card).collect();
            keys.retain(|key| screen.shows(key));
            let mut all = vec![screen.place("front")];
            all.extend(keys.iter().map(|key| screen.place(key)));
            for (i, one) in all.iter().enumerate() {
                assert!(one[0] >= 0.0 && one[0] + one[2] <= window.0, "{what}");
                assert!(one[2] >= 48.0 && one[3] >= 48.0, "{what}: {one:?}");
                for other in &all[i + 1..] {
                    assert!(!overlap(*one, *other), "{what}: {one:?} {other:?}");
                }
            }
            // The last one is seen whole at the end of the scroll, above what stays.
            screen.scroll(-100_000.0);
            if let Some(last) = keys.last() {
                let last = screen.place(last);
                assert!(is_in(last, whole), "{what}: {last:?}");
                for key in ["all-games", "add", "change-keys"] {
                    assert!(!overlap(last, screen.place(key)), "{key}, {what}");
                }
            }
        }
    }
}

#[test]
fn the_keyboard_and_the_gamepad_reach_every_card_and_every_button() {
    for window in EVERY_WINDOW {
        for count in [1, 2, 6, 30] {
            let mut screen = Screen::new(library(count), window);
            let what = format!("{count} games in {window:?}");
            let mut wanted: Vec<_> = ALWAYS.map(str::to_owned).into();
            wanted.extend((1..count).map(card).filter(|key| screen.shows(key)));
            screen.press(Key::Down);
            assert_eq!(screen.focus(), "resume", "{what}");
            // From each one that is reached, every way: a gamepad's directions are the same keys.
            let mut seen = vec![screen.focus()];
            let mut next = 0;
            while let Some(from) = seen.get(next).cloned() {
                next += 1;
                for way in [Key::Right, Key::Down, Key::Left, Key::Up] {
                    let key = from.clone();
                    screen.0.update(move |_, tx| tx.focus(key, true));
                    screen.0.frame(1.0 / 60.0);
                    screen.0.frame(1.0 / 60.0);
                    let whole = [0.0, 0.0, window.0, window.1];
                    // Put there by the test, and not by a key, it may be out of sight.
                    let was_seen = is_in(screen.place(&from), whole);
                    screen.press(way);
                    let on = screen.focus();
                    let place = screen.place(&on);
                    if !was_seen {
                        continue;
                    }
                    assert!(is_in(place, whole), "{on} is off: {place:?}, {what}");
                    if !seen.contains(&on) {
                        seen.push(on);
                    }
                }
            }
            for key in wanted {
                assert!(
                    seen.contains(&key),
                    "{key} is not reached, {what}: {seen:?}"
                );
            }
        }
    }
}

#[test]
fn playing_the_last_game_is_one_press_from_the_opening() {
    for window in EVERY_WINDOW {
        for count in [1, 30] {
            let mut screen = Screen::new(library(count), window);
            assert_eq!(screen.text("resume"), "Continue, Game 1");
            screen.press(Key::Enter);
            assert!(screen.shows("notice"), "{count} games in {window:?}");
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
        // Shorter where there is less room.
        let short = ["On your server, 8 MB", "Server, 8 MB"];
        assert!(short.contains(&line.as_str()), "{line}");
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
fn a_small_card_says_its_console_and_whether_its_game_is_here() {
    let mut games = library(5).games().to_vec();
    let elsewhere = |done, downloading| Place::Elsewhere {
        done,
        total: 8_000_000,
        downloading,
    };
    games[2].place = elsewhere(0, false);
    games[3].place = elsewhere(2_000_000, true);
    // As the library orders them.
    let (here, server) = (games[4].clone(), games[2].clone());
    let library = Library::new(games);
    let rank = |title: &str| {
        let mut games = library.games().iter();
        games.position(|game| game.title == title).unwrap()
    };
    for window in EVERY_WINDOW {
        let screen = Screen::new(library.clone(), window);
        assert_eq!(
            screen.text(&card(rank(&here.title))),
            "Game 5, Nintendo DS, Never played"
        );
        let key = card(rank(&server.title));
        assert_eq!(
            screen.text(&key),
            "Game 3, Nintendo DS, On your server, 8 MB"
        );
        assert_eq!(
            screen.text(&card(rank("Game 4"))),
            "Game 4, Game Boy Advance, Getting it, 25%"
        );
        // Seen, and not only said.
        let shows = |key: &str, what: &str| screen.shows(&format!("{key}/{what}"));
        for game in 1..5 {
            assert!(shows(&card(game), "console"), "{game} in {window:?}");
        }
        assert!(shows(&key, "elsewhere"), "in {window:?}");
        assert!(!shows(&card(rank("Game 5")), "elsewhere"));
        assert!(shows(&card(rank("Game 4")), "progress"));
    }
}

#[test]
fn a_small_card_is_pressed_with_a_finger_and_with_the_keyboard() {
    for window in EVERY_WINDOW {
        for count in [2, 6, 30] {
            let mut screen = Screen::new(library(count), window);
            screen.click(&card(1));
            assert!(screen.shows("game-screen"), "{count} games in {window:?}");
        }
    }
    let mut screen = Screen::new(library(6), DESKTOP);
    for _ in 0..12 {
        screen.press(Key::Tab);
        if screen.focus() == card(2) {
            break;
        }
    }
    screen.press(Key::Enter);
    assert!(screen.shows("game-screen"));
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
            for count in [1, 2, 30] {
                let mut screen = Screen::new(library(count), window);
                screen.click(key);
                assert!(screen.shows(opens), "{key} in {window:?}");
            }
        }
    }
}

#[test]
fn a_finger_scrolls_the_cards_and_presses_none() {
    for window in [PORTRAIT, LANDSCAPE] {
        let mut screen = Screen::new(library(30), window);
        let before = screen.place(&card(3));
        let x = window.0 * 0.8;
        screen.swipe((x, window.1 * 0.8), (x, window.1 * 0.4));
        assert!(screen.place(&card(3))[1] < before[1] - 60.0);
        assert!(!screen.shows("notice"));
    }
}

#[test]
fn turning_the_phone_and_back_shows_the_same_home() {
    let mut screen = Screen::new(library(30), PORTRAIT);
    let before = screen.place("resume");
    screen.turn(LANDSCAPE);
    let turned = Screen::new(library(30), LANDSCAPE);
    assert_eq!(screen.place("resume"), turned.place("resume"));
    assert_eq!(screen.place(&card(1)), turned.place(&card(1)));
    screen.turn(PORTRAIT);
    assert_eq!(screen.place("resume"), before);
}

#[test]
fn turning_the_phone_keeps_the_place_in_all_games() {
    let mut screen = Screen::new(library(200), PORTRAIT);
    screen.click("all-games");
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
    screen.scroll(-200.0);
    let before = screen.place(&card(3));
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
    assert_eq!(screen.place(&card(3)), before);
}

#[test]
fn every_game_is_behind_all_games_whatever_their_number() {
    for count in [1, 3, 30] {
        let mut screen = Screen::new(library(count), DESKTOP);
        screen.click("all-games");
        for i in 0..count {
            assert!(screen.shows(&result(i)), "{i} of {count}");
        }
        assert_ne!(screen.focus(), "search-field", "no keyboard over them");
        screen.click("close-search");
        assert!(screen.place("resume")[2] > 0.0);
    }
}

#[test]
fn one_game_alone_has_a_place_for_the_next_one() {
    for window in EVERY_WINDOW {
        let screen = Screen::new(library(1), window);
        let [_, _, width, height] = screen.place("add-card");
        assert!(width >= 48.0 && height >= 48.0, "in {window:?}");
        assert_eq!(screen.text("add-card"), "Add a game");
        assert!(!Screen::new(library(2), window).shows("add-card"));
    }
}

#[test]
fn the_camera_and_the_bars_of_the_phone_hide_nothing() {
    for (window, safe) in [
        (PORTRAIT, [40.0, 0.0, 48.0, 0.0]),
        (LANDSCAPE, [24.0, 0.0, 24.0, 48.0]),
        (LANDSCAPE, [0.0, 48.0, 24.0, 0.0]),
    ] {
        let mut screen = Screen::new(library(6), window);
        screen.0.set_safe_area(safe);
        screen.wait();
        let [top, right, bottom, left] = safe;
        let free = [left, top, window.0 - left - right, window.1 - top - bottom];
        for key in ALWAYS.into_iter().chain(["front"]) {
            assert!(is_in(screen.place(key), free), "{key} in {window:?}");
        }
        screen.click("all-games");
        assert!(screen.place("close-search")[1] >= top);
    }
}
