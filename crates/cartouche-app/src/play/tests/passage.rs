//! From the home to a game and back: what is seen of it, and that nothing waits for it.

use super::*;
use crate::passage::HomeSeen;

/// The top of its picture and the bottom are not of the same colour: it is never blank.
const GAME: (&str, &str) = ("Comet Drift.nds", "save=8\nscreen=ds");
const SHAPES: [(f32, f32); 3] = [PORTRAIT, LANDSCAPE, DESKTOP];

/// An image is a sixtieth of a second for the interface, whatever the machine takes to make it.
const FRAMES_PER_STEP: usize = 4;

/// What Android leaves to the app: the window, what covers it, and what is left of it on the screen.
struct Bars {
    window: (f32, f32),
    safe: [f32; 4],
    strip: f32,
}

/// With the bars, then without, as an emulator with a camera's hole gives them: upright, sideways
/// on Android 15, and before it, where the window grows into the camera's strip, on both sides.
const PHONES: [(Bars, Bars); 5] = {
    const fn bars(window: (f32, f32), safe: [f32; 4], strip: f32) -> Bars {
        Bars {
            window,
            safe,
            strip,
        }
    }
    let narrow = (752.0, 360.0);
    [
        (
            bars(PORTRAIT, [48.0, 0.0, 24.0, 0.0], 0.0),
            bars(PORTRAIT, [48.0, 0.0, 0.0, 0.0], 0.0),
        ),
        (
            bars(PORTRAIT, [24.0, 0.0, 48.0, 0.0], 0.0),
            bars(PORTRAIT, [0.0; 4], 0.0),
        ),
        (
            bars(LANDSCAPE, [24.0, 0.0, 24.0, 48.0], 0.0),
            bars(LANDSCAPE, [0.0, 0.0, 0.0, 48.0], 0.0),
        ),
        (
            bars(narrow, [24.0, 0.0, 24.0, 0.0], 48.0),
            bars(LANDSCAPE, [0.0, 0.0, 0.0, 48.0], 0.0),
        ),
        (
            bars(narrow, [24.0, 0.0, 24.0, 0.0], 0.0),
            bars(LANDSCAPE, [0.0, 48.0, 0.0, 0.0], 0.0),
        ),
    ]
};

/// Within a hundredth of a pixel.
fn is_at(one: [f32; 4], other: [f32; 4]) -> bool {
    one.iter().zip(other).all(|(a, b)| (a - b).abs() < 0.01)
}

impl Phone {
    /// On the home, with a game that was played and left.
    fn having_left(game: (&str, &str), window: (f32, f32)) -> Phone {
        let mut phone = Phone::with(game, window, window != DESKTOP, true);
        phone.until("the home", |phone| phone.shows("resume"));
        phone.settle();
        phone.click("resume");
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
        self.click("leave-game");
        self.frame();
    }

    pub(super) fn is_through(&self) -> bool {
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

    pub(super) fn has_picture(&self) -> bool {
        self.shows("passage-picture") || self.shows("passage-screen")
    }

    fn starts(&mut self) {
        self.click("resume");
        self.until("the picture moves", Phone::has_picture);
    }

    /// Android hides its bars, or shows them again: another safe area, and another window when it
    /// kept that one out of the camera's strip.
    fn has(&mut self, bars: &Bars) {
        self.screen
            .set_viewport(bars.window, super::scale_of(bars.window));
        self.screen.set_safe_area(bars.safe);
    }

    /// Until it is over, the places on the phone's screen of the game's name on the home while it is
    /// seen, and of the picture. `strip`: what is left of the window now.
    fn watched(&mut self, strip: f32) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
        let on_screen = |[x, y, width, height]: [f32; 4]| [x + strip, y, width, height];
        let (mut names, mut pictures) = (Vec::new(), Vec::new());
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            self.frame();
            if self.is_through() {
                return (names, pictures);
            }
            assert!(Instant::now() < limit, "it never ends\n{}", self.log());
            if self.home_seen() != Some(HomeSeen::Nothing) && self.sees_home() {
                names.push(on_screen(self.place("title")));
            }
            if self.has_picture() {
                pictures.push(on_screen(self.picture()));
            }
            std::thread::sleep(Duration::from_millis(16));
        }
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
        // Sideways its card is smaller than the screen of the game: it grows.
        let is_smaller = first[2] >= last[2];
        let is_one_way = |a: &f32, b: &f32| if is_smaller { a >= b } else { a <= b };
        assert!(sizes.is_sorted_by(is_one_way), "{sizes:?}");
        assert!(phone.is_through(), "in {window:?}");
        assert_ne!(first[2], last[2], "it moves in {window:?}: {sizes:?}");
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
    phone
        .screen
        .set_viewport(LANDSCAPE, super::scale_of(LANDSCAPE));
    phone.frame();
    phone.frame();
    assert!(phone.is_through());
    assert!(phone.shows("top-screen") && phone.shows("a"));
    let before = phone.frames();
    phone.play().unwrap().computed.start();
    phone.until("the game goes on", |phone| phone.frames() > before);
}

