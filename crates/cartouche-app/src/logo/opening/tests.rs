//! The opening, step by step, then over the home of an app that is opened.

use std::path::PathBuf;

use rune::{Env, Runtime};

use super::*;
use crate::library::{Console, Game, Library, Place};
use crate::logo::{BODY, BUTTON, CROSS, LABEL};
use crate::palette::Rgb;
use crate::play::{Folders, Machine};
use crate::sprites::OUTLINE;
use crate::{Source, app_that_opens};

/// Upright, sideways and in a window, with their scale.
const WINDOWS: [((f32, f32), f32); 4] = [
    ((360.0, 800.0), 3.0),
    ((411.0, 914.0), 2.625),
    ((800.0, 360.0), 3.0),
    ((1280.0, 800.0), 1.0),
];

/// All the steps, to a place on the home.
fn steps(window: (f32, f32), scale: f32, home: (At, Drawing)) -> Vec<Moment> {
    (0..STEPS)
        .map(|step| moment(step, Some(home), window, scale))
        .collect()
}

#[test]
fn the_first_image_is_the_one_of_the_system() {
    for (window, scale) in WINDOWS {
        let first = moment(
            0,
            Some(([20.0, 500.0, 37.0, 37.0], Drawing::Small)),
            window,
            scale,
        );
        let [x, y, wide, high] = first.at;
        // Android's 288 points, of which the drawing takes 56 dots out of 96, in the middle.
        assert_eq!((wide, high), (168.0, 168.0));
        assert_eq!(
            (x + wide / 2.0, y + high / 2.0),
            (window.0 / 2.0, window.1 / 2.0)
        );
        assert_eq!((first.pose.lids, first.pose.y, first.pose.slot), (0, 0, 0));
        assert_eq!(ground(&first, window, 3.0).2, [0x4a, 0x35, 0xc9, 255]);
    }
}

#[test]
fn the_system_shows_the_same_dots_at_the_same_place() {
    let drawable = "android/res/drawable/splash_logo.xml";
    let drawable = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(drawable);
    let is = std::fs::read_to_string(drawable).unwrap_or_default();
    let wanted = drawable_of(&moment(0, None, (360.0, 800.0), 3.0));
    if is.replace("\r\n", "\n") != wanted {
        let made = std::env::temp_dir().join("splash_logo.xml");
        std::fs::write(&made, wanted).unwrap();
        panic!("another drawing: put {} in its place", made.display());
    }
}

/// The dots of the first image as Android draws them: a path for each colour, a part for each run.
/// The dark one is under all the others: where a dot is not whole pixels, no violet shows between.
fn drawable_of(moment: &Moment) -> String {
    const SIDE: usize = 96;
    let side = moment.drawing.side();
    let rgba = paint(&moment.pose, moment.drawing, None);
    let dots = rgba.as_chunks::<4>().0;
    let around = (SIDE - side) / 2;
    let path = |is_in: &dyn Fn(Rgb) -> bool| {
        let mut path = String::new();
        for (line, dots) in dots.chunks(side).enumerate() {
            let mut from = around;
            let is_drawn =
                |[red, green, blue, seen]: [u8; 4]| seen > 0 && is_in([red, green, blue]);
            for run in dots.chunk_by(|one, other| is_drawn(*one) == is_drawn(*other)) {
                let (y, long) = (around + line, run.len());
                if is_drawn(run[0]) {
                    path += &format!("M{from} {y}h{long}v1h-{long}z");
                }
                from += long;
            }
        }
        path
    };
    let mut paths = String::new();
    for ink in [OUTLINE, BODY, LABEL, CROSS, BUTTON, HOLE] {
        let [red, green, blue] = ink;
        let path = path(&|dot| dot == ink || ink == OUTLINE);
        paths += &format!(
            "    <path android:fillColor=\"#{red:02x}{green:02x}{blue:02x}\"\n        android:pathData=\"{path}\" />\n"
        );
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <!-- Made from src/logo, where the app's first image comes from: see opening/tests.rs. -->\n\
         <vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n    \
         android:width=\"288dp\"\n    android:height=\"288dp\"\n    \
         android:viewportWidth=\"{SIDE}\"\n    android:viewportHeight=\"{SIDE}\">\n{paths}</vector>\n"
    )
}

