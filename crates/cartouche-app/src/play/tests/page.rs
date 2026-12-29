//! The page of a game that is really played: its saves, and the way there and back.

use cartouche_core::{Cause, EntryId, Listed};
use cartouche_input::Control;

use super::*;
use crate::game_page::{ALL_SAVES, BACK, MAIN, save_key};
use crate::saves::view::go_key;

const SAVES_EARLY: (&str, &str) = ("Comet Drift.gba", "save=512\nwrite=20-28");
const WITH_PICTURE: (&str, &str) = ("Comet Drift.nds", "save=8\nscreen=ds");

impl Phone {
    fn open_page(&mut self) {
        self.update(|state, tx| {
            let game = state.shown().unwrap().clone();
            state.open_card(&game, tx);
        });
        self.has_page();
    }

    /// It is there, with all it reads.
    fn has_page(&mut self) {
        self.until("the page", |phone| {
            let state = &phone.screen.state;
            let is_there = matches!(state.screen, crate::home::Screen::Game(_));
            is_there && phone.is_through() && state.is_settled()
        });
        self.settle();
    }

    fn leave_to_page(&mut self) {
        self.back();
        self.press("leave-game");
        self.has_page();
    }

    /// Every entry of the game that is on the disk.
    fn kept(&self) -> Vec<EntryId> {
        let timeline = self.timeline_of(&self.game_file());
        let list = timeline.list().into_iter();
        let ids = list.filter_map(|listed| match listed {
            Listed::Entry(entry) => Some(entry.id),
            Listed::Unreadable { .. } => None,
        });
        ids.collect()
    }
}

/// A game that was played, with a snapshot the player asked for, and its page open.
fn played((name, script): (&str, &str), window: (f32, f32)) -> Phone {
    let mut phone = Phone::with((name, script), window, window != DESKTOP, true);
    phone.until("the home", |phone| phone.shows("resume"));
    phone.click("resume");
    phone.runs();
    phone.back();
    phone.take_snapshot();
    phone.press("leave-game");
    phone.until("the home resumes it", |phone| {
        phone.play().is_none() && phone.is_home_back()
    });
    phone.open_page();
    phone
}

#[test]
fn a_press_on_a_save_asks_what_the_saves_ask_and_nothing_is_overwritten() {
    let mut phone = played(SAVES_EARLY, PORTRAIT);
    let before = phone.kept();
    phone.open_saves(ALL_SAVES);
    let asked = phone.entry(Cause::Asked);
    phone.back();
    assert_eq!(phone.focus(), ALL_SAVES);
    phone.has_page();

    let times = phone.back_to().1;
    phone.open_saves(&save_key(&asked.id));
    // The screen of the saves, open on this one: nothing happened yet.
    assert!(phone.shows("saves-screen") && phone.shows(&go_key(&asked.id)));
    assert!(phone.play().is_none());
    phone.back();
    assert_eq!(phone.focus(), save_key(&asked.id));
    phone.has_page();
    assert_eq!((phone.kept(), phone.back_to().1), (before.clone(), times));

    phone.open_saves(&save_key(&asked.id));
    phone.press(&go_key(&asked.id));
    phone.runs();
    assert_eq!(phone.back_to().1, times + 1);
    phone.leave_to_page();
    let after = phone.kept();
    assert!(before.iter().all(|id| after.contains(id)) && after.len() > before.len());
}

#[test]
fn continue_on_the_page_starts_from_its_picture_and_leaving_comes_back_to_it() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = played(WITH_PICTURE, window);
        phone.click(MAIN);
        phone.until("the picture moves", Phone::has_picture);
        phone.until("the game is there", |phone| {
            phone.is_through() && phone.play().is_some_and(Play::has_come)
        });
        assert!(phone.shows("top-screen"), "{window:?}");
        phone.back();
        phone.click("leave-game");
        phone.until("the picture comes back", Phone::has_picture);
        phone.has_page();
        assert!(phone.place(MAIN)[2] > 0.0, "{window:?}");
        phone.press(BACK);
        phone.settle();
        assert!(phone.place("resume")[2] > 0.0, "{window:?}");
    }
}

/// The page reads the saves, which are open in one place at a time.
#[test]
fn the_game_starts_at_once_while_the_page_still_reads() {
    let mut phone = played(SAVES_EARLY, PORTRAIT);
    phone.press(BACK);
    phone.update(|state, tx| {
        let game = state.shown().unwrap().clone();
        state.open_card(&game, tx);
    });
    phone.click(MAIN);
    phone.runs();
}

#[test]
fn a_gamepad_reaches_everything_on_the_page() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = played(SAVES_EARLY, window);
        phone.plug();
        assert_eq!(phone.focus(), MAIN);
        let reached = phone.reached(None);
        let newest = phone.kept();
        let saves = newest.iter().map(save_key);
        let shown: Vec<_> = saves.filter(|key| phone.shows(key)).collect();
        assert!(!shown.is_empty(), "{window:?}");
        let all = shown.iter().map(String::as_str);
        for key in all.chain([MAIN, BACK, ALL_SAVES]) {
            assert!(
                reached.contains_key(key),
                "{key} in {window:?}: {reached:?}"
            );
        }
        phone.hit(Control::South);
        assert!(!phone.shows("game-screen"), "back to the home");
    }
}

#[test]
fn looking_at_a_game_that_was_never_played_makes_nothing_on_the_disk() {
    let mut phone = Phone::with(SAVES_EARLY, PORTRAIT, true, true);
    phone.until("the home", |phone| phone.shows("resume"));
    phone.open_page();
    assert!(phone.shows("game-no-save") && !phone.shows(ALL_SAVES));
    assert!(!phone.folder.path().join("data/saves").exists());
}
