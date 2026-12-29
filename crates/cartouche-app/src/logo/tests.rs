//! What it looks like at each moment, then what the app makes it say.

use std::path::{Path, PathBuf};

use rune::{Env, Pixels, Runtime, ShaderStatus};

use super::*;
use crate::curtain::WAVE;
use crate::home::{Screen, State};
use crate::library::{Console, Game, Library, Place};
use crate::palette::Palette;
use crate::theme::motion::{PATIENCE, STEP};
use crate::update::{self, Installer, Step, Updates};
use crate::{Source, app};

const EVERY: [Says; 11] = [
    Says::Nothing,
    Says::Partly,
    Says::Welcome,
    Says::Away,
    Says::Failed,
    Says::Coming,
    Says::Sending,
    Says::Receiving,
    Says::Looking,
    Says::Starting,
    Says::Building,
];

fn news(says: Says, part: f32) -> News {
    let has_part = matches!(
        says,
        Says::Partly | Says::Coming | Says::Failed | Says::Starting | Says::Building
    );
    News {
        says,
        part: has_part.then_some(part),
    }
}

/// The dots of the contacts that are full, from the small image.
fn dots_filled(logo: &Logo) -> usize {
    let image = paint(&logo.pose().unwrap(), Drawing::Small, None);
    let dots = image.as_chunks::<4>().0.iter().enumerate();
    dots.filter(|(at, dot)| at / CELL >= 18 && [HOLE, BUTTON].contains(&[dot[0], dot[1], dot[2]]))
        .count()
}

/// Follows this for so long, an image of the screen after the other. Returns the poses it had, each
/// with when it came.
fn follow(logo: &mut Logo, news: News, from: f64, long: f64) -> Vec<(f64, Pose)> {
    let mut seen: Vec<(f64, Pose)> = Vec::new();
    for image in 0..(long * 60.0) as u32 {
        let now = from + f64::from(image) / 60.0;
        logo.follow(news, now, Goes::Freely);
        if let Some(pose) = logo.pose()
            && seen.last().is_none_or(|(_, last)| *last != pose)
        {
            seen.push((now, pose));
        }
    }
    seen
}

#[test]
fn nothing_is_shown_before_400_milliseconds_of_waiting() {
    for says in [Says::Coming, Says::Sending, Says::Receiving] {
        let mut logo = Logo::new(Drawing::Small);
        logo.follow(News::of(Says::Nothing), 0.0, Goes::Freely);
        let rest = logo.pose();
        let seen = follow(&mut logo, news(says, 0.3), 1.0, PATIENCE - 0.01);
        assert_eq!(seen.len(), 1, "{says:?}");
        // A wait that ends before leaves no trace.
        assert_eq!(
            logo.follow(News::of(Says::Nothing), 1.4, Goes::Freely),
            None
        );
        assert_eq!(logo.pose(), rest);
        let seen = follow(&mut logo, news(says, 0.3), 2.0, 1.0);
        assert!(seen[1].0 >= 2.0 + PATIENCE - 0.001, "{says:?}");
    }
    let mut logo = Logo::new(Drawing::Large);
    let mut now = 0.0;
    for says in [Says::Looking, Says::Starting, Says::Rewinding] {
        let seen = follow(&mut logo, News::of(says), now, 1.0);
        assert!(seen[0].0 >= now + PATIENCE - 0.001, "{says:?}");
        now += 1.0;
    }
}

#[test]
fn the_contacts_never_say_more_than_what_came() {
    let mut logo = Logo::new(Drawing::Small);
    logo.follow(News::of(Says::Nothing), 0.0, Goes::Freely);
    // Four contacts of four lines of two dots.
    assert_eq!(dots_filled(&logo), 32);
    let mut now = 1.0;
    for percent in 0..=100 {
        for _ in 0..30 {
            now += 1.0 / 60.0;
            logo.follow(
                news(Says::Coming, percent as f32 / 100.0),
                now,
                Goes::Freely,
            );
        }
        assert_eq!(dots_filled(&logo), percent * 16 / 100 * 2, "{percent} %");
    }
    // The contacts of a download that was seen empty at once.
    let mut logo = Logo::new(Drawing::Small);
    logo.follow(news(Says::Coming, 0.5), 0.0, Goes::Freely);
    assert_eq!(dots_filled(&logo), 16);
}

