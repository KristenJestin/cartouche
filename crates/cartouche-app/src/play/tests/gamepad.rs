//! A gamepad that is not real: what the system would say of it is said by the test.

use std::collections::{BTreeMap, VecDeque};

use cartouche_input::{Axis, Control, Device, Event, Way};
use rune::{Key as Typed, KeyEvent};

use super::*;

const PAD: u32 = 7;

const Y: u16 = 1;
const SELECT: u16 = 2;
const X: u16 = 9;
const R: u16 = 11;

/// Sony's, which has no letters: the buttons are the console's by their place.
fn device(name: &str) -> Device {
    Device {
        name: name.into(),
        vendor: 0x054c,
        product: 0x0001,
        has_face_buttons: true,
        has_directions: true,
        is_keyboard: false,
    }
}

impl Phone {
    fn say(&mut self, event: Event) {
        self.app
            .update_if(move |state, tx| state.gamepad(event, tx));
        self.frame();
    }

    pub(super) fn plug(&mut self) {
        self.say(Event::Came(PAD, device("A gamepad")));
        self.settle();
    }

    fn plug_in(&mut self, device: Device) {
        self.say(Event::Came(PAD, device));
        self.settle();
    }

    /// What a screen reader says of the line.
    fn says(&self, key: &str) -> String {
        let mut all = self.screen.elements().into_iter();
        let found = all.find(|each| each.key.as_deref() == Some(key));
        found.and_then(|each| each.label).unwrap_or_default()
    }

    fn unplug(&mut self) {
        self.say(Event::Left(PAD));
        self.settle();
    }

    fn pad(&mut self, control: Control, pressed: bool) {
        self.say(Event::Button(PAD, control, pressed));
    }

    fn axis(&mut self, axis: Axis, value: f32) {
        self.say(Event::Axis(PAD, axis, value));
    }

    /// Pressed, released, and what it opens is there.
    pub(super) fn hit(&mut self, control: Control) {
        self.pad(control, true);
        self.pad(control, false);
        self.settle();
    }

    pub(super) fn focus(&self) -> String {
        let all = self.screen.elements().into_iter();
        let mut focused = all.filter(|each| each.focused);
        focused.next().and_then(|each| each.key).unwrap_or_default()
    }

    pub(super) fn focus_on(&mut self, key: &str) {
        let key = key.to_owned();
        self.app.update(move |_, tx| tx.focus(key, true));
        self.frame();
        self.frame();
    }

    /// All that the four directions go to from here, each with the way there. `until`: no further
    /// than this one.
    pub(super) fn reached(&mut self, until: Option<&str>) -> BTreeMap<String, Vec<Way>> {
        let start = self.focus();
        let mut reached = BTreeMap::from([(start.clone(), Vec::new())]);
        let mut next = VecDeque::from([start.clone()]);
        while let Some(from) = next.pop_front() {
            for way in [Way::Down, Way::Up, Way::Right, Way::Left] {
                self.focus_on(&from);
                self.pad(Control::Dpad(way), true);
                self.pad(Control::Dpad(way), false);
                self.frame();
                let to = self.focus();
                if to.is_empty() || reached.contains_key(&to) {
                    continue;
                }
                let ways = reached[&from].iter().copied().chain([way]).collect();
                reached.insert(to.clone(), ways);
                if until == Some(to.as_str()) {
                    self.focus_on(&start);
                    return reached;
                }
                next.push_back(to);
            }
        }
        self.focus_on(&start);
        reached
    }

    /// With the directions alone.
    pub(super) fn go_to(&mut self, key: &str) {
        let reached = self.reached(Some(key));
        let ways = reached.get(key);
        let ways = ways.unwrap_or_else(|| panic!("no direction goes to {key}: {reached:?}"));
        for way in ways {
            self.hit(Control::Dpad(*way));
        }
        assert_eq!(self.focus(), key);
    }

    fn keys_of_pad(&self) -> cartouche_input::Keys {
        let of = cartouche_input::Of::pad(&device(""));
        self.screen.state.controls.store.keys(&of).clone()
    }

