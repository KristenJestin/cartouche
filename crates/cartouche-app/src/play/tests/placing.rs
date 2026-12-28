//! Where the buttons are, their pictures, and the menu that opens over them.

use cartouche_core::layout::{Console, Hold, Placement};
use cartouche_input::{Control, Way};
use rune::{Key as Typed, KeyEvent};

use super::*;
use crate::play::menu::{PLACEMENT, RESUME, placement_key};

const PHONES: [(f32, f32); 4] = [
    (360.0, 800.0),
    (800.0, 360.0),
    (411.0, 914.0),
    (914.0, 411.0),
];
const SHOWN: [&str; 8] = ["a", "b", "l", "r", "start", "select", "dpad", "menu"];

impl Phone {
    /// From the game: the menu, then this placement.
    fn place_as(&mut self, placement: Placement) {
        self.tap("menu");
        self.tap(PLACEMENT);
        self.tap(&placement_key(placement));
    }

    /// Where the buttons of the game are, to a point.
    fn buttons(&self) -> Vec<[f32; 4]> {
        let place = |key: &&str| self.place(key).map(f32::round);
        SHOWN.iter().map(place).collect()
    }

    fn typed_name(&mut self, name: Typed) {
        self.screen.key(KeyEvent::from(name));
        self.settle();
    }
}

fn console_of(game: (&str, &str)) -> Console {
    if game == DS {
        Console::Ds
    } else {
        Console::Gba
    }
}

#[test]
fn the_placement_chosen_in_the_menu_is_there_at_once_and_survives_a_restart() {
    let folder = Arc::new(tempfile::tempdir().unwrap());
    let launch = |window| {
        let mut phone = Phone::launch(folder.clone(), DS, window, true, None);
        phone.frame();
        phone.play().unwrap().computed.start();
        phone.until("the game runs", |phone| {
            phone.shows("top-screen") && phone.frames() > 0
        });
        phone.settle();
        phone
    };
    let mut phone = launch(LANDSCAPE);
    let standard = phone.buttons();
    phone.place_as(Placement::SideBySide);
    assert!(!phone.shows("sheet") && !phone.shows("placements"));
    let chosen = phone.buttons();
    assert_ne!(chosen, standard);
    // Held upright, nothing was chosen.
    phone.turn(PORTRAIT);
    let upright = phone.buttons();
    drop(phone);

    let phone = launch(LANDSCAPE);
    assert_eq!(phone.buttons(), chosen);
    drop(phone);
    let phone = launch(PORTRAIT);
    assert_eq!(phone.buttons(), upright);
}

#[test]
fn every_placement_plays_two_buttons_at_once_and_a_diagonal() {
    for window in PHONES {
        for game in [GBA, DS] {
            let hold = if window.0 > window.1 {
                Hold::Landscape
            } else {
                Hold::Portrait
            };
            let mut phone = Phone::playing(game, window);
            for placement in Placement::ready(console_of(game), hold) {
                phone.place_as(*placement);
                phone.down(1, "a");
                phone.down(2, "l");
                phone.holds(&[A, L]);
                let [x, y, side, _] = phone.place("dpad");
                phone.touch(1, TouchPhase::Ended, (0.0, 0.0));
                phone.touch(1, TouchPhase::Started, (x + side * 0.8, y + side * 0.2));
                phone.holds(&[UP, RIGHT, L]);
                phone.touch(1, TouchPhase::Ended, (0.0, 0.0));
                phone.touch(2, TouchPhase::Ended, (0.0, 0.0));
                phone.holds(&[]);
            }
        }
    }
}

#[test]
fn a_second_tap_at_the_place_of_the_menu_button_goes_on_with_the_game() {
    for window in PHONES.into_iter().chain([DESKTOP]) {
        for game in [GBA, DS] {
            for is_plugged in [false, true] {
                let mut phone = Phone::playing(game, window);
                if is_plugged {
                    phone.plug();
                }
                let at = phone.middle("menu");
                let tap = |phone: &mut Phone| {
                    phone.touch(9, TouchPhase::Started, at);
                    phone.touch(9, TouchPhase::Ended, at);
                    phone.settle();
                };
                tap(&mut phone);
                assert!(phone.shows("sheet"), "{game:?} in {window:?}");
                tap(&mut phone);
                assert!(!phone.shows("sheet"), "{game:?} in {window:?}");
                assert!(phone.play().is_some() && !phone.log().contains("reset"));
            }
        }
    }
}