#[test]
fn it_goes_from_one_pose_to_the_other_by_notches_fifteen_times_a_second_at_most() {
    for from in EVERY {
        for to in EVERY {
            if news(to, 0.7).is_only_late() {
                // It is gone meanwhile.
                continue;
            }
            let mut logo = Logo::new(Drawing::Small);
            let mut seen = follow(&mut logo, news(from, 0.4), 0.0, 1.0);
            seen.extend(follow(&mut logo, news(to, 0.7), 1.0, 2.0));
            seen.dedup_by_key(|(_, pose)| *pose);
            for two in seen.windows(2) {
                let ((before, one), (after, other)) = (two[0], two[1]);
                assert!(after - before > STEP - 0.002, "{from:?} {to:?}");
                assert!((one.y - other.y).abs() <= 2 && (one.slot - other.slot).abs() <= 2);
                assert!((one.lids - other.lids).abs() <= 1, "{from:?} {to:?}");
                assert!((one.look.0 - other.look.0).abs() <= 1);
            }
        }
    }
}

#[test]
fn once_it_stands_still_nothing_wakes_any_more() {
    for (says, still_after) in [
        (Says::Nothing, 0.5),
        (Says::Partly, 0.5),
        (Says::Away, 1.0),
        (Says::Failed, 1.0),
        (Says::Coming, 1.0),
        (Says::Starting, 1.0),
        (Says::Building, 1.0),
        (Says::Kept, 0.5),
        (Says::Welcome, 10.2),
    ] {
        let mut logo = Logo::new(Drawing::Large);
        follow(&mut logo, news(says, 0.3), 0.0, still_after);
        let next = logo.follow(news(says, 0.3), still_after, Goes::Freely);
        assert_eq!(next, None, "{says:?}");
    }
}

#[test]
fn after_ten_seconds_of_looking_it_only_blinks() {
    let mut logo = Logo::new(Drawing::Large);
    let looking = News::of(Says::Looking);
    let seen = follow(&mut logo, looking, 0.0, 10.0 + PATIENCE);
    assert!(seen.iter().any(|(_, pose)| pose.look.0 < 0));
    assert!(seen.iter().any(|(_, pose)| pose.look.0 > 0));
    let seen = follow(&mut logo, looking, 10.6, 10.0);
    assert!(seen.iter().all(|(_, pose)| pose.look == (0, 0)));
    assert!(seen.iter().any(|(_, pose)| pose.lids == 2));
    // Three images of a blink every three seconds, and it sleeps between them.
    assert!(seen.len() < 16, "{}", seen.len());
    let mut now = 20.6;
    let mut wakes = 0;
    while now < 30.0 {
        now = logo.follow(looking, now, Goes::Freely).unwrap();
        wakes += 1;
    }
    assert!(wakes < 16, "{wakes}");
}

#[test]
fn a_light_goes_the_way_the_saves_go() {
    let lit = |says| {
        let mut logo = Logo::new(Drawing::Small);
        let seen = follow(&mut logo, News::of(says), 0.0, PATIENCE + 11.0 * STEP);
        let at = |pose: &Pose| pose.inks.iter().position(|ink| *ink == Ink::Lit);
        seen.iter()
            .filter_map(|(_, pose)| at(pose))
            .collect::<Vec<_>>()
    };
    assert_eq!(lit(Says::Sending), [0, 1, 2, 3]);
    assert_eq!(lit(Says::Receiving), [3, 2, 1, 0]);
}

