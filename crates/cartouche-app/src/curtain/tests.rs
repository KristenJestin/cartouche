use rune::{Env, Runtime, ShaderStatus};

use super::*;
use crate::library::{Console, Game, Library, Place};
use crate::{Source, app};

const PORTRAIT: (f32, f32) = (360.0, 800.0);
const LANDSCAPE: (f32, f32) = (800.0, 360.0);
const EVERY_WINDOW: [(f32, f32); 3] = [PORTRAIT, LANDSCAPE, (1280.0, 800.0)];
const IMAGE: f64 = 1.0 / 60.0;

struct Shown(Runtime<State>);

impl Shown {
    /// The home, with a graphics card that is ready.
    fn new(count: usize, window: (f32, f32)) -> Shown {
        let mut shown = Shown::without_shader(count, window);
        shown.0.set_shader_status(&WAVE, ShaderStatus::Ready);
        shown.wait();
        shown
    }

    fn without_shader(count: usize, window: (f32, f32)) -> Shown {
        let game = |i: usize| Game {
            key: None,
            title: format!("Game {}", i + 1),
            console: Console::ALL[i % 2],
            cover: None,
            logo: None,
            last_played: None,
            picture: None,
            place: Place::OnDevice(None),
        };
        let source = Source::Library(Library::new((0..count).map(game).collect()));
        let mut shown = Shown(app(source).headless_runtime(window, Env::default()));
        shown.wait();
        shown
    }

    /// Long enough for everything to be over.
    fn wait(&mut self) {
        self.images(60);
    }

    /// Every card of the screen is drawn, which another thread does.
    fn has_its_looks(&mut self) {
        let is_settled = |shown: &Shown| {
            let looks = shown.0.state.looks.as_ref();
            looks.is_none_or(|looks| looks.is_settled())
        };
        while !is_settled(self) {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.images(1);
        }
    }

    fn images(&mut self, count: usize) {
        for _ in 0..count {
            self.0.frame(IMAGE);
        }
    }

    /// Presses it, up to the first image that follows.
    fn press(&mut self, key: &str) {
        self.0.click(key);
        // A short touch is seen first.
        while self.0.state.presses.has_to_act() {
            self.images(1);
        }
        self.images(1);
    }

    fn curtain(&self) -> &Curtain {
        self.0.state.curtain().expect("a curtain")
    }

    fn is_passing(&self) -> bool {
        self.0.state.curtain.is_some()
    }

    fn sees(&self, key: &str) -> bool {
        self.0
            .presented(key)
            .is_some_and(|(place, _)| place[2] > 0.0)
    }

    fn is_home(&self) -> bool {
        matches!(self.0.state.screen, Screen::Home)
    }

    fn place(&self, key: &str) -> [f32; 4] {
        self.0.presented(key).expect(key).0
    }
}

#[test]
fn the_wave_starts_from_the_button_in_the_colours_of_the_game() {
    for window in EVERY_WINDOW {
        for count in [1, 2, 30] {
            let mut shown = Shown::new(count, window);
            let door = "all-games";
            let place = shown.place(door);
            shown.press(door);
            let curtain = shown.curtain();
            assert_eq!(curtain.place.get(), place, "{count} in {window:?}");
            assert!(curtain.opens && curtain.gone < 0.1);
            let state = &shown.0.state;
            let game = &state.library.as_ref().unwrap().games()[0];
            assert_eq!(curtain.door.palette, state.palette_of(game));
            // The next screen is in place, over the one that goes away.
            assert!(!shown.is_home() && shown.sees("search-screen") && shown.sees("home-screen"));
            shown.wait();
            assert!(!shown.is_passing());
            assert!(shown.sees("search-screen") && !shown.sees("home-screen"));
        }
    }
}

#[test]
fn it_lasts_380_milliseconds() {
    let mut shown = Shown::new(2, PORTRAIT);
    for door in ["all-games", "close-search"] {
        shown.press(door);
        let mut images = 1;
        while shown.is_passing() {
            shown.images(1);
            images += 1;
        }
        let lasted = f64::from(images) * IMAGE;
        assert!((lasted - 0.38).abs() < 2.0 * IMAGE, "{lasted} from {door}");
    }
}

#[test]
fn going_back_is_the_same_backwards_to_the_same_button() {
    for (before, after) in [(PORTRAIT, PORTRAIT), (PORTRAIT, LANDSCAPE)] {
        let mut shown = Shown::new(2, before);
        shown.press("all-games");
        shown.wait();
        shown.0.set_viewport(after, 1.0);
        shown.wait();
        shown.press("close-search");
        assert!(shown.is_home() && !shown.curtain().opens);
        assert!(shown.curtain().gone > 0.9);
        shown.images(3);
        assert!(shown.sees("search-screen") && shown.sees("home-screen"));
        assert_eq!(shown.curtain().place.get(), shown.place("all-games"));
        let mut before = shown.curtain().gone;
        while shown.is_passing() {
            shown.images(1);
            let gone = shown.0.state.curtain.as_ref().map_or(0.0, |all| all.gone);
            assert!(gone < before);
            before = gone;
        }
        assert!(!shown.sees("search-screen") && shown.sees("home-screen"));
    }
}