    /// With the gamepad: the pause, then the screen of the keys.
    fn open_the_keys(&mut self) {
        self.hit(Control::Middle);
        self.go_to("change-keys-in-game");
        self.hit(Control::East);
        assert!(self.shows("keys-screen"), "from {}", self.focus());
    }

    fn typed(&mut self, key: PhysicalKeyCode, name: Typed) {
        // As the system does: what takes the first keeps the second from going on.
        let input = PhysicalInput::Key {
            key,
            mods: Mods::default(),
            pressed: true,
            repeat: false,
            text: None,
            consumed_mods: Mods::default(),
        };
        let typed = KeyEvent::from(name);
        self.screen.physical_key_input(input, typed, None);
        self.frame();
        self.key(key, false);
        self.settle();
    }
}

#[test]
fn a_gamepad_connected_in_game_takes_the_place_of_the_touch_buttons() {
    for window in [PORTRAIT, LANDSCAPE] {
        for game in [GBA, DS] {
            let mut phone = Phone::playing(game, window);
            // Of the DS's two together: one may give a little to the other.
            let area = |phone: &Phone| -> f32 {
                let screens = ["top-screen", "bottom-screen"].into_iter();
                let screens = screens.filter(|key| phone.shows(key));
                screens
                    .map(|key| phone.place(key))
                    .map(|[_, _, w, h]| w * h)
                    .sum()
            };
            let before = area(&phone);
            phone.plug();
            for key in ["a", "b", "l", "r", "start", "select", "dpad"] {
                assert!(!phone.shows(key), "{key} in {window:?}");
            }
            let now = area(&phone);
            assert!(now >= before, "{game:?} in {window:?}: {before} then {now}");
            assert!(phone.shows("menu"), "a finger still opens the menu");
            assert!(!phone.shows("sheet"), "the game goes on");
            phone.pad(Control::East, true);
            phone.holds(&[A]);
        }
    }
}

#[test]
fn a_gamepad_that_leaves_in_game_pauses_it_and_the_touch_buttons_come_back() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    let before = phone.place("top-screen");
    phone.plug();
    phone.pad(Control::East, true);
    phone.axis(Axis::HatX, 1.0);
    phone.holds(&[A, RIGHT]);
    phone.unplug();
    assert!(phone.shows("sheet"));
    assert_eq!(phone.place("top-screen"), before);
    assert!(phone.is_still());
    phone.tap("resume-game");
    assert!(phone.shows("a") && phone.shows("dpad"));
    phone.holds(&[]);
}

#[test]
fn a_gamepad_there_before_the_game_hides_the_touch_buttons_from_the_start() {
    let mut phone = Phone::with(("Comet Drift.gba", GBA.1), PORTRAIT, true, true);
    phone.until("the home", |phone| phone.shows("resume"));
    phone.plug();
    phone.screen.click("resume");
    phone.until("the game runs", |phone| phone.shows("top-screen"));
    assert!(!phone.shows("a"));
}

#[test]
fn a_phantom_device_does_not_hide_the_touch_buttons() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    let keyboard = Device {
        is_keyboard: true,
        ..device("A keyboard")
    };
    let sensor = Device {
        has_face_buttons: false,
        has_directions: false,
        ..device("A fingerprint reader")
    };
    phone.say(Event::Came(1, keyboard));
    phone.say(Event::Came(2, sensor));
    phone.say(Event::Button(2, Control::Dpad(Way::Up), true));
    phone.say(Event::Axis(2, Axis::LeftX, 1.0));
    phone.settle();
    assert!(phone.shows("a") && phone.shows("dpad"));
    assert_eq!(phone.held().0, 0);
    phone.say(Event::Left(1));
    phone.settle();
    assert!(!phone.shows("sheet"), "it was not what the player holds");
}