#[test]
fn a_slow_start_goes_down_a_notch_for_each_step_that_is_done() {
    let mut logo = Logo::new(Drawing::Large);
    let deep = [0, 1, 2, 3].map(|done| {
        let part = done as f32 / 3.0;
        let seen = follow(&mut logo, news(Says::Starting, part), f64::from(done), 1.0);
        let last = logo.pose().unwrap().y;
        assert!(seen.iter().all(|(_, pose)| pose.y <= last));
        last
    });
    assert_eq!(deep, [0, 2, 3, 5]);
    // Its contacts are all in the slot.
    let image = paint(&logo.pose().unwrap(), Drawing::Large, None);
    let foot = &image[40 * Drawing::Large.side() * 4..];
    assert!(foot.as_chunks::<4>().0.iter().all(|dot| dot[..3] != HOLE));
}

#[test]
fn a_new_version_is_built_from_its_foot_as_far_as_it_came() {
    let mut logo = Logo::new(Drawing::Small);
    logo.follow(News::of(Says::Nothing), 0.0, Goes::Freely);
    let missing = |logo: &Logo| {
        let image = paint(&logo.pose().unwrap(), Drawing::Small, None);
        let dots = image.as_chunks::<4>().0.iter();
        dots.filter(|dot| dot[..3] == SLOT).count()
    };
    let mut before = usize::MAX;
    for percent in 0..=100_u8 {
        let part = f32::from(percent) / 100.0;
        let from = 1.0 + f64::from(percent) * 2.0;
        follow(&mut logo, news(Says::Building, part), from, 1.0);
        let pose = logo.pose().unwrap();
        assert!(pose.build <= percent && pose.build + 1 >= percent);
        let missing = missing(&logo);
        assert!(
            missing <= before && (missing > 0 || percent > 90),
            "{percent}"
        );
        before = missing;
    }
    follow(&mut logo, news(Says::Building, 0.4), 300.0, 1.0);
    let seen = follow(&mut logo, news(Says::Failed, 0.4), 301.0, 1.0);
    assert!(seen[1..].iter().all(|(_, pose)| pose.is_tilted));
}

/// Two pictures of one colour each.
fn pictures() -> [Pixels; 2] {
    [[10, 20, 30, 255], [90, 80, 70, 255]].map(|ink| Pixels::from_rgba(24, 16, ink.repeat(24 * 16)))
}

fn count(logo: &Logo, ink: Rgb) -> usize {
    let image = paint(&logo.pose().unwrap(), logo.drawing, logo.pictures.as_ref());
    let dots = image.as_chunks::<4>().0.iter();
    dots.filter(|dot| dot[..3] == ink).count()
}

#[test]
fn going_back_rewinds_from_the_picture_of_now_to_the_other_one() {
    let [now, then] = pictures();
    let mut logo = Logo::new(Drawing::Large);
    logo.carries([&now, &then]);
    logo.follow(News::of(Says::Rewinding), 0.0, Goes::Freely);
    logo.carries([&now, &then]);
    let other = [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|image| {
        let at = PATIENCE + f64::from(image) * STEP;
        logo.follow(News::of(Says::Rewinding), at, Goes::Freely);
        assert!(count(&logo, [10, 20, 30]) > 0);
        count(&logo, [90, 80, 70])
    });
    assert_eq!(other[0], 0);
    // A light bar more or less goes over it.
    assert!(other.windows(2).all(|two| two[1] + 36 > two[0]));
    assert!(other[8] > 3 * other[2] && other[2] > 0, "{other:?}");
    // Without animations the one it goes to is there, and stays.
    let mut logo = Logo::new(Drawing::Large);
    logo.follow(News::of(Says::Rewinding), 0.0, Goes::Never);
    logo.carries([&now, &then]);
    logo.follow(News::of(Says::Rewinding), 1.0, Goes::Never);
    assert_eq!(count(&logo, [10, 20, 30]), 0);
    assert_eq!(
        logo.follow(News::of(Says::Rewinding), 2.0, Goes::Never),
        None
    );
    // Without a picture its eyes stay, and a light goes back.
    let mut logo = Logo::new(Drawing::Large);
    let seen = follow(&mut logo, News::of(Says::Rewinding), 0.0, 1.0);
    assert!(seen.iter().all(|(_, pose)| pose.face == Face::Eyes));
    assert!(seen.len() > 3);
}