#[test]
fn a_press_during_the_curtain_is_taken_by_the_screen_that_arrives() {
    let mut shown = Shown::new(2, PORTRAIT);
    let saves = shown.place("saves");
    shown.press("all-games");
    // Where the home has a button, which is still seen.
    let (x, y) = (saves[0] + saves[2] / 2.0, saves[1] + saves[3] / 2.0);
    shown.0.pointer_down(x, y);
    shown.0.pointer_up(x, y);
    shown.images(1);
    assert!(shown.is_passing() && shown.0.state.notice.is_none());
    // The field, which is not seen yet.
    shown.press("search-field");
    assert!(shown.is_passing());
    assert_eq!(shown.0.presented_focus_key(), Some("search-field"));
    shown.wait();
    shown.press("close-search");
    shown.press("saves");
    assert!(shown.is_passing() && shown.0.state.notice.is_some());
}

#[test]
fn going_back_during_it_turns_it_round_from_where_it_is() {
    let mut shown = Shown::new(2, PORTRAIT);
    shown.press("all-games");
    shown.images(9);
    let gone = shown.curtain().gone;
    assert!(gone > 0.3 && gone < 0.7);
    // Not by the buttons: a short touch of one is seen before it acts.
    shown.0.update(State::close);
    shown.images(1);
    let turned = shown.curtain();
    assert!(!turned.opens && (turned.gone - gone).abs() < 0.1);
    assert!(shown.is_home());
    // And once more.
    shown.images(3);
    let gone = shown.curtain().gone;
    shown.0.update(State::open_all);
    shown.images(1);
    let turned = shown.curtain();
    assert!(turned.opens && (turned.gone - gone).abs() < 0.1);
    shown.wait();
    assert!(!shown.is_passing() && !shown.is_home());
}

#[test]
fn with_reduced_motion_the_screen_changes_at_once() {
    let mut shown = Shown::new(2, PORTRAIT);
    shown.0.set_system_reduced_motion(true);
    shown.wait();
    changes_at_once(shown);
}

#[test]
fn without_a_card_that_draws_it_the_screen_changes_at_once() {
    changes_at_once(Shown::without_shader(2, PORTRAIT));
}

fn changes_at_once(mut shown: Shown) {
    shown.press("all-games");
    assert!(!shown.is_passing());
    assert!(shown.sees("search-screen") && !shown.sees("home-screen"));
    shown.press("close-search");
    assert!(!shown.is_passing());
    assert!(!shown.sees("search-screen") && shown.sees("home-screen"));
}

#[test]
fn a_window_that_changes_size_or_turns_ends_it_at_once() {
    for window in [LANDSCAPE, (400.0, 800.0)] {
        for goes_back in [false, true] {
            let mut shown = Shown::new(2, PORTRAIT);
            shown.press("all-games");
            if goes_back {
                shown.wait();
                shown.press("close-search");
            }
            shown.images(5);
            assert!(shown.is_passing());
            shown.0.set_viewport(window, 1.0);
            shown.images(1);
            assert!(shown.0.state.curtain().is_none());
            assert_eq!(shown.sees("home-screen"), goes_back);
            assert_eq!(shown.sees("search-screen"), !goes_back);
            shown.images(1);
            assert!(!shown.is_passing());
        }
    }
}

#[test]
fn between_two_images_the_view_is_not_built_again() {
    let mut shown = Shown::new(2, PORTRAIT);
    // Once before: a card that is drawn meanwhile changes the view when it comes.
    for door in ["all-games", "close-search"] {
        shown.press(door);
        shown.has_its_looks();
        shown.wait();
    }
    shown.press("all-games");
    // Until the button that was pressed is back in its place.
    shown.images(8);
    // The view says it again each time it is built.
    shown.0.state.is_still.set(true);
    let before = shown.curtain().wave.get();
    shown.images(5);
    assert!(shown.curtain().wave.get() > before);
    assert!(shown.0.state.is_still.get());
}

#[test]
fn images_that_come_late_do_not_cut_it_but_only_for_a_time() {
    // On the curtain itself: a runtime without a window divides a long image into short ones.
    let through = |images: &[f64]| {
        let mut shown = Shown::new(2, PORTRAIT);
        shown.press("all-games");
        let curtain = shown.0.state.curtain.as_mut().unwrap();
        let start = curtain.last;
        let goes_on = images.iter().map(|now| curtain.goes_on(start + now));
        goes_on.collect::<Vec<_>>()
    };
    // The graphics card prepares what it never drew.
    assert_eq!(through(&[0.25, 0.5]), [true, true]);
    // On a slow machine the wave still goes on at each image, and is not waited for.
    let slow: Vec<_> = (1..=9).map(|image| f64::from(image) * 0.1).collect();
    let slow = through(&slow);
    assert!(slow[7] && !slow[8], "{slow:?}");
    assert_eq!(through(&[2.0]), [false]);
}

#[test]
fn without_a_button_it_starts_from_the_middle() {
    let mut shown = Shown::new(0, PORTRAIT);
    shown.0.update(|state, tx| state.open_all(tx));
    shown.images(2);
    assert_eq!(shown.curtain().place.get(), [180.0, 400.0, 0.0, 0.0]);
    shown.wait();
    shown.press("close-search");
    shown.wait();
    assert!(!shown.is_passing() && shown.is_home());
}

#[test]
fn another_screen_during_it_ends_it() {
    let mut shown = Shown::new(2, PORTRAIT);
    shown.press("all-games");
    shown.images(3);
    shown.0.update(|state, tx| state.run_measure(tx));
    shown.images(2);
    assert!(matches!(shown.0.state.screen, Screen::Measure(_)));
    assert!(!shown.is_passing() && !shown.sees("home-screen") && !shown.sees("search-screen"));
}