#[test]
fn a_stick_at_rest_off_its_centre_presses_nothing() {
    let mut phone = Phone::playing(DS, PORTRAIT);
    phone.plug();
    for axis in [Axis::LeftX, Axis::LeftY, Axis::RightX, Axis::RightY] {
        phone.axis(axis, 0.17);
    }
    phone.settle();
    assert_eq!(phone.held(), (0, None));
    phone.axis(Axis::LeftX, -0.9);
    phone.holds(&[LEFT]);
    phone.axis(Axis::LeftX, 0.17);
    phone.holds(&[]);
}

#[test]
fn two_keys_on_one_button_release_it_with_the_last() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.plug();
    phone.pad(Control::L1, true);
    phone.axis(Axis::L2, 1.0);
    phone.holds(&[L]);
    phone.pad(Control::L1, false);
    // Something else that the game sees, to know that it saw the release too.
    phone.pad(Control::East, true);
    phone.holds(&[L, A]);
    phone.axis(Axis::L2, 0.0);
    phone.holds(&[A]);
}

#[test]
fn a_press_shorter_than_a_frame_reaches_the_game() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.plug();
    for _ in 0..10 {
        let before = phone.log().matches("input 256 ").count();
        phone.app.update_if(|state, tx| {
            state.gamepad(Event::Button(PAD, Control::East, true), tx)
                | state.gamepad(Event::Button(PAD, Control::East, false), tx)
        });
        phone.until("the game saw it", |phone| {
            phone.log().matches("input 256 ").count() > before && phone.held().0 == 0
        });
    }
}

#[test]
fn every_button_is_the_console_s_by_its_place() {
    let mut phone = Phone::playing(DS, PORTRAIT);
    phone.plug();
    let places = [
        (Control::East, A),
        (Control::South, B),
        (Control::North, X),
        (Control::West, Y),
        (Control::R1, R),
        (Control::R2, R),
        (Control::L1, L),
        (Control::Start, START),
        (Control::Select, SELECT),
        (Control::Dpad(Way::Up), UP),
        (Control::Dpad(Way::Left), LEFT),
    ];
    for (control, button) in places {
        phone.pad(control, true);
        phone.holds(&[button]);
        phone.pad(control, false);
        phone.holds(&[]);
    }
}

#[test]
fn the_middle_button_or_select_and_start_open_the_menu() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.plug();
    phone.hit(Control::Middle);
    assert!(phone.shows("sheet"));
    phone.hit(Control::Middle);
    assert!(!phone.shows("sheet"), "it closes what it opened");
    phone.pad(Control::Select, true);
    assert!(!phone.shows("sheet"));
    phone.pad(Control::Start, true);
    phone.settle();
    assert!(phone.shows("sheet"));
    phone.pad(Control::Select, false);
    phone.pad(Control::Start, false);
    phone.hit(Control::East);
    assert!(!phone.shows("sheet"));
    phone.holds(&[]);
}

#[test]
fn the_way_back_of_a_gamepad_never_closes_the_game() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.plug();
    for _ in 0..5 {
        phone.hit(Control::Select);
        phone.hit(Control::South);
    }
    assert!(phone.play().is_some() && !phone.shows("sheet"));
    phone.hit(Control::Middle);
    phone.hit(Control::South);
    assert!(phone.play().is_some() && !phone.shows("sheet"));
}

#[test]
fn a_press_while_the_game_runs_builds_nothing_again() {
    let mut phone = Phone::playing(DS, PORTRAIT);
    phone.plug();
    phone.screen.check_live_only(true);
    let built = phone.screen.present_view_commits();
    phone.pad(Control::East, true);
    phone.axis(Axis::HatX, 1.0);
    phone.axis(Axis::RightX, 1.0);
    phone.pad(Control::R3, true);
    phone.settle();
    phone.pad(Control::East, false);
    phone.settle();
    assert_eq!(phone.screen.present_view_commits(), built);
    assert_eq!(phone.screen.live_only_warnings(), &[] as &[String]);
}