#[test]
fn it_goes_straight_to_its_place_and_is_there_at_the_last_step() {
    for (window, scale) in WINDOWS {
        for home in [
            (
                [18.0, window.1 * 0.7, 28.0 * 4.0 / 3.0, 28.0 * 4.0 / 3.0],
                Drawing::Small,
            ),
            ([window.0 * 0.4, 60.0, 120.0, 120.0], Drawing::Large),
        ] {
            let all = steps(window, scale, home);
            let last = all[STEPS - 1];
            assert_eq!((last.at, last.drawing), home);
            assert_eq!((last.pose.y, last.pose.lids, last.ground), (0, 0, 0.0));
            let middle = |one: &Moment| {
                let [x, y, wide, high] = one.at;
                (x + wide / 2.0, y + high / 2.0)
            };
            let end = middle(&last);
            let left = |one: &Moment| {
                let at = middle(one);
                (at.0 - end.0).hypot(at.1 - end.1)
            };
            for two in all.windows(2) {
                assert!(left(&two[1]) <= left(&two[0]) + 1.0, "never back");
                assert!(two[1].at[2] <= two[0].at[2] + 1.0, "never larger");
                assert!(two[1].ground <= two[0].ground);
                assert!((two[1].pose.lids - two[0].pose.lids).abs() <= 1);
            }
        }
    }
    assert!(STEPS as f64 * motion::STEP <= 0.6);
}

#[test]
fn the_ground_of_the_icon_closes_on_the_logo() {
    let (window, scale) = WINDOWS[0];
    let home = ([18.0, 560.0, 37.0, 37.0], Drawing::Small);
    let mut before = usize::MAX;
    for one in steps(window, scale, home).iter().skip(1) {
        let (columns, _, dots) = ground(one, window, 3.0);
        let is_left = |dot: &[u8; 4]| dot[3] == 255;
        let dots = dots.as_chunks::<4>().0;
        let count = dots.iter().filter(|dot| is_left(dot)).count();
        assert!(count < before || count == 0);
        before = count;
        if count > 0 {
            let [x, y, wide, high] = one.at;
            let at = ((x + wide / 2.0) / 3.0) as usize;
            let line = ((y + high / 2.0) / 3.0) as usize;
            assert!(is_left(&dots[line * columns as usize + at]));
        }
    }
    assert_eq!(before, 0);
}

// Over the home.

fn game() -> Game {
    Game {
        key: None,
        title: "Comet Drift".into(),
        console: Console::Gba,
        cover: None,
        logo: None,
        last_played: None,
        picture: None,
        place: Place::OnDevice(None),
    }
}

struct Opened(Runtime<State>);

impl Opened {
    fn new(games: Vec<Game>, window: (f32, f32), is_reduced: bool) -> Opened {
        let nowhere = PathBuf::from("no-such-folder");
        let machine = Machine {
            folders: Folders {
                cores: nowhere.clone(),
                data: nowhere,
            },
            speakers: None,
            touch_buttons: true,
        };
        let source = Source::Library(Library::new(games));
        let app = app_that_opens(source, None, machine, None);
        let mut shown = Opened(app.headless_runtime(window, Env::new(false, 3.0)));
        shown.0.set_system_reduced_motion(is_reduced);
        shown.image();
        shown
    }

    fn image(&mut self) {
        self.0.frame(1.0 / 60.0);
    }

    fn opens(&self) -> bool {
        self.0.state.opening.is_some()
    }

    fn step(&self) -> Option<usize> {
        self.0.state.opening.as_ref().map(|opening| opening.step)
    }

    fn place(&self) -> At {
        self.0.state.opening.as_ref().unwrap().place.get()
    }

