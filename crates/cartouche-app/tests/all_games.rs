//! All games: the grid behind the home, played without a window.

use std::time::{Duration, SystemTime};

use cartouche_app::library::{Console, Game, Library, Place};
use cartouche_app::{Source, State, app};
use rune::{Env, Key, KeyEvent, Runtime};

const PHONE: (f32, f32) = (360.0, 800.0);
/// At a scale of 1, where the words are the largest.
const WINDOWS: [(f32, f32); 4] = [PHONE, (800.0, 360.0), (640.0, 360.0), (1280.0, 800.0)];

/// Of both consoles, the even ones DS. Each was played an hour before the one after it in the list
/// given, so "Game n" is the n-th last played.
fn library(count: usize) -> Library {
    let game = |i: usize| Game {
        key: None,
        title: format!("Game {}", i + 1),
        console: Console::ALL[i % 2],
        cover: None,
        logo: None,
        last_played: Some(SystemTime::now() - Duration::from_secs(3600 * (i as u64 + 1))),
        picture: None,
        place: Place::OnDevice(None),
    };
    // Given the oldest first: the order is not theirs.
    Library::new((0..count).rev().map(game).collect())
}

struct Screen(Runtime<State>);

impl Screen {
    fn home(count: usize, window: (f32, f32)) -> Self {
        let source = Source::Library(library(count));
        let mut screen = Screen(app(source).headless_runtime(window, Env::default()));
        screen.wait();
        screen
    }

    fn all(count: usize, window: (f32, f32)) -> Self {
        let mut screen = Screen::home(count, window);
        screen.click("all-games");
        screen
    }

    /// Long enough for every animation to end.
    fn wait(&mut self) {
        for _ in 0..40 {
            self.0.frame(1.0 / 60.0);
        }
    }

    fn click(&mut self, key: &str) {
        self.0.click(key);
        self.wait();
    }

    fn press(&mut self, key: Key) {
        self.0.key(KeyEvent::from(key));
        self.wait();
    }

    fn types(&mut self, words: &str) {
        for letter in words.chars() {
            self.press(Key::Text(letter.to_string()));
        }
    }

    fn shows(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }

    /// What the element of this path says: among those of its name, the one inside what holds it.
    fn text(&self, path: &str) -> String {
        let (holder, key) = path.rsplit_once('/').unwrap_or(("", path));
        let within = (!holder.is_empty()).then(|| self.place(holder));
        let inside = |[x, y, ..]: [f32; 4]| {
            within.is_none_or(|[left, top, width, height]| {
                (left..left + width).contains(&x) && (top..top + height).contains(&y)
            })
        };
        let all = self.0.elements().into_iter();
        let mut found = all
            .filter(|each| each.key.as_deref() == Some(key) && inside(each.rect))
            .filter_map(|each| each.text.or(each.label));
        found.next().unwrap_or_else(|| panic!("no {path}"))
    }

    fn says(&self, words: &str) -> bool {
        let mut all = self.0.elements().into_iter();
        all.any(|each| each.text.as_deref() == Some(words))
    }

    fn place(&self, key: &str) -> [f32; 4] {
        let place = self.0.presented(key);
        place.unwrap_or_else(|| panic!("{key} is on the screen")).0
    }
}

fn card(rank: usize) -> String {
    format!("results/grid/{rank}")
}

const ADD: &str = "results/grid/add-card";