#[test]
fn nothing_stays_held_after_a_pause_the_app_leaving_or_another_window_in_front() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.plug();
    phone.pad(Control::East, true);
    phone.holds(&[A]);
    phone.back();
    phone.pad(Control::East, false);
    phone.back();
    phone.holds(&[]);

    phone.pad(Control::East, true);
    phone.holds(&[A]);
    phone.seen(false);
    phone.seen(true);
    phone.holds(&[]);
    phone.pad(Control::East, false);

    phone.pad(Control::East, true);
    phone.holds(&[A]);
    phone.app.update(|state, tx| state.listens(false, tx));
    phone.holds(&[]);
    // It plays another program now.
    phone.pad(Control::East, false);
    phone.pad(Control::South, true);
    phone.pad(Control::Middle, true);
    phone.settle();
    assert!(!phone.shows("sheet"));
    assert_eq!(phone.held().0, 0);
    phone.pad(Control::South, false);
    phone.app.update(|state, tx| state.listens(true, tx));
    phone.pad(Control::South, true);
    phone.holds(&[B]);
}

#[test]
fn the_right_stick_is_a_stylus_and_so_is_the_finger() {
    let mut phone = Phone::playing(DS, PORTRAIT);
    phone.plug();
    phone.pad(Control::R3, true);
    phone.until("the stylus is down", |phone| phone.held().1.is_some());
    let middle = phone.held().1.unwrap();
    phone.axis(Axis::RightX, 1.0);
    phone.until("it slides to the edge", |phone| {
        phone.held().1.is_some_and(|at| at.0 > 32_400)
    });
    phone.axis(Axis::RightX, 0.0);
    let edge = phone.held().1.unwrap();
    assert!((edge.1 - middle.1).abs() < 200, "{edge:?} {middle:?}");
    phone.pad(Control::R3, false);
    phone.until("the stylus is up", |phone| phone.held().1.is_none());

    phone.down(1, "bottom-screen");
    phone.until("the finger is one", |phone| phone.held().1.is_some());
    phone.touch(1, TouchPhase::Ended, (0.0, 0.0));
    phone.until("it is lifted", |phone| phone.held().1.is_none());
}

#[test]
fn the_gamepad_goes_around_the_home_and_starts_a_game() {
    let mut phone = Phone::with(("Comet Drift.gba", GBA.1), PORTRAIT, true, true);
    phone.until("the home", |phone| phone.shows("resume"));
    phone.plug();
    assert_eq!(phone.focus(), "resume", "one press plays");
    let mut seen = Vec::new();
    for _ in 0..4 {
        phone.axis(Axis::LeftY, 1.0);
        phone.axis(Axis::LeftY, 0.0);
        phone.settle();
        seen.push(phone.focus());
    }
    assert_eq!(seen, ["saves", "all-games", "add", "change-keys"]);
    for _ in 0..4 {
        phone.hit(Control::Dpad(Way::Up));
    }
    let on = phone.focus();
    assert_eq!(on, "resume");
    phone.hit(Control::East);
    assert!(phone.play().is_some(), "from {on}");
    phone.until("the game is there", |phone| phone.shows("top-screen"));
    phone.hit(Control::Middle);
    phone.go_to("leave-game");
    phone.hit(Control::East);
    phone.until("the home is back", |phone| phone.play().is_none());
    // One press goes on with it.
    phone.until("the home resumes it", Phone::is_home_back);
    phone.settle();
    assert_eq!(phone.focus(), "resume");
}

#[test]
fn a_direction_held_goes_on_and_stops_with_it() {
    let mut phone = Phone::playing(GBA, LANDSCAPE);
    phone.plug();
    phone.open_the_keys();
    assert_eq!(phone.focus(), "key-a");
    phone.pad(Control::Dpad(Way::Down), true);
    let first = phone.focus();
    assert_ne!(first, "key-a");
    phone.settle();
    assert_ne!(phone.focus(), first, "it repeats");
    phone.pad(Control::Dpad(Way::Down), false);
    let last = phone.focus();
    phone.settle();
    assert_eq!(phone.focus(), last);
}