#[test]
fn a_moment_that_is_kept_is_a_flash_then_its_picture() {
    let [_, then] = pictures();
    let mut logo = Logo::new(Drawing::Small);
    logo.carries([&then, &then]);
    let seen = follow(&mut logo, News::of(Says::Kept), 0.0, 1.0);
    let faces: Vec<_> = seen.iter().map(|(_, pose)| pose.face).collect();
    assert_eq!(faces, [Face::Flash, Face::Picture]);
    // The corners of the label are left out.
    assert_eq!(count(&logo, [90, 80, 70]), 18 * 8 - 4);
    let mut logo = Logo::new(Drawing::Small);
    logo.carries([&then, &then]);
    logo.follow(News::of(Says::Kept), 0.0, Goes::Never);
    assert_eq!(logo.pose().unwrap().face, Face::Picture);
}

#[test]
fn trying_again_blows_on_the_contacts_then_says_what_is_true() {
    let mut logo = Logo::new(Drawing::Small);
    follow(&mut logo, news(Says::Failed, 0.3), 0.0, 1.0);
    assert!(logo.pose().unwrap().is_tilted);
    logo.blow(1.0);
    let seen = follow(&mut logo, news(Says::Coming, 0.3), 1.0, 1.0);
    assert!(seen.iter().any(|(_, pose)| pose.puff > 0));
    assert!(
        seen.iter()
            .filter(|(at, _)| *at > 1.6)
            .all(|(_, pose)| pose.puff == 0)
    );
    let last = logo.pose().unwrap();
    assert_eq!((last.y, last.slot, last.is_tilted), (0, 0, false));
}

#[test]
fn without_animations_each_moment_has_a_still_pose_of_its_own() {
    let mut poses: Vec<Pose> = Vec::new();
    for says in EVERY {
        let mut logo = Logo::new(Drawing::Small);
        logo.follow(news(says, 0.3), 0.0, Goes::Never);
        logo.blow(0.5);
        for image in 0..600 {
            let now = 1.0 + f64::from(image) / 60.0;
            assert_eq!(logo.follow(news(says, 0.3), now, Goes::Never), None);
        }
        let pose = logo.pose().unwrap();
        assert!(!poses.contains(&pose), "{says:?}");
        poses.push(pose);
    }
}

#[test]
fn each_drawing_is_whole_and_has_a_dark_line_around() {
    for drawing in [Drawing::Small, Drawing::Large] {
        let fine = drawing.fine() as usize;
        for says in EVERY {
            let recipe = news(says, 0.3).recipe();
            for image in 0..60 {
                let drawn = paint(&recipe.pose(image, 0.3), drawing, None);
                assert_eq!(drawn.len(), drawing.side() * drawing.side() * 4);
                let dots = drawn.as_chunks::<4>().0;
                let count = |ink: Rgb| dots.iter().filter(|dot| dot[..3] == ink).count();
                let least = if says == Says::Building { 30 } else { 150 };
                assert!(count(BODY) > least * fine * fine, "{says:?}");
                assert!(count(CROSS) > 0 && count(BUTTON) > 0, "{says:?}");
                for (at, dot) in dots.iter().enumerate() {
                    // To the right of a dot of the body there is always something.
                    let is_end = at % drawing.side() == drawing.side() - 1;
                    if dot[..3] == BODY && !is_end {
                        assert_eq!(dots[at + 1][3], 255, "{says:?}");
                    }
                }
            }
        }
    }
}

// What the app makes it say.

const PORTRAIT: (f32, f32) = (360.0, 800.0);