    /// Where the logo of the home is.
    fn home(&self) -> At {
        let all = self.0.elements();
        let is_it = |key: &str| key == "logo" || key.ends_with("/logo");
        let logo = all
            .iter()
            .find(|each| each.key.as_deref().is_some_and(is_it));
        logo.expect("the home has a logo").rect
    }
}

const PORTRAIT: (f32, f32) = (360.0, 800.0);
const LANDSCAPE: (f32, f32) = (800.0, 360.0);

#[test]
fn it_ends_where_the_logo_of_the_home_is() {
    for games in [vec![game()], Vec::new()] {
        for window in [PORTRAIT, LANDSCAPE] {
            let mut shown = Opened::new(games.clone(), window, false);
            assert_eq!(shown.place(), moment(0, None, window, 3.0).at);
            let (mut images, mut last) = (0, shown.place());
            while shown.opens() {
                last = shown.place();
                // It is never there twice.
                let state = &shown.0.state;
                assert_eq!(
                    (state.front_logo.pose(), state.large_logo.pose()),
                    (None, None)
                );
                shown.image();
                images += 1;
                assert!(images <= 36, "0.6 s at most");
            }
            let home = shown.home();
            let far = last
                .iter()
                .zip(home)
                .map(|(one, other)| (one - other).abs());
            assert!(far.fold(0.0, f32::max) < 0.01, "{last:?} {home:?}");
            let state = &shown.0.state;
            assert!(
                state
                    .front_logo
                    .pose()
                    .or(state.large_logo.pose())
                    .is_some()
            );
        }
    }
}

#[test]
fn only_its_end_builds_the_view_again() {
    let mut shown = Opened::new(Vec::new(), PORTRAIT, false);
    // The cards are drawn by another thread, and build the view when they come: not here.
    while shown.opens() || !(shown.0.state.looks.as_ref()).is_some_and(|looks| looks.is_settled()) {
        std::thread::sleep(std::time::Duration::from_millis(2));
        shown.image();
    }
    shown
        .0
        .update(|state, _| state.opening = Some(Opening::new()));
    while shown.step() == Some(0) {
        shown.image();
    }
    let builds = shown.0.present_view_commits();
    while shown.step().is_some_and(|step| step < STEPS - 1) {
        shown.image();
    }
    assert_eq!(shown.step(), Some(STEPS - 1));
    assert_eq!(shown.0.present_view_commits(), builds);
}

#[test]
fn a_press_during_the_opening_counts_and_ends_it() {
    let mut shown = Opened::new(vec![game()], PORTRAIT, false);
    while shown.step() < Some(1) {
        shown.image();
    }
    shown.0.click("all-games");
    shown.image();
    assert!(!shown.opens());
    for _ in 0..30 {
        shown.image();
    }
    assert!(matches!(shown.0.state.screen, Screen::Search));
    // Where there is nothing to press too.
    let mut shown = Opened::new(vec![game()], PORTRAIT, false);
    shown.0.pointer_down(355.0, 2.0);
    shown.0.pointer_up(355.0, 2.0);
    shown.image();
    assert!(!shown.opens());
}

#[test]
fn without_animations_the_home_is_there_at_once() {
    let mut shown = Opened::new(vec![game()], PORTRAIT, true);
    assert!(shown.0.find("opening").is_none());
    shown.image();
    assert!(!shown.opens());
}

#[test]
fn while_the_games_are_read_it_stays_as_the_system_showed_it() {
    let mut shown = Opened::new(vec![game()], PORTRAIT, false);
    let library = shown.0.state.library.take();
    for _ in 0..90 {
        shown.image();
    }
    assert_eq!(shown.step(), Some(0));
    shown.0.update(move |state, _| state.library = library);
    while shown.opens() {
        shown.image();
    }
}

#[test]
fn the_logo_is_whole_on_the_ground_of_the_icon() {
    let first = moment(0, None, PORTRAIT, 3.0);
    let rgba = paint(&first.pose, first.drawing, None);
    for ink in [BODY, BUTTON, HOLE] {
        assert!(rgba.as_chunks::<4>().0.iter().any(|dot| dot[..3] == ink));
    }
}