#[test]
fn the_gamepad_changes_its_own_keys_and_puts_them_back() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = Phone::playing(GBA, window);
        phone.plug();
        phone.open_the_keys();
        assert!(!phone.shows("default-keys"), "nothing was changed");
        phone.hit(Control::East);
        assert!(phone.shows("awaited"), "in {window:?}");
        phone.hit(Control::South);
        assert!(!phone.shows("awaited"));
        assert_eq!(
            phone.keys_of_pad().action("south"),
            Some(Action::Button(Button::A))
        );
        assert_eq!(
            phone.keys_of_pad().action("east"),
            Some(Action::Button(Button::B)),
            "no button of the console is left without a key"
        );
        // A is at the bottom now, in the menus too.
        phone.go_to("default-keys");
        phone.hit(Control::South);
        assert!(!phone.shows("default-keys"));
        assert_eq!(
            phone.keys_of_pad().action("east"),
            Some(Action::Button(Button::A))
        );
        phone.hit(Control::South);
        assert!(!phone.shows("keys-screen") && phone.shows("sheet"));
        assert_eq!(phone.focus(), "change-keys-in-game");
    }
}

#[test]
fn a_changed_key_plays_and_is_kept_for_this_model_only() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.plug();
    phone.open_the_keys();
    phone.hit(Control::East);
    phone.hit(Control::Other(5));
    phone.hit(Control::South);
    phone.hit(Control::South);
    assert!(!phone.shows("sheet"));
    phone.pad(Control::Other(5), true);
    phone.holds(&[A]);
    phone.pad(Control::Other(5), false);

    let kept = phone.folder.path().join("data/keys.json");
    let again = cartouche_input::Store::open(kept);
    let of = |device: Device| cartouche_input::Of::pad(&device);
    assert!(again.is_changed(&of(device("The same model"))));
    let other = Device {
        product: 2,
        ..device("Another")
    };
    assert!(!again.is_changed(&of(other)));
}

#[test]
fn a_key_that_does_not_come_is_not_awaited_for_ever() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.plug();
    phone.open_the_keys();
    phone.hit(Control::East);
    assert!(phone.shows("awaited"));
    for _ in 0..6 * 60 {
        phone.frame();
    }
    assert!(!phone.shows("awaited"));
    // A finger takes it back too, and Android's back.
    phone.tap("key-b");
    assert!(phone.shows("awaited"));
    phone.back();
    assert!(!phone.shows("awaited") && phone.shows("keys-screen"));
    phone.back();
    assert!(!phone.shows("keys-screen") && phone.shows("sheet"));
}

#[test]
fn the_keys_of_the_keyboard_change_too() {
    let mut phone = Phone::playing(GBA, DESKTOP);
    phone.screen.key(KeyEvent::from(Typed::Escape));
    phone.settle();
    phone.screen.click("change-keys-in-game");
    phone.settle();
    assert!(phone.shows("keys-screen"));
    phone.typed(PhysicalKeyCode::Enter, Typed::Enter);
    assert!(
        phone.shows("awaited"),
        "the press that chose A is not its key"
    );
    phone.typed(PhysicalKeyCode::ArrowUp, Typed::Up);
    assert!(!phone.shows("awaited"));
    assert_eq!(phone.focus(), "key-a", "the arrow did not move the focus");
    for _ in 0..2 {
        phone.screen.key(KeyEvent::from(Typed::Escape));
        phone.settle();
    }
    phone.key(PhysicalKeyCode::ArrowUp, true);
    phone.holds(&[A]);
    phone.key(PhysicalKeyCode::ArrowUp, false);
    phone.key(PhysicalKeyCode::KeyX, true);
    phone.holds(&[UP]);
}

#[test]
fn the_screen_of_the_keys_opens_from_the_home() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = Phone::with(("Comet Drift.gba", GBA.1), window, true, true);
        phone.until("the home", |phone| phone.shows("change-keys"));
        phone.screen.click("change-keys");
        phone.settle();
        assert!(phone.shows("keys-screen") && phone.place("home-screen")[2] == 0.0);
        phone.screen.click("back");
        phone.settle();
        assert!(phone.place("home-screen")[2] > 0.0 && !phone.shows("keys-screen"));
    }
}