#[test]
fn the_bars_and_the_cameras_strip_going_away_do_not_end_it_nor_move_the_home() {
    for (case, (with, without)) in PHONES.iter().enumerate() {
        // While the game starts, at the first step, then in the middle.
        for images in [None, Some(0), Some(5 * FRAMES_PER_STEP)] {
            let mut phone = Phone::having_left(GAME, with.window);
            phone.has(with);
            phone.until("the home in this window", |phone| {
                phone.screen.state.looks.as_ref().unwrap().is_settled()
            });
            phone.settle();
            let mut name = phone.place("title");
            name[0] += with.strip;
            if let Some(images) = images {
                phone.starts();
                for _ in 0..images {
                    phone.frame();
                }
                assert!(!phone.is_through());
            } else {
                phone.click("resume");
            }
            let before = phone.has_picture().then(|| phone.picture());
            phone.has(without);
            let (names, pictures) = phone.watched(without.strip);
            let what = format!("phone {case}, after {images:?}");
            for place in names {
                assert!(is_at(place, name), "{what}: {place:?}, not {name:?}");
            }
            if let (Some([x, y, width, height]), Some(0)) = (before, images) {
                let first = [x + with.strip, y, width, height];
                assert!(is_at(pictures[0], first), "{what}: {:?}", pictures[0]);
            }
            let last = *pictures.last().expect("the picture moves");
            let game = phone.place("top-screen");
            assert!(is_at(last, game), "{what}: {last:?}, not {game:?}");
        }
    }
}

#[test]
fn the_bars_and_the_cameras_strip_coming_back_do_not_end_it_nor_move_the_home() {
    for (case, (with, without)) in PHONES.iter().enumerate() {
        let mut phone = Phone::having_left(GAME, with.window);
        phone.has(with);
        phone.until("the home in this window", |phone| {
            phone.screen.state.looks.as_ref().unwrap().is_settled()
        });
        phone.settle();
        let mut home = phone.place("title");
        home[0] += with.strip;
        phone.starts();
        phone.has(without);
        phone.until("the game is there", Phone::is_through);
        let game = phone.place("top-screen");
        phone.goes_home();
        phone.until("the game is over", |phone| phone.play().is_none());
        assert!(!phone.is_through(), "phone {case}");
        phone.has(with);
        let (names, pictures) = phone.watched(with.strip);
        // A slow machine is some steps further when the bars come back: the middle of the picture
        // still goes straight from the place of the game to the one of the home.
        let middle = |place: [f32; 4]| [0, 1].map(|side| place[side] + place[side + 2] / 2.0);
        let (from, to) = (middle(game), middle(*pictures.last().expect("it moves")));
        let way = [to[0] - from[0], to[1] - from[1]];
        for place in pictures {
            let at = middle(place);
            let aside = (at[0] - from[0]) * way[1] - (at[1] - from[1]) * way[0];
            let aside = aside.abs() / way[0].hypot(way[1]);
            // Each side is on a whole pixel.
            assert!(aside <= 1.5, "phone {case}: {place:?} is {aside} aside");
        }
        assert!(!names.is_empty(), "phone {case}: the home comes in steps");
        for place in names {
            assert!(is_at(place, home), "phone {case}: {place:?}, not {home:?}");
        }
        let mut place = phone.place("title");
        place[0] += with.strip;
        assert!(is_at(place, home), "phone {case}: {place:?}, not {home:?}");
    }
}