fn game(place: Place) -> Game {
    Game {
        key: None,
        title: "Comet Drift".into(),
        console: Console::Gba,
        cover: None,
        logo: None,
        last_played: None,
        picture: None,
        place,
    }
}

fn coming(done: u64) -> Place {
    Place::Elsewhere {
        done,
        total: 100,
        downloading: true,
    }
}

struct Shown(Runtime<State>);

impl Shown {
    fn new(games: Vec<Game>, is_reduced: bool) -> Shown {
        let source = Source::Library(Library::new(games));
        let mut shown = Shown(app(source).headless_runtime(PORTRAIT, Env::default()));
        shown.0.set_system_reduced_motion(is_reduced);
        shown.0.set_shader_status(&WAVE, ShaderStatus::Ready);
        shown.images(2);
        shown
    }

    fn images(&mut self, count: usize) {
        for _ in 0..count {
            self.0.frame(1.0 / 60.0);
        }
    }

    /// Nothing else changes any more, for the cards are drawn by another thread.
    fn rests(&mut self) {
        while !(self.0.state.looks.as_ref()).is_some_and(|looks| looks.is_settled()) {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.images(1);
        }
        self.images(2);
    }

    fn becomes(&mut self, game: Game) {
        let library = std::rc::Rc::new(Library::new(vec![game]));
        self.0.update(move |state, _| state.library = Some(library));
    }

    fn front(&self) -> Pose {
        self.0.state.front_logo.pose().expect("a logo")
    }

    fn logos(&self) -> usize {
        let all = self.0.elements().into_iter();
        all.filter(|each| {
            let key = each.key.as_deref().unwrap_or_default();
            key.ends_with("logo")
        })
        .count()
    }
}

#[test]
fn the_view_is_not_built_again_while_it_moves() {
    let mut shown = Shown::new(Vec::new(), false);
    shown.rests();
    let before = shown.0.state.large_logo.pose();
    let builds = shown.0.present_view_commits();
    let mut poses = 0;
    let mut last = before;
    for _ in 0..150 {
        shown.images(1);
        let pose = shown.0.state.large_logo.pose();
        poses += usize::from(pose != last);
        last = pose;
    }
    assert!(poses >= 2, "{poses}");
    assert_eq!(shown.0.present_view_commits(), builds);
}

#[test]
fn a_home_at_rest_asks_for_no_image() {
    let mut shown = Shown::new(vec![game(Place::OnDevice(None))], false);
    shown.rests();
    shown.images(60);
    assert_eq!(shown.logos(), 1);
    assert_eq!(shown.0.next_wake(), None);
}

#[test]
fn with_no_game_it_looks_at_the_button_and_is_gone_with_the_first_one() {
    let mut shown = Shown::new(Vec::new(), false);
    shown.images(80);
    let pose = shown.0.state.large_logo.pose().unwrap();
    assert_eq!(pose.look, (-1, 1));
    assert_eq!(shown.logos(), 1);
    shown.becomes(game(Place::OnDevice(None)));
    shown.images(2);
    assert_eq!(shown.0.state.large_logo.pose(), None);
    assert_eq!(shown.logos(), 1);
}

#[test]
fn a_game_that_comes_fills_the_contacts_on_the_home_and_on_its_page() {
    let mut shown = Shown::new(vec![game(Place::OnDevice(None)), game(coming(50))], false);
    // Never on a small card.
    assert_eq!(shown.logos(), 1);
    assert_eq!(shown.front().contacts, [FULL; 4]);
    shown.becomes(game(coming(50)));
    shown.images(40);
    assert_eq!(shown.front().contacts, [FULL, FULL, 0, 0]);
    let of = game(coming(50));
    shown.0.update(move |state, tx| state.open_card(&of, tx));
    shown.images(1);
    let Screen::Game(page) = &shown.0.state.screen else {
        panic!("no page");
    };
    assert_eq!(page.logo.pose().unwrap().contacts, [FULL, FULL, 0, 0]);
}

