//! The screens beside the home and the game, whatever the window: everything is reached by a finger,
//! by the keyboard's arrows and by a gamepad, which are the same to them, and is large enough.

use rune::FileHandle;

use super::*;
use crate::saves::list::key_of;
use crate::saves::view::{day_tab, export_key, go_key};
use crate::saves::{SAVES, SAVES_IN_GAME};

pub(super) const SHAPES: [(f32, f32); 5] = [
    PORTRAIT,
    LANDSCAPE,
    DESKTOP,
    // The smallest phone, in both ways.
    (320.0, 568.0),
    (568.0, 320.0),
];

impl Phone {
    /// Each button that is on the screen, and where.
    fn buttons_seen(&self) -> Vec<(String, [f32; 4])> {
        let all = self.screen.elements().into_iter();
        all.filter(|each| each.focusable && !each.inert && !each.exiting && each.role == "button")
            .filter_map(|each| Some((each.key?, each.rect)))
            .filter(|(key, [_, _, width, height])| {
                *width > 0.0 && *height > 0.0 && self.screen.presented(key).is_some()
            })
            .collect()
    }

    pub(super) fn all_is_reached(&mut self, what: &str, window: (f32, f32)) {
        for (key, [x, _, width, height]) in self.buttons_seen() {
            let place = format!("{key} of {what} in {window:?}: {x}, {width}x{height}");
            assert!(x >= -0.5 && x + width <= window.0 + 0.5, "{place}");
            assert!(width >= 48.0 && height >= 48.0, "{place}");
        }
        if !self.screen.state.controls.pads.any() {
            self.plug();
        }
        let seen = self.buttons_seen();
        let reached = self.reached(None);
        for (key, _) in seen {
            assert!(
                reached.contains_key(&key),
                "{key} of {what} in {window:?} from {}: {:?}",
                self.focus(),
                reached.keys()
            );
        }
    }

    fn has_saves(&mut self, count: u32) {
        self.click(SAVES);
        self.until("the list", |phone| phone.focus().starts_with("go-"));
        for each in 0..count {
            let mut save = vec![1; 512];
            save[0] = each as u8;
            self.click("import-save");
            self.frame();
            let file = FileHandle::from_bytes("a.sav", save);
            self.screen.resolve_file_dialog_handle(Some(file)).unwrap();
            self.until("it is there", |phone| {
                let saves = phone.screen.state.saves.as_ref().unwrap();
                saves.said() == Some(strings::IMPORTED)
            });
        }
        self.settle();
    }

    pub(super) fn after_a_game(window: (f32, f32)) -> Phone {
        let game = ("Comet Drift.gba", "save=512\nwrite=20-28");
        let mut phone = Phone::with(game, window, window != DESKTOP, true);
        phone.until("the home", |phone| phone.shows("resume"));
        phone.click("resume");
        phone.until("it saved", |phone| {
            let timeline = phone.play().and_then(Play::timeline);
            timeline.is_some_and(|timeline| !timeline.list().is_empty())
        });
        phone.settle();
        phone.back();
        phone.click("leave-game");
        phone.until("the home resumes it", |phone| {
            phone.play().is_none() && phone.is_home_back()
        });
        phone.settle();
        phone
    }
}

#[test]
fn everything_of_the_saves_is_reached_with_one_save_and_with_several() {
    for window in SHAPES {
        let mut phone = Phone::after_a_game(window);
        phone.has_saves(0);
        phone.all_is_reached("one save", window);
        phone.back();
        phone.has_saves(4);
        phone.all_is_reached("several saves", window);
    }
}

#[test]
fn everything_of_the_keys_is_reached() {
    for window in SHAPES {
        let mut phone = Phone::playing(DS, window);
        phone.plug();
        phone.back();
        phone.click("change-keys-in-game");
        phone.settle();
        phone.click("key-b");
        phone.settle();
        assert!(phone.shows("awaited") && phone.shows("cancel-key"));
        phone.click("cancel-key");
        phone.settle();
        assert!(!phone.shows("awaited") && phone.shows("keys-screen"));
        phone.all_is_reached("the keys", window);
    }
}

