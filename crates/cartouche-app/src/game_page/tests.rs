use std::time::Duration;

use rune::{Env, Runtime, ShaderStatus};

use super::*;
use crate::curtain::WAVE;
use crate::home::HOME;
use crate::library::{Console, Library};
use crate::{Source, app};

const PORTRAIT: (f32, f32) = (360.0, 800.0);
const LANDSCAPE: (f32, f32) = (800.0, 360.0);
const DESKTOP: (f32, f32) = (1280.0, 800.0);
/// With the pixels to a point of each.
const EVERY_WINDOW: [((f32, f32), f32); 6] = [
    (PORTRAIT, 3.0),
    ((360.0, 640.0), 2.0),
    (LANDSCAPE, 3.0),
    ((640.0, 360.0), 2.0),
    (DESKTOP, 1.0),
    ((1900.0, 1030.0), 1.25),
];

fn game(rank: usize) -> Game {
    Game {
        key: None,
        title: format!("Game {rank}"),
        console: Console::ALL[rank % 2],
        cover: None,
        logo: None,
        // The first ones are the last played.
        last_played: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - rank as u64)),
        picture: None,
        place: Place::OnDevice(None),
    }
}

struct Shown(Runtime<State>);

impl Shown {
    fn new(games: Vec<Game>, window: (f32, f32), scale: f32) -> Shown {
        let source = Source::Library(Library::new(games));
        let mut shown = Shown(app(source).headless_runtime(window, Env::new(false, scale)));
        shown.wait();
        shown
    }

    /// `count` games, of which the third has its page open.
    fn on_page(count: usize, window: (f32, f32), scale: f32) -> Shown {
        let mut shown = Shown::new((0..count).map(game).collect(), window, scale);
        shown.press("card-2");
        assert_eq!(shown.title(), "Game 2");
        shown
    }

    fn wait(&mut self) {
        for _ in 0..40 {
            self.0.frame(1.0 / 60.0);
        }
    }

    fn press(&mut self, key: &str) {
        self.0.click(key);
        self.wait();
    }

    fn key(&mut self, key: Typed) {
        self.0.key(KeyEvent::from(key));
        self.wait();
    }

    fn sees(&self, key: &str) -> bool {
        self.0
            .presented(key)
            .is_some_and(|(place, _)| place[2] > 0.0)
    }

    fn title(&self) -> &str {
        match &self.0.state.screen {
            Screen::Game(page) => &page.game.title,
            _ => "no page",
        }
    }

    fn focus(&self) -> &str {
        self.0.presented_focus_key().unwrap_or_default()
    }

    fn said(&self, key: &str) -> String {
        let mut all = self.0.elements().into_iter();
        let found = all.find(|each| each.key.as_deref() == Some(key));
        let found = found.unwrap_or_else(|| panic!("no {key}"));
        found.label.or(found.text).unwrap_or_default()
    }

    fn place(&self, key: &str) -> [f32; 4] {
        self.0.presented(key).expect(key).0
    }
}

#[test]
fn each_game_has_its_words_and_its_button() {
    let elsewhere = |done, downloading| Place::Elsewhere {
        done,
        total: 32 << 20,
        downloading,
    };
    let here = Place::OnDevice(None);
    let played = SystemTime::UNIX_EPOCH;
    let cases = [
        (here.clone(), Some(played), "1970", "Continue"),
        (here, None, "Never played", "Play"),
        (
            elsewhere(0, false),
            None,
            "On your server, 32 MB",
            "Get this game",
        ),
        (elsewhere(8 << 20, true), None, "Getting it, 25%", "Stop"),
        (elsewhere(8 << 20, false), None, "25% here", "Get the rest"),
    ];
    for (window, scale) in EVERY_WINDOW {
        for (place, last_played, line, action) in &cases {
            let shown = Game {
                place: place.clone(),
                last_played: *last_played,
                ..game(1)
            };
            let mut page = Shown::new(vec![shown.clone()], window, scale);
            page.0.update(move |state, tx| state.open_card(&shown, tx));
            page.wait();
            let what = format!("{line} in {window:?}");
            assert!(
                page.said("game-line").contains(line),
                "{what}: {}",
                page.said("game-line")
            );
            assert_eq!(page.said(MAIN), format!("{action}, Game 1"), "{what}");
            // What a page says does not leave it, and nothing is over anything else.
            let mut above = 0.0;
            for key in ["game-line", MAIN] {
                let [x, y, width, height] = page.place(key);
                assert!(x >= 0.0 && x + width <= window.0, "{what}: {key}");
                assert!(y >= above && y + height <= window.1, "{what}: {key}");
                above = y + height - 0.5;
            }
            // Nothing is said of saves the app does not know of.
            let is_here = matches!(place, Place::OnDevice(_));
            assert_eq!(
                page.sees("game-no-save"),
                is_here && last_played.is_none(),
                "{what}"
            );
        }
    }
}