#[test]
fn a_phone_turned_as_the_bars_go_shows_the_end_at_once() {
    let [(upright, _), _, _, (narrow, wide), _] = &PHONES;
    let mut phone = Phone::having_left(GAME, PORTRAIT);
    phone.has(upright);
    phone.until("the home in this window", |phone| {
        phone.screen.state.looks.as_ref().unwrap().is_settled()
    });
    phone.settle();
    phone.starts();
    phone.has(wide);
    phone.frame();
    phone.frame();
    assert!(phone.is_through() && phone.shows("top-screen"));
    phone.until("the game shows", |phone| {
        phone.play().is_some_and(Play::has_come)
    });
    phone.goes_home();
    phone.until("the game is over", |phone| phone.play().is_none());
    assert!(!phone.is_through());
    // The home was upright when the game started: it is now as the phone is.
    phone.has(narrow);
    phone.until("the home comes in steps", |phone| {
        !phone.is_through() && phone.place("home-screen")[2] == narrow.window.0
    });
    phone.has(upright);
    phone.frame();
    phone.frame();
    assert!(phone.is_through() && phone.sees_home());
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
    phone.click("resume");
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
    phone.click("resume");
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
    phone.click("resume");
    phone.frame();
    assert_eq!(line(&phone), before);
    for _ in 0..30 {
        phone.frame();
    }
    assert!(phone.sees_home() && phone.play().is_some());
    assert_eq!(line(&phone).as_deref(), Some(crate::strings::STARTING));
    assert_eq!(phone.home_seen(), Some(HomeSeen::Whole));
    // The file is known, and nothing more is done: one notch of three.
    let deep = |phone: &Phone| phone.screen.state.large_logo.pose().map(|pose| pose.y);
    phone.until("the first notch", |phone| deep(phone) == Some(2));
    phone.settle();
    assert_eq!(deep(&phone), Some(2));
    let all = phone.screen.elements();
    let logo = all.iter().rfind(|each| each.key.as_deref() == Some("logo"));
    let [x, y, wide, high] = logo.expect("the logo").rect;
    let (middle, top) = phone.screen.state.passage.as_ref().unwrap().middle();
    assert!((x + wide / 2.0 - middle).abs() < 3.0 && (y + high / 2.0 - top).abs() < 3.0);
    drop(held);
    phone.until("then the same passage", Phone::has_picture);
    assert_eq!(deep(&phone), None, "never over a game that runs");
    phone.until("it is over", Phone::is_through);
    assert!(phone.shows("top-screen"));
}

#[test]
fn a_start_that_fails_says_so_over_the_home() {
    let mut phone = Phone::with(("Comet Drift.gba", "refuse"), PORTRAIT, true, true);
    phone.until("the home", |phone| phone.shows("resume"));
    phone.click("resume");
    phone.until("it says why", |phone| phone.shows("failed"));
    phone.settle();
    assert_eq!(phone.home_seen(), Some(HomeSeen::Whole));
    phone.click("back-to-games");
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
    phone.click("resume");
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

/// There is no picture of it yet to become the game, which comes out of what its page shows.
#[test]
fn a_game_never_played_comes_from_the_picture_of_its_page() {
    use crate::game_page::MAIN;
    for window in SHAPES {
        let mut phone = Phone::with(GAME, window, window != DESKTOP, true);
        phone.until("the home", |phone| phone.shows("resume"));
        phone.app.update(|state, _| {
            let game = state.library.as_ref().unwrap().games()[0].clone();
            let other = crate::library::Game {
                key: None,
                title: "Moss Harbour".into(),
                last_played: Some(std::time::SystemTime::now()),
                ..game.clone()
            };
            let all = vec![other.clone(), other, game];
            state.library = Some(std::rc::Rc::new(crate::library::Library::new(all)));
        });
        phone.settle();
        phone.click("card-2");
        phone.settle();
        assert!(phone.play().is_none() && phone.shows("game-screen"));
        let [x, y, width, height] = phone.place("game-look");
        phone.click(MAIN);
        let passage = phone.screen.state.passage.as_ref().expect("a passage");
        let (left, top) = passage.middle();
        let what = format!("{:?} in {window:?}", (left, top));
        assert!(left > x && left < x + width, "{what}");
        assert!(top > y && top < y + height, "{what}");
        phone.until("the game is there", Phone::is_through);
        assert!(phone.play().is_some_and(Play::has_come), "in {window:?}");
        assert!(!phone.has_picture() && !phone.sees_home());
    }
}