#[test]
fn a_file_of_keys_that_cannot_be_read_gives_the_default_and_is_said() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    let kept = phone.folder.path().join("data/keys.json");
    std::fs::write(&kept, "{ not json").unwrap();
    phone.app.update(move |state, _| {
        state.controls = crate::controls::Controls::new(cartouche_input::Store::open(kept));
    });
    phone.until("it is said", |phone| {
        phone.screen.state.notice == Some(strings::KEYS_UNREADABLE.into())
    });
    phone.plug();
    phone.pad(Control::East, true);
    phone.holds(&[A]);
}

/// Where A, B, X and Y of the console are by default.
const XBOX: [Control; 4] = [Control::South, Control::East, Control::West, Control::North];
const BY_PLACE: [Control; 4] = [Control::East, Control::South, Control::North, Control::West];

/// One of each kind, and an Xbox gamepad that the system only knows by its name.
fn gamepads() -> [(Device, [Control; 4], [&'static str; 4]); 5] {
    let of = |name: &str, vendor, product| Device {
        vendor,
        product,
        ..device(name)
    };
    let letters = ["A", "B", "X", "Y"];
    let symbols = ["Circle", "Cross", "Triangle", "Square"];
    [
        (
            of("Xbox Wireless Controller", 0x045e, 0x0b13),
            XBOX,
            letters,
        ),
        (of("Xbox Wireless Controller", 0, 0), XBOX, letters),
        (of("A gamepad nobody knows", 0x1234, 0x0001), XBOX, letters),
        (of("Pro Controller", 0x057e, 0x2009), BY_PLACE, letters),
        (of("DualSense", 0x054c, 0x0ce6), BY_PLACE, symbols),
    ]
}

#[test]
fn a_button_does_what_is_written_on_it() {
    for game in [GBA, DS] {
        for (pad, places, _) in gamepads() {
            let mut phone = Phone::playing(game, PORTRAIT);
            phone.plug_in(pad.clone());
            let buttons: &[u16] = if game == DS { &[A, B, X, Y] } else { &[A, B] };
            for (control, button) in places.into_iter().zip(buttons) {
                phone.pad(control, true);
                phone.holds(&[*button]);
                phone.pad(control, false);
                phone.holds(&[]);
            }
        }
    }
}

#[test]
fn the_button_that_does_a_chooses_in_the_menus_and_b_goes_back() {
    for (pad, [a, b, ..], _) in gamepads() {
        let mut phone = Phone::playing(GBA, PORTRAIT);
        phone.plug_in(pad.clone());
        phone.hit(Control::Middle);
        phone.hit(b);
        assert!(!phone.shows("sheet"), "B goes back on {}", pad.name);
        phone.hit(Control::Middle);
        phone.go_to("leave-game");
        phone.hit(a);
        phone.until("A chose", |phone| phone.play().is_none());
    }
}

#[test]
fn the_keys_screen_names_the_buttons_as_they_are_printed() {
    for (pad, places, printed) in gamepads() {
        for window in [PORTRAIT, LANDSCAPE] {
            let mut phone = Phone::playing(DS, window);
            phone.plug_in(pad.clone());
            phone.hit(Control::Middle);
            phone.screen.click("change-keys-in-game");
            phone.settle();
            for (console, printed) in ["a", "b", "x", "y"].into_iter().zip(printed) {
                let line = format!("{}, {printed}", console.to_uppercase());
                assert_eq!(phone.says(&format!("key-{console}")), line, "{}", pad.name);
            }
            // Changed and put back, they are this gamepad's again.
            phone.screen.click("key-a");
            phone.hit(places[1]);
            assert_eq!(phone.says("key-a"), format!("A, {}", printed[1]));
            phone.go_to("default-keys");
            phone.hit(places[1]);
            assert!(phone.shows("keys-screen"), "it does A now");
            assert_eq!(phone.says("key-a"), format!("A, {}", printed[0]));
            phone.hit(places[1]);
            assert!(!phone.shows("keys-screen"), "B goes back");
        }
    }
}

#[test]
fn keys_changed_before_the_update_stay_as_they_are() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    let kept = phone.folder.path().join("data/keys.json");
    // As the version before wrote them: by place, with the player's key for the stylus.
    std::fs::write(
        &kept,
        r#"{"gamepads":{"045e:0b13":{"a":["east"],"b":["south"],"x":["north"],"y":["west"],
        "l":["l1"],"r":["r1"],"start":["start"],"select":["select"],"up":["dpad-up"],
        "down":["dpad-down"],"left":["dpad-left"],"right":["dpad-right"],"menu":["middle"],
        "stylus":["l3"]}}}"#,
    )
    .unwrap();
    phone.app.update(move |state, _| {
        state.controls = crate::controls::Controls::new(cartouche_input::Store::open(kept));
    });
    let (xbox, ..) = gamepads().into_iter().next().unwrap();
    phone.plug_in(xbox);
    phone.pad(Control::East, true);
    phone.holds(&[A]);
}