#[test]
fn a_second_tap_on_any_row_neither_restarts_nor_leaves() {
    for window in PHONES {
        for row in ["snapshot", PLACEMENT, "reset-game"] {
            let mut phone = Phone::playing(DS, window);
            phone.tap("menu");
            let at = phone.middle(row);
            for _ in 0..2 {
                phone.touch(9, TouchPhase::Started, at);
                phone.touch(9, TouchPhase::Ended, at);
                phone.settle();
            }
            assert!(phone.play().is_some(), "{row} in {window:?}");
            assert!(!phone.log().contains("reset"), "{row} in {window:?}");
        }
    }
}

#[test]
fn the_rows_of_the_menu_are_large_enough_apart_and_on_the_screen() {
    let rows = [
        RESUME,
        "snapshot",
        "saves-in-game",
        "change-keys-in-game",
        PLACEMENT,
        "reset-game",
        "leave-game",
    ];
    for window in PHONES.into_iter().chain([DESKTOP]) {
        for game in [GBA, DS] {
            for is_plugged in [false, true] {
                let mut phone = Phone::playing(game, window);
                if is_plugged {
                    phone.plug();
                }
                phone.tap("menu");
                let has_buttons = !is_plugged && window != DESKTOP;
                assert_eq!(phone.shows(PLACEMENT), has_buttons);
                let shown = rows.iter().filter(|row| phone.shows(row));
                let places: Vec<_> = shown.map(|row| phone.place(row)).collect();
                assert_eq!(places.len(), if has_buttons { 7 } else { 6 });
                for (rank, [x, y, width, height]) in places.iter().enumerate() {
                    let of = format!("row {rank} of {game:?} in {window:?}, {is_plugged}");
                    assert!(*x >= 0.0 && x + width <= window.0, "{of}");
                    assert!(*y >= 0.0 && y + height <= window.1, "{of}");
                    assert!(*height >= 44.0 && *width >= 48.0, "{of}: {width}x{height}");
                    for [_, other, _, tall] in &places[rank + 1..] {
                        let is_apart = other + tall <= y + 0.1 || y + height <= other + 0.1;
                        assert!(is_apart, "{of}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_placements_are_chosen_with_the_keyboard_and_with_a_gamepad_too() {
    // A gamepad takes the buttons away: the arrows of a keyboard do not.
    let mut phone = Phone::playing(GBA, PORTRAIT);
    let standard = phone.buttons();
    phone.typed_name(Typed::Escape);
    assert_eq!(phone.focus(), RESUME);
    // The rows go up from the menu button.
    for _ in 0..4 {
        phone.typed_name(Typed::Up);
    }
    assert_eq!(phone.focus(), PLACEMENT);
    phone.typed_name(Typed::Enter);
    assert!(phone.shows("placements"));
    assert_eq!(phone.focus(), placement_key(Placement::Standard));
    phone.typed_name(Typed::Right);
    phone.typed_name(Typed::Enter);
    assert!(!phone.shows("placements"));
    assert_ne!(phone.buttons(), standard);

    phone.tap("menu");
    phone.tap(PLACEMENT);
    phone.plug();
    assert!(phone.shows("sheet") && !phone.shows("placements"));
    phone.hit(Control::Dpad(Way::Down));
    assert!(!phone.shows(PLACEMENT), "there is no button to place");
}

#[test]
fn back_from_the_placements_goes_to_the_menu_and_changes_nothing() {
    let mut phone = Phone::playing(GBA, LANDSCAPE);
    let before = phone.buttons();
    phone.tap("menu");
    phone.tap(PLACEMENT);
    phone.back();
    assert!(phone.shows("sheet") && !phone.shows("placements"));
    assert_eq!(phone.focus(), PLACEMENT);
    phone.back();
    assert_eq!(phone.buttons(), before);
}

#[test]
fn the_pictures_of_the_buttons_are_made_once_and_the_game_redraws_none() {
    let mut phone = Phone::playing(DS, LANDSCAPE);
    phone.settle();
    let made = |phone: &Phone| phone.play().unwrap().sheet.len();
    let first = made(&phone);
    assert!(first > 0);
    phone.down(1, "a");
    phone.down(2, "dpad");
    let built = phone.screen.present_view_commits();
    let before = phone.frames();
    phone.until("the game runs on", |phone| phone.frames() > before + 20);
    assert_eq!(phone.screen.present_view_commits(), built);
    phone.touch(1, TouchPhase::Ended, (0.0, 0.0));
    phone.touch(2, TouchPhase::Ended, (0.0, 0.0));
    phone.settle();
    assert_eq!(made(&phone), first);
}