struct Nobody;

impl Installer for Nobody {
    fn install(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn an_update_that_comes_builds_a_new_cartridge_where_its_icon_was() {
    let nowhere = PathBuf::from("no-such-folder");
    let place = update::Place {
        memory: nowhere.join("updates.json"),
        download: nowhere.join("update"),
    };
    let (installed, next) = ("0.1.0".parse().unwrap(), "0.2.0".parse().unwrap());
    let updates = Updates::new(installed, "http://127.0.0.1:9", place, Nobody);
    let mut shown = Shown::new(vec![game(coming(0))], false);
    let ours = updates.clone();
    shown.0.update(move |state, _| state.updates = Some(ours));
    let built = |shown: &Shown| shown.0.state.update_logo.pose().map(|pose| pose.build);
    updates.set_step(Step::Offered(next));
    shown.images(40);
    assert_eq!((shown.logos(), built(&shown)), (1, None));

    updates.set_step(Step::Downloading(next, 10));
    // Less than 400 milliseconds.
    shown.images(20);
    assert_eq!((shown.logos(), built(&shown)), (1, None));
    shown.images(20);
    assert_eq!((shown.logos(), built(&shown)), (2, Some(10)));
    // The other one waits, whatever comes of its game.
    shown.becomes(game(coming(100)));
    let front = shown.front();
    for percent in 11..=100 {
        updates.set_step(Step::Downloading(next, percent));
        for _ in 0..5 {
            shown.images(1);
            assert!(built(&shown).unwrap() <= percent);
        }
    }
    assert_eq!((shown.front(), built(&shown)), (front, Some(100)));
    updates.set_step(Step::Installing(next));
    shown.images(20);
    assert_eq!(shown.front().contacts, [FULL; 4]);
    assert_eq!((shown.logos(), built(&shown)), (2, Some(100)));

    updates.set_step(Step::Failed(next));
    shown.images(20);
    assert!(shown.0.state.update_logo.pose().unwrap().is_tilted);
    updates.set_step(Step::UpToDate);
    shown.images(2);
    assert_eq!((shown.logos(), built(&shown)), (1, None));
}

#[test]
fn during_a_curtain_it_stands_still() {
    let mut shown = Shown::new(vec![game(coming(0))], false);
    shown.images(40);
    let of = game(coming(0));
    shown.0.update(move |state, tx| state.open_card(&of, tx));
    shown.images(1);
    shown.becomes(game(coming(100)));
    let mut images = 0;
    while shown.0.state.curtain.is_some() {
        let Screen::Game(page) = &shown.0.state.screen else {
            panic!("no page");
        };
        assert_eq!(page.logo.pose().unwrap().contacts, [0; 4]);
        assert_eq!(shown.front().contacts, [0; 4]);
        shown.images(1);
        images += 1;
    }
    assert!(images > 5);
    shown.images(10);
    let Screen::Game(page) = &shown.0.state.screen else {
        panic!("no page");
    };
    assert_eq!(page.logo.pose().unwrap().contacts, [FULL; 4]);
}

#[test]
fn a_reader_does_not_hear_of_it() {
    let shown = Shown::new(vec![game(Place::OnDevice(None))], true);
    assert_eq!(shown.logos(), 1);
    let tree = shown.0.a11y_json();
    assert!(tree.contains("Comet Drift") && !tree.to_lowercase().contains("logo"));
}

#[test]
fn the_words_win_when_there_is_no_room() {
    let shown = Shown::new(vec![game(Place::OnDevice(None))], true);
    let state = &shown.0.state;
    let brush = state.brush(Palette::house());
    // As wide as it is, and what is between it and the words.
    let wide = 30.0 * brush.grid.dot;
    let before = |room| before_line(&brush, &state.front_logo, 100.0, room).is_some();
    assert!(before(100.0 + wide));
    assert!(!before(99.0 + wide));
}
