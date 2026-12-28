//! From the home to a game and back: what is seen of it, and that nothing waits for it.

use super::*;
use crate::passage::HomeSeen;

/// The top of its picture and the bottom are not of the same colour: it is never blank.
const GAME: (&str, &str) = ("Comet Drift.nds", "save=8\nscreen=ds");
const SHAPES: [(f32, f32); 3] = [PORTRAIT, LANDSCAPE, DESKTOP];

/// An image is a sixtieth of a second for the interface, whatever the machine takes to make it.
const FRAMES_PER_STEP: usize = 4;

impl Phone {
    /// On the home, with a game that was played and left.
    fn having_left(game: (&str, &str), window: (f32, f32)) -> Phone {
        let mut phone = Phone::with(game, window, window != DESKTOP, true);
        phone.until("the home", |phone| phone.shows("resume"));
        phone.settle();
        phone.screen.click("resume");
        phone.until("the game shows", |phone| {
            phone.play().is_some_and(Play::has_come) && phone.is_through()
        });
        phone.goes_home();
        phone.until("the home is there", |phone| {
            phone.play().is_none() && phone.is_through()
        });
        phone.until("its image too", |phone| {
            let looks = phone.screen.state.looks.as_ref().unwrap();
            looks.is_settled()
        });
        phone.settle();
        // When a game was last played is known to the second: it is not left twice in one.
        std::thread::sleep(Duration::from_millis(1001));
        phone
    }

    fn goes_home(&mut self) {
        self.screen.back_gesture(BackGestureEvent::Committed);
        self.settle();
        self.screen.click("leave-game");
        self.frame();
    }

    fn is_through(&self) -> bool {
        self.screen.state.passage.is_none()
    }

    fn home_seen(&self) -> Option<HomeSeen> {
        let passage = self.screen.state.passage.as_ref();
        passage.map(|passage| passage.home_seen())
    }

    /// It stays in the tree under a game, but takes no place.
    fn sees_home(&self) -> bool {
        self.shows("resume") && self.place("resume")[2] > 0.0
    }

    fn has_picture(&self) -> bool {
        self.shows("passage-picture") || self.shows("passage-screen")
    }

    fn starts(&mut self) {
        self.screen.click("resume");
        self.until("the picture moves", Phone::has_picture);
    }

    fn picture(&self) -> [f32; 4] {
        let key = ["passage-picture", "passage-screen"];
        let key = key.into_iter().find(|key| self.shows(key));
        self.place(key.expect("the picture is there"))
    }
}

#[test]
fn the_picture_of_the_home_goes_to_the_place_of_the_game_and_the_game_takes_over() {
    for window in SHAPES {
        let mut phone = Phone::having_left(GAME, window);
        phone.starts();
        assert_eq!(phone.home_seen(), Some(HomeSeen::Words), "{window:?}");
        assert!(phone.play().is_some(), "the game is there from the start");
        let first = phone.picture();
        let mut sizes = vec![first[2]];
        let mut last = first;
        while phone.has_picture() && sizes.len() < 600 {
            last = phone.picture();
            sizes.push(last[2]);
            phone.frame();
            std::thread::sleep(Duration::from_millis(16));
        }
        assert!(sizes.is_sorted_by(|a, b| a >= b), "{sizes:?}");
        assert!(phone.is_through(), "in {window:?}");
        assert!(first[2] > last[2], "it shrinks in {window:?}: {sizes:?}");
        assert_eq!(phone.place("top-screen"), last, "in {window:?}");
        assert!(!phone.shows("holes"), "in {window:?}");
        assert!(!phone.sees_home(), "in {window:?}");
    }
}

#[test]
fn a_key_pressed_at_the_first_step_reaches_the_game() {
    let mut phone = Phone::having_left(GAME, DESKTOP);
    phone.starts();
    phone.key(PhysicalKeyCode::KeyX, true);
    assert!(!phone.is_through());
    phone.holds(&[A]);
    drop(phone);

    let mut phone = Phone::having_left(GAME, PORTRAIT);
    phone.starts();
    assert!(!phone.shows("a"), "it is not seen yet");
    let fitted = phone.play().unwrap().placed.borrow().fitted.clone();
    let place = fitted.place(Part::Button(Button::A)).unwrap();
    phone.touch(1, TouchPhase::Started, place.centre());
    assert!(!phone.is_through());
    phone.holds(&[A]);
}

#[test]
fn the_screen_turned_in_the_middle_shows_the_end_at_once() {
    let mut phone = Phone::having_left(GAME, PORTRAIT);
    phone.starts();
    for _ in 0..5 * FRAMES_PER_STEP {
        phone.frame();
    }
    assert!(!phone.is_through());
    phone.screen.set_viewport(LANDSCAPE, 1.0);
    phone.frame();
    phone.frame();
    assert!(phone.is_through());
    assert!(phone.shows("top-screen") && phone.shows("a"));
    let before = phone.frames();
    phone.play().unwrap().computed.start();
    phone.until("the game goes on", |phone| phone.frames() > before);
}

#[test]
fn a_player_who_goes_back_in_the_middle_has_the_menu_at_once() {
    let mut phone = Phone::having_left(GAME, PORTRAIT);
    phone.starts();
    phone.screen.back_gesture(BackGestureEvent::Committed);
    phone.frame();
    phone.frame();
    assert!(phone.is_through() && phone.shows("sheet") && phone.shows("top-screen"));
}