/// A home of `count` invented games, which are not played.
fn home_of(count: usize, window: (f32, f32)) -> Phone {
    use crate::library::{Console, Game, Library, Place};
    let mut phone = Phone::with(("Comet Drift.gba", GBA.1), window, true, true);
    phone.until("the home", |phone| phone.shows("resume"));
    phone.app.update(move |state, _| {
        let game = |i: usize| Game {
            key: None,
            title: format!("Game {}", i + 1),
            console: Console::Gba,
            cover: None,
            last_played: None,
            picture: None,
            place: Place::OnDevice(None),
        };
        let library = Library::new((0..count).map(game).collect());
        state.library = Some(std::rc::Rc::new(library));
    });
    phone.settle();
    phone.plug();
    phone
}

#[test]
fn the_gamepad_changes_the_game_and_opens_what_the_home_has() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = home_of(3, window);
        let page = |phone: &Phone| phone.screen.state.page();
        phone.hit(Control::Dpad(Way::Right));
        assert_eq!((page(&phone), phone.focus()), (1, "resume".into()));
        phone.hit(Control::R1);
        assert_eq!(page(&phone), 2);
        phone.hit(Control::R1);
        assert_eq!(page(&phone), 2, "there is none after the last one");
        phone.hit(Control::L1);
        phone.hit(Control::Dpad(Way::Left));
        assert_eq!(page(&phone), 0);
        // The console's X is at the top, its Y at the left.
        phone.hit(Control::North);
        assert!(phone.shows("notice"), "the saves");
        phone.hit(Control::West);
        assert!(phone.shows("search-screen"));
        phone.hit(Control::South);
        assert!(!phone.shows("search-screen"));
        phone.hit(Control::East);
        assert!(phone.shows("notice"), "the game");
    }
}

#[test]
fn the_gamepad_goes_from_the_last_game_into_the_grid_and_back() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = home_of(30, window);
        assert_eq!(phone.focus(), "resume");
        let mut seen = Vec::new();
        for _ in 0..12 {
            phone.hit(Control::Dpad(Way::Down));
            seen.push(phone.focus());
            if phone.focus().parse::<usize>().is_ok_and(|rank| rank > 9) {
                break;
            }
        }
        let rank = phone.focus().parse::<usize>();
        assert!(rank.is_ok_and(|rank| rank > 9), "{window:?}: {seen:?}");
        for _ in 0..12 {
            phone.hit(Control::Dpad(Way::Up));
            seen.push(phone.focus());
        }
        assert!(
            phone.focus().parse::<usize>().is_err(),
            "{window:?}: {seen:?}"
        );
        assert!(
            phone.place("resume")[1] > 40.0,
            "{window:?}: its name is seen too"
        );
    }
}