/// The names on the cards, as they are read: line after line.
fn names(screen: &Screen, count: usize) -> Vec<String> {
    let mut cards: Vec<_> = (0..count)
        .filter(|i| screen.shows(&card(*i)))
        .map(|i| {
            (
                screen.place(&card(i)),
                screen.text(&format!("{}/line", card(i))),
            )
        })
        .collect();
    cards.sort_by(|(a, _), (b, _)| (a[1], a[0]).partial_cmp(&(b[1], b[0])).unwrap());
    cards.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn the_cards_are_of_one_size_last_played_first_each_with_its_name_and_console() {
    for window in WINDOWS {
        for count in [1, 2, 6] {
            let screen = Screen::all(count, window);
            let what = format!("{count} games in {window:?}");
            let wanted: Vec<_> = (1..=count).map(|i| format!("Game {i}")).collect();
            assert_eq!(names(&screen, count), wanted, "{what}");
            let [.., width, height] = screen.place(&card(0));
            for i in 0..count {
                let [x, _, w, h] = screen.place(&card(i));
                assert_eq!((w, h), (width, height), "{what}");
                assert!(x >= 0.0 && x + w <= window.0, "{what}");
                assert!(screen.shows(&format!("{}/console", card(i))), "{what}");
            }
            let [x, _, w, h] = screen.place(ADD);
            assert_eq!((w, h), (width, height), "{what}");
            assert!(x >= 0.0 && x + w <= window.0, "{what}");
            assert_eq!(screen.text(ADD), "Add a game");
            for key in [
                "close-search",
                "search-field",
                "filter-all",
                "filter-ds",
                "filter-gba",
            ] {
                let [x, y, w, h] = screen.place(key);
                assert!(w >= 48.0 && h >= 47.9, "{key}, {what}: {w}x{h}");
                assert!(x >= 0.0 && x + w <= window.0 && y >= 0.0, "{key}, {what}");
            }
        }
    }
}

#[test]
fn the_filter_keeps_one_console_and_says_how_many_each_has() {
    for window in WINDOWS {
        let mut screen = Screen::all(5, window);
        for said in ["All 5", "DS 3", "GBA 2"] {
            assert!(screen.says(said), "{said} in {window:?}");
        }
        screen.click("filter-gba");
        assert_eq!(names(&screen, 5), ["Game 2", "Game 4"]);
        assert!(!screen.shows(ADD), "it is not a game of a console");
        screen.click("filter-ds");
        assert_eq!(names(&screen, 5), ["Game 1", "Game 3", "Game 5"]);
        screen.click("filter-all");
        assert_eq!(names(&screen, 5).len(), 5);
    }
}

#[test]
fn a_filter_that_would_show_nothing_says_so() {
    let mut screen = Screen::all(1, PHONE);
    assert!(screen.says("GBA 0"));
    screen.click("filter-gba");
    assert_eq!(screen.text("no-match"), "No GBA game");
}

#[test]
fn the_search_and_the_filter_work_together() {
    let mut screen = Screen::all(12, PHONE);
    screen.click("search-field");
    screen.types("me 1");
    assert_eq!(
        names(&screen, 12),
        ["Game 1", "Game 10", "Game 11", "Game 12"]
    );
    screen.click("filter-gba");
    assert_eq!(names(&screen, 12), ["Game 10", "Game 12"]);
    screen.click("search-field");
    screen.types("1");
    assert_eq!(screen.text("no-match"), "No GBA game called “me 11”");
    screen.click("clear-search");
    assert_eq!(
        names(&screen, 12).first().map(String::as_str),
        Some("Game 2")
    );
}

#[test]
fn all_games_opens_without_the_keyboard_of_a_phone_and_without_a_filter() {
    let mut screen = Screen::all(4, PHONE);
    assert_ne!(screen.0.presented_focus_key(), Some("search-field"));
    screen.click("filter-gba");
    screen.click("close-search");
    screen.click("all-games");
    assert_eq!(names(&screen, 4).len(), 4);
}

#[test]
fn a_card_is_pressed_with_a_finger_and_the_keyboard_reaches_every_one() {
    for window in WINDOWS {
        let mut screen = Screen::all(2, window);
        screen.click(&card(1));
        assert!(screen.shows("game-screen"), "{window:?}");
    }
    for window in WINDOWS {
        let mut screen = Screen::all(6, window);
        // Down from the head to the first card, then every way from each one reached: a gamepad's
        // directions are the same keys.
        screen.0.update(|_, tx| tx.focus("close-search", true));
        screen.wait();
        let focus = |screen: &Screen| screen.0.presented_focus_key().map(str::to_owned);
        let mut seen = vec![focus(&screen).expect("the way back")];
        let mut next = 0;
        while let Some(from) = seen.get(next).cloned() {
            next += 1;
            for way in [Key::Right, Key::Down, Key::Left, Key::Up] {
                let key = from.clone();
                screen.0.update(move |_, tx| tx.focus(key, true));
                screen.wait();
                screen.press(way);
                if let Some(on) = focus(&screen)
                    && !seen.contains(&on)
                {
                    seen.push(on);
                }
            }
        }
        let cards = ["0", "1", "2", "3", "4", "5", "add-card"];
        let head = [
            "close-search",
            "search-field",
            "filter-all",
            "filter-ds",
            "filter-gba",
        ];
        for key in cards.into_iter().chain(head) {
            assert!(
                seen.iter().any(|each| each == key),
                "{key} in {window:?}: {seen:?}"
            );
        }
    }
}

#[test]
fn of_two_hundred_games_only_those_near_the_screen_are_built() {
    let mut screen = Screen::all(200, PHONE);
    let built = |screen: &Screen| (0..200).filter(|i| screen.shows(&card(*i))).count();
    assert!(built(&screen) < 40, "{}", built(&screen));
    screen.0.wheel(200.0, 600.0, -100_000.0);
    screen.wait();
    assert!(screen.shows(&card(199)) && !screen.shows(&card(0)));
    assert!(screen.shows(ADD));
    assert!(built(&screen) < 40);
}