#[test]
fn a_press_on_an_entry_only_opens_it_however_often_it_is_pressed() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = Phone::playing(("Comet Drift.gba", "save=512\nwrite=20-28"), window);
        phone.until("it saved", |phone| {
            let timeline = phone.play().and_then(Play::timeline);
            timeline.is_some_and(|timeline| !timeline.list().is_empty())
        });
        phone.back();
        phone.click("snapshot");
        phone.until("it is kept", |phone| {
            phone.screen.state.notice == Some(strings::SNAPSHOT_KEPT.into())
        });
        phone.click(SAVES_IN_GAME);
        phone.until("the list", |phone| phone.focus().starts_with("go-"));
        phone.settle();
        let ids = phone.ids();
        let [newest, oldest] = [&ids[0], &ids[ids.len() - 1]];
        assert!(phone.shows(&go_key(newest)) && !phone.shows(&go_key(oldest)));
        let row = key_of(oldest);
        for _ in 0..2 {
            phone.click(&row);
            phone.settle();
        }
        assert!(phone.shows(&go_key(oldest)) && !phone.shows(&go_key(newest)));
        assert!(phone.shows(&export_key(oldest)), "it is a save of the game");
        assert!(!phone.log().contains("back to frame"));
        assert_eq!(phone.ids(), ids, "nothing was kept either");
        // Turned, it is still the one that is open.
        phone.turn((window.1, window.0));
        assert!(phone.shows(&go_key(oldest)), "from {window:?}");
    }
}

impl Phone {
    fn ids(&self) -> Vec<EntryId> {
        let saves = self.screen.state.saves.as_ref().unwrap();
        let rows = saves.rows.as_ref().unwrap().all.iter();
        rows.filter_map(|row| match &row.listed {
            cartouche_core::Listed::Entry(entry) => Some(entry.id.clone()),
            _ => None,
        })
        .collect()
    }
}

/// Of a month, a save each day, that came in this order.
fn over_a_month(phone: &Phone) {
    let machine = phone.screen.state.machine.as_ref().unwrap();
    let library = phone.screen.state.library.clone().unwrap();
    let crate::library::Place::OnDevice(Some(file)) = &library.games()[0].place else {
        panic!("the game is on the device");
    };
    let timeline = open_saves(file, &machine.folders).unwrap().1;
    for day in (1..30_u8).rev() {
        let received = cartouche_core::Received {
            id: EntryId::parse(&format!("{day:032x}")).unwrap(),
            from: "Living room".into(),
            time: std::time::SystemTime::now() - Duration::from_secs(u64::from(day) * 86_400),
            save: vec![day; 512],
        };
        timeline.receive(received).unwrap();
    }
}

#[test]
fn a_long_list_goes_to_a_day_at_one_press_and_says_which_one_it_is_at() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = Phone::after_a_game(window);
        phone.has_saves(0);
        assert!(!phone.shows(&day_tab(0)), "one day");
        phone.back();
        over_a_month(&phone);
        phone.has_saves(0);
        let day = |phone: &Phone| phone.screen.state.saves.as_ref().unwrap().day();
        assert_eq!(day(&phone), 0);
        // The last one seen whole on a phone held upright.
        let to = if window == PORTRAIT { 2 } else { 4 };
        phone.click(&day_tab(to));
        phone.settle();
        assert_eq!(day(&phone), to, "in {window:?}");
        let there = key_of(&EntryId::parse(&format!("{:032x}", to + 1)).unwrap());
        let [_, y, ..] = phone.place(&there);
        assert!(y > 0.0 && y < window.1 / 2.0 + 60.0, "{y} in {window:?}");
        // By hand, back to the start.
        phone
            .app
            .update(|_, tx| tx.scroll_to_y(crate::saves::LIST, 0.0));
        phone.settle();
        assert_eq!(day(&phone), 0, "in {window:?}");
        phone
            .app
            .update(|_, tx| tx.scroll_to_y(crate::saves::LIST, 900.0));
        phone.settle();
        assert!(day(&phone) > 2, "in {window:?}");
    }
}

#[test]
fn a_save_that_arrives_does_not_take_the_place_of_the_open_one() {
    let mut phone = Phone::playing(("Comet Drift.gba", "save=512\nwrite=20-28"), PORTRAIT);
    phone.until("it saved", |phone| {
        let timeline = phone.play().and_then(Play::timeline);
        timeline.is_some_and(|timeline| !timeline.list().is_empty())
    });
    phone.back();
    phone.click(SAVES_IN_GAME);
    phone.until("the list", |phone| phone.focus().starts_with("go-"));
    phone.settle();
    let (before, open) = (phone.ids(), phone.focus());
    // The app leaves the screen: where the player is becomes an entry.
    phone.seen(false);
    phone.until("it arrived", |phone| phone.ids().len() > before.len());
    phone.settle();
    assert_ne!(phone.ids()[0], before[0]);
    assert!(phone.shows(&open));
    assert_eq!(phone.focus(), open);
}