#[test]
fn going_back_is_to_the_same_card_at_the_same_place() {
    for (window, scale) in [(PORTRAIT, 3.0), (LANDSCAPE, 3.0), (DESKTOP, 1.0)] {
        let mut shown = Shown::new((0..9).map(game).collect(), window, scale);
        shown
            .0
            .update(|_, tx| tx.scroll_to_instant(HOME, 0.0, 30.0));
        shown.wait();
        let before = shown.place("card-4");
        shown.press("card-4");
        assert_eq!(shown.title(), "Game 4");
        assert!(!shown.sees("home-screen"));
        shown.press(BACK);
        assert!(shown.sees("home-screen") && !shown.sees("game-screen"));
        assert_eq!(shown.place("card-4"), before, "{window:?}");
        assert_eq!(shown.focus(), "card-4");
    }
}

#[test]
fn from_all_the_games_going_back_is_to_all_the_games() {
    let mut shown = Shown::new((0..90).map(game).collect(), PORTRAIT, 3.0);
    shown.press("all-games");
    shown
        .0
        .update(|_, tx| tx.scroll_to_instant(RESULTS, 0.0, 700.0));
    shown.wait();
    let key = (0..90).map(|rank| format!("{RESULTS}/grid/{rank}"));
    let key = key
        .filter(|key| shown.sees(key))
        .find(|key| shown.place(key)[1] > 400.0)
        .expect("a game in the middle");
    let before = shown.place(&key);
    shown.0.set_shader_status(&WAVE, ShaderStatus::Ready);
    shown.wait();
    shown.press(&key);
    assert!(key.ends_with(&shown.title().replace("Game ", "/")), "{key}");
    assert!(!shown.sees("search-screen"));
    // Escape is Android's back too.
    shown.0.key(KeyEvent::from(Typed::Escape));
    shown.0.frame(1.0 / 60.0);
    shown.0.frame(1.0 / 60.0);
    let curtain = shown.0.state.curtain.as_ref().expect("a curtain");
    assert!(curtain.is_aimed, "at the card");
    shown.wait();
    assert!(shown.sees("search-screen") && !shown.sees("home-screen"));
    assert_eq!(shown.place(&key), before);
    assert!(key.ends_with(&format!("/{}", shown.focus())), "{key}");
    shown.press("close-search");
    assert!(shown.sees("home-screen"));
}

#[test]
fn going_back_is_to_the_games_as_they_were_filtered_and_scrolled() {
    for (window, scale) in [(PORTRAIT, 3.0), (LANDSCAPE, 3.0), (DESKTOP, 1.0)] {
        let mut shown = Shown::new((0..180).map(game).collect(), window, scale);
        shown.press("all-games");
        shown.press("filter-gba");
        let found = shown.0.state.found.clone();
        assert_eq!(found.len(), 90);
        // Again after it came back: what puts the grid back does not hold it there.
        for by in [-430.0, -290.0] {
            shown.0.wheel(window.0 / 2.0, window.1 - 60.0, by);
            shown.wait();
            let keys = found.iter().map(|rank| format!("{RESULTS}/grid/{rank}"));
            let key = keys
                .filter(|key| shown.sees(key))
                .find(|key| shown.place(key)[1] > window.1 * 0.4)
                .expect("a game in the middle");
            let before = shown.place(&key);
            shown.press(&key);
            assert!(!shown.sees("search-screen") && shown.sees("game-screen"));
            shown.press(BACK);
            assert!(shown.sees("search-screen") && !shown.sees("game-screen"));
            assert_eq!(shown.0.state.found, found);
            assert_eq!(shown.place(&key), before, "{by} in {window:?}");
            assert!(key.ends_with(&format!("/{}", shown.focus())), "{key}");
        }
    }
}

#[test]
fn the_games_stay_at_their_place_when_the_window_turns_over_a_page() {
    let mut shown = Shown::new((0..180).map(game).collect(), PORTRAIT, 3.0);
    shown.press("all-games");
    let to = |shown: &mut Shown, y| {
        shown
            .0
            .update(|_, tx| tx.scroll_to_instant(RESULTS, 0.0, y));
        shown.wait();
    };
    // One jump, after a page was closed, is where the player is.
    for y in [700.0, 1500.0] {
        to(&mut shown, y);
        let top = shown.place(RESULTS)[1];
        let mut keys = (0..180).map(|rank| format!("{RESULTS}/grid/{rank}"));
        let key = keys.find(|key| shown.sees(key) && shown.place(key)[1] >= top);
        let key = key.expect("a whole card");
        let before = shown.place(&key);
        shown.press(&key);
        assert!(shown.sees("game-screen"), "{key}");
        shown.0.set_viewport(LANDSCAPE, 3.0);
        shown.wait();
        shown.press(BACK);
        assert!(shown.sees(&key), "{y}");
        shown.0.set_viewport(PORTRAIT, 3.0);
        shown.wait();
        assert!(shown.sees(&key), "{y}");
        assert_eq!(shown.place(&key), before, "{y}");
    }
}