#[test]
fn a_start_from_a_save_makes_the_home_go_away_where_the_picture_is() {
    let mut phone = Phone::having_left(GAME, PORTRAIT);
    // The game saved long after it was left, and the program was killed.
    let saves = std::fs::read_dir(phone.folder.path().join("data/saves")).unwrap();
    let save = saves.flatten().next().unwrap().path().join("game.sav");
    std::fs::write(&save, [7; 8]).unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    let file = std::fs::File::options().write(true).open(&save).unwrap();
    file.set_modified(later).unwrap();
    drop(file);
    phone.screen.click("resume");
    phone.until("the home goes away", |phone| {
        phone.shows("holes") && phone.shows("top-screen")
    });
    assert_eq!(phone.home_seen(), Some(HomeSeen::Whole));
    assert!(
        !phone.has_picture(),
        "no picture says it goes on from there"
    );
    phone.until("it is over", Phone::is_through);
    assert!(phone.shows("top-screen") && !phone.shows("holes"));
}

#[test]
fn a_game_without_a_picture_yet_starts_the_same_way() {
    let mut phone = Phone::with(GAME, PORTRAIT, true, true);
    phone.until("the home", |phone| phone.shows("resume"));
    phone.settle();
    phone.screen.click("resume");
    phone.until("the home goes away", |phone| phone.shows("holes"));
    assert!(!phone.has_picture());
    phone.until("it is over", Phone::is_through);
    assert!(phone.shows("top-screen"));
}

#[test]
fn a_slow_start_leaves_the_home_and_says_starting() {
    let mut phone = Phone::having_left(GAME, PORTRAIT);
    let folder = phone.folder.path().join("data/saves");
    let game = std::fs::read_dir(&folder).unwrap().flatten().next();
    // Something else still holds its saves: the game waits for them.
    let held = Timeline::open(&game.unwrap().path(), cartouche_emu::System::Ds).unwrap();
    let line = |phone: &Phone| {
        let mut all = phone.screen.elements().into_iter();
        let line = all.find(|each| each.key.as_deref() == Some("line"));
        line.and_then(|line| line.text)
    };
    let before = line(&phone);
    phone.screen.click("resume");
    phone.frame();
    assert_eq!(line(&phone), before);
    for _ in 0..30 {
        phone.frame();
    }
    assert!(phone.sees_home() && phone.play().is_some());
    assert_eq!(line(&phone).as_deref(), Some(crate::strings::STARTING));
    assert_eq!(phone.home_seen(), Some(HomeSeen::Whole));
    drop(held);
    phone.until("then the same passage", Phone::has_picture);
    phone.until("it is over", Phone::is_through);
    assert!(phone.shows("top-screen"));
}

#[test]
fn a_start_that_fails_says_so_over_the_home() {
    let mut phone = Phone::with(("Comet Drift.gba", "refuse"), PORTRAIT, true, true);
    phone.until("the home", |phone| phone.shows("resume"));
    phone.screen.click("resume");
    phone.until("it says why", |phone| phone.shows("failed"));
    phone.settle();
    assert_eq!(phone.home_seen(), Some(HomeSeen::Whole));
    phone.screen.click("back-to-games");
    phone.settle();
    assert!(phone.play().is_none() && phone.is_through() && phone.sees_home());
}

#[test]
fn a_game_that_is_left_becomes_the_picture_of_the_home() {
    for window in SHAPES {
        let mut phone = Phone::having_left(GAME, window);
        phone.starts();
        let home = phone.picture();
        phone.until("the game is there", Phone::is_through);
        let game = phone.place("top-screen");
        phone.goes_home();
        assert!(!phone.shows("veil"));
        assert_eq!(phone.picture(), game, "in {window:?}");
        let mut last = game;
        let limit = Instant::now() + Duration::from_secs(20);
        while !phone.is_through() && Instant::now() < limit {
            if phone.has_picture() {
                last = phone.picture();
            }
            phone.frame();
            // In real time: the image of the home is made again meanwhile.
            std::thread::sleep(Duration::from_millis(16));
        }
        assert!(phone.is_through(), "in {window:?}");
        assert_eq!(last, home, "in {window:?}");
        assert!(phone.play().is_none() && phone.sees_home());
        assert!(!phone.sounds());
    }
}

#[test]
fn the_home_takes_a_press_while_the_game_still_goes_away() {
    let mut phone = Phone::having_left(GAME, PORTRAIT);
    phone.starts();
    phone.until("the game is there", Phone::is_through);
    phone.goes_home();
    phone.until("the game is over", |phone| phone.play().is_none());
    assert!(!phone.is_through());
    phone.app.update(|state, tx| state.open_add(tx));
    phone.frame();
    phone.frame();
    assert!(phone.is_through() && !phone.has_picture());
}

#[test]
fn without_animations_it_is_a_plain_cut() {
    let mut phone = Phone::having_left(GAME, PORTRAIT);
    phone.screen.set_system_reduced_motion(true);
    phone.settle();
    phone.screen.click("resume");
    let mut has_moved = false;
    let limit = Instant::now() + Duration::from_secs(20);
    while !phone.shows("top-screen") && Instant::now() < limit {
        phone.frame();
        has_moved |= phone.has_picture() || phone.shows("holes");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(phone.shows("top-screen") && !has_moved);
    phone.goes_home();
    phone.until("the home", |phone| phone.play().is_none());
    assert!(phone.is_through());
}

#[test]
fn once_it_is_over_nothing_is_drawn_for_it_any_more() {
    let mut phone = Phone::having_left(GAME, PORTRAIT);
    phone.starts();
    phone.until("the game is there", Phone::is_through);
    for key in [
        "passage",
        "passage-seam",
        "passage-picture",
        "passage-screen",
        "holes",
    ] {
        assert!(!phone.shows(key), "{key}");
    }
    phone.screen.check_live_only(true);
    phone.settle();
    assert_eq!(phone.screen.live_only_warnings(), &[] as &[String]);
}