#[test]
fn the_curtain_opens_from_the_card_and_closes_on_it_in_the_colours_of_the_game() {
    let mut shown = Shown::new((0..5).map(game).collect(), PORTRAIT, 3.0);
    shown.0.set_shader_status(&WAVE, ShaderStatus::Ready);
    shown.wait();
    let palette = shown.0.state.palette_of(&game(2));
    let passes = |shown: &mut Shown, is_page: bool| {
        shown.0.frame(1.0 / 60.0);
        shown.0.frame(1.0 / 60.0);
        let curtain = shown.0.state.curtain.as_ref().expect("a curtain");
        assert_eq!(
            (&*curtain.door.key, curtain.door.palette),
            ("card-2", palette)
        );
        assert!(shown.sees("home-screen") && shown.sees("game-screen"));
        assert_eq!(shown.title() == "Game 2", is_page);
        shown.wait();
        assert!(shown.0.state.curtain.is_none());
        assert_eq!(
            (shown.sees("home-screen"), shown.sees("game-screen")),
            (!is_page, is_page)
        );
    };
    shown.0.update(|state, tx| state.open_card(&game(2), tx));
    passes(&mut shown, true);
    shown.0.update(State::close_page);
    passes(&mut shown, false);
}

#[test]
fn another_game_pressed_while_a_page_goes_away_has_its_own() {
    let mut shown = Shown::new((0..5).map(game).collect(), PORTRAIT, 3.0);
    shown.0.set_shader_status(&WAVE, ShaderStatus::Ready);
    shown.wait();
    shown.0.update(|state, tx| state.open_card(&game(2), tx));
    shown.wait();
    shown.0.update(State::close_page);
    shown.0.frame(1.0 / 60.0);
    assert!(shown.0.state.curtain.is_some());
    shown.0.update(|state, tx| state.open_card(&game(3), tx));
    shown.wait();
    assert_eq!(shown.title(), "Game 3");
}

#[test]
fn a_keyboard_reaches_what_the_page_has() {
    for (window, scale) in [(PORTRAIT, 3.0), (LANDSCAPE, 3.0), (DESKTOP, 1.0)] {
        let mut shown = Shown::on_page(5, window, scale);
        assert_eq!(shown.focus(), MAIN);
        shown.key(Typed::Up);
        assert_eq!(shown.focus(), BACK, "{window:?}");
        shown.key(Typed::Down);
        assert_eq!(shown.focus(), MAIN, "{window:?}");
        shown.key(Typed::Enter);
        // An invented game does not play.
        assert_eq!(shown.0.state.notice.as_deref(), Some(strings::NO_PLAY_YET));
    }
}

#[test]
fn a_page_whose_game_is_taken_away_closes() {
    let mut shown = Shown::on_page(5, PORTRAIT, 3.0);
    shown.0.update(|state, _| {
        let left = (0..5).filter(|rank| *rank != 2).map(game).collect();
        state.library = Some(std::rc::Rc::new(Library::new(left)));
    });
    shown.wait();
    assert!(shown.sees("home-screen") && !shown.sees("game-screen"));
}

#[test]
fn on_a_computer_the_hint_says_what_enter_does() {
    let mut shown = Shown::new((0..5).map(game).collect(), DESKTOP, 1.0);
    let says = |shown: &Shown, word: &str| {
        let all = shown.0.elements().into_iter();
        all.filter(|each| each.text.as_deref() == Some(word))
            .count()
    };
    assert_eq!(says(&shown, strings::OPEN), 0);
    shown.0.update(|_, tx| tx.focus("card-2", true));
    shown.wait();
    assert_eq!(says(&shown, strings::OPEN), 1);
}

/// Of each window and each console: the frame and the logo are in the drawing, and the button is
/// under them.
#[test]
fn the_picture_is_whole_and_nothing_is_over_the_button() {
    for (window, scale) in EVERY_WINDOW {
        let shown = Shown::on_page(5, window, scale);
        let state = &shown.0.state;
        let window = state.window().unwrap();
        let places = places(state, state.page().unwrap(), &window);
        let cut = places.cut;
        for [x, y, width, height] in [cut.picture, cut.sign] {
            assert!(
                x + width <= cut.width && y + height <= cut.height,
                "{cut:?}"
            );
        }
        let dot = state.brush(Palette::house()).grid.dot;
        let sign_end = places.at.1 + f32::from(cut.sign[1] + cut.sign[3]) * dot;
        assert!(
            places.line.y >= sign_end - dot,
            "{:?}",
            window.layout.window
        );
        assert!(places.main.y >= places.line.y + places.line.height);
    }
}

#[test]
fn what_a_gamepad_presses_is_what_is_on_the_page() {
    let mut shown = Shown::on_page(5, PORTRAIT, 3.0);
    // The console's X is what opens the saves on the home too.
    shown.0.update(|state, tx| {
        assert!(state.home_button(cartouche_core::layout::Button::X, tx));
    });
    shown.wait();
    assert!(shown.0.state.notice.is_some());
}
