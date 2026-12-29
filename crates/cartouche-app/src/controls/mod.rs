//! The gamepads and the keyboard: what they do in a game, in the screens, and the screen that
//! changes their keys.

pub(crate) mod view;

use std::collections::BTreeMap;

use cartouche_core::layout::Button;
use cartouche_input::{Action, Change, Control, Event, Of, Pads, Store, Way};
use rune::{Key, KeyEvent, PhysicalInput, PhysicalKeyCode, Tx, dom_code};

use crate::game_page::MAIN;
use crate::home::{Screen, State};
use crate::play::{From, Mode, Then};
use crate::strings;
use crate::theme::motion;

pub(crate) const FIRST_KEY: &str = "key-a";
/// What opens the screen, on the home and on the pause.
pub(crate) const CHANGE_KEYS: &str = "change-keys";
pub(crate) const CHANGE_KEYS_IN_GAME: &str = "change-keys-in-game";

pub(crate) struct Controls {
    pub(crate) pads: Pads,
    pub(crate) store: Store,
    /// The window has the system's attention: without it a gamepad plays another program.
    is_listening: bool,
    /// The direction held in a screen, and when it moves again.
    held: Option<(Control, f64)>,
    /// What was used last was a gamepad: the focus is drawn.
    pub(crate) by_pad: bool,
    /// What the keyboard writes with a key, once it was pressed: it is not the same everywhere.
    printed: BTreeMap<&'static str, String>,
    said_unreadable: bool,
    /// The screen of the keys, over the home or over a paused game.
    pub(crate) screen: Option<KeysScreen>,
}

pub(crate) struct KeysScreen {
    pub(crate) of: Of,
    /// The action whose new key is awaited, and until when.
    pub(crate) awaited: Option<(Action, f64)>,
}

impl Controls {
    pub(crate) fn new(store: Store) -> Controls {
        Controls {
            pads: Pads::default(),
            store,
            is_listening: true,
            held: None,
            by_pad: false,
            printed: BTreeMap::new(),
            said_unreadable: false,
            screen: None,
        }
    }

    /// What a key of the keyboard does.
    pub(crate) fn of_key(&self, key: PhysicalKeyCode) -> Option<(&'static str, Action)> {
        let name = dom_code(key)?;
        Some((name, self.store.keys(&Of::Keyboard).action(name)?))
    }

    /// Learns what is written on the key.
    pub(crate) fn see(&mut self, input: &PhysicalInput) {
        if let PhysicalInput::Key {
            key,
            pressed: true,
            text: Some(text),
            ..
        } = input
            && let Some(name) = dom_code(*key)
            && !self.printed.contains_key(name)
            && !text.trim().is_empty()
            && !text.chars().any(char::is_control)
        {
            self.printed.insert(name, text.to_uppercase());
        }
    }

    pub(crate) fn key_name(&self, of: &Of, key: &str) -> String {
        match of {
            Of::Keyboard => match self.printed.get(key) {
                Some(printed) => printed.clone(),
                None => strings::keyboard_key(key),
            },
            Of::Pad(_, letters) => strings::control(Control::from_name(key), *letters),
        }
    }

    /// Whose keys can be changed, with their names: the gamepads that are there, one per model,
    /// then the keyboard.
    pub(crate) fn devices(&self) -> Vec<(Of, String)> {
        let mut all: Vec<(Of, String)> = Vec::new();
        for device in self.pads.devices() {
            let of = Of::pad(device);
            if all.iter().all(|(each, _)| *each != of) {
                all.push((of, device.name.clone()));
            }
        }
        all.push((Of::Keyboard, strings::KEYBOARD.to_owned()));
        all
    }
}

impl State {
    /// What a gamepad says, as soon as it says it; returns whether the view changed.
    pub fn gamepad(&mut self, event: Event, tx: &mut Tx) -> bool {
        let mut changed = false;
        for change in self.controls.pads.tell(event) {
            changed |= self.pad_changed(change, tx);
        }
        changed
    }

    fn pad_changed(&mut self, change: Change, tx: &mut Tx) -> bool {
        match change {
            Change::Came(_) => {
                if matches!(self.screen, Screen::Home) && !self.is_covered() {
                    // One press goes on with the last game.
                    tx.focus_when_shown("resume", true);
                } else if matches!(self.screen, Screen::Game(_)) && !self.is_covered() {
                    tx.focus_when_shown(MAIN, true);
                }
                self.pads_came_or_left(tx);
                true
            }
            Change::Left { in_hands } => {
                self.pads_came_or_left(tx);
                if in_hands && let Screen::Play(play) = &mut self.screen {
                    let then = play.pause();
                    self.after(then, tx);
                }
                true
            }
            Change::Pressed(..) if !self.controls.is_listening => false,
            Change::Pressed(pad, control) => {
                self.controls.by_pad = true;
                self.cut_opening(tx);
                let device = self.controls.pads.device(pad);
                let of = Of::pad(device.unwrap_or(&Default::default()));
                if self.is_awaiting_key() {
                    return self.give_key(&of, &control.name(), tx);
                }
                let action = self.controls.store.keys(&of).action(&control.name());
                if !self.is_covered()
                    && let Screen::Play(play) = &mut self.screen
                    && play.takes_presses()
                {
                    let Some(action) = action else {
                        return false;
                    };
                    let then = play.press(From::Pad(pad), &control.name(), action);
                    self.after(then, tx);
                    return then != Then::Nothing;
                }
                self.move_around(control, action, tx)
            }
            Change::Released(pad, control) => {
                if self.controls.held.is_some_and(|(held, _)| held == control) {
                    self.controls.held = None;
                }
                if let Screen::Play(play) = &mut self.screen {
                    play.release(From::Pad(pad), &control.name());
                }
                false
            }
            Change::RightStick(x, y) => {
                if let Screen::Play(play) = &mut self.screen {
                    let heard = self.controls.is_listening;
                    play.right_stick(if heard { (x, y) } else { (0.0, 0.0) });
                }
                false
            }
        }
    }

    fn pads_came_or_left(&mut self, _: &mut Tx) {
        let any = self.controls.pads.any();
        if let Screen::Play(play) = &mut self.screen {
            play.set_gamepad(any);
        }
        self.controls.held = None;
        let devices = self.controls.devices();
        if let Some(screen) = &mut self.controls.screen
            && devices.iter().all(|(of, _)| *of != screen.of)
        {
            screen.of = devices[0].0.clone();
            screen.awaited = None;
        }
    }

    /// The window got the system's attention, or lost it: what is released meanwhile is not said.
    pub(crate) fn listens(&mut self, listens: bool, _: &mut Tx) {
        self.controls.is_listening = listens;
        self.controls.held = None;
        if let (true, Some(updates)) = (listens, &self.updates) {
            updates.came_back();
        }
        if !listens {
            self.controls.pads.let_go();
            if let Screen::Play(play) = &mut self.screen {
                play.let_go();
            }
        }
    }

    /// A press outside of a game moves the focus as the keyboard does: Rune does the rest.
    fn move_around(&mut self, control: Control, action: Option<Action>, tx: &mut Tx) -> bool {
        if let Some(way) = control.way() {
            self.controls.held = Some((control, tx.clock() + motion::HELD_FIRST));
            tx.wake_at(tx.clock() + motion::HELD_FIRST);
            tx.send_key(KeyEvent::from(arrow(way)));
            return false;
        }
        if let Some(Action::Button(button)) = action
            && self.home_button(button, tx)
        {
            return true;
        }
        let is_paused = matches!(&self.screen, Screen::Play(play) if matches!(play.mode, Mode::Paused | Mode::AskingReset));
        let key = match action {
            Some(Action::Button(Button::A)) => Key::Enter,
            Some(Action::Button(Button::B)) => Key::Escape,
            // The button that opened the menu closes it.
            Some(Action::Menu) if is_paused && !self.is_covered() => Key::Escape,
            _ => return false,
        };
        tx.send_key(KeyEvent::from(key));
        false
    }

    /// Called at each image; returns whether the view changed.
    pub(crate) fn poll_controls(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some((control, at)) = &mut self.controls.held {
            if let (true, Some(way)) = (now >= *at, control.way()) {
                *at = now + motion::HELD_NEXT;
                tx.send_key(KeyEvent::from(arrow(way)));
            }
            tx.wake_at(*at);
        }
        if let Some(screen) = &mut self.controls.screen
            && screen.awaited.is_some_and(|(_, until)| now >= until)
        {
            screen.awaited = None;
            changed = true;
        }
        if self.controls.store.is_unreadable() && !self.controls.said_unreadable {
            self.controls.said_unreadable = true;
            self.say(strings::KEYS_UNREADABLE, tx);
            changed = true;
        }
        changed
    }

    pub(crate) fn open_keys(&mut self, tx: &mut Tx) {
        let used = self.controls.pads.in_hands();
        let of = used.map_or(Of::Keyboard, Of::pad);
        self.notice = None;
        self.controls.screen = Some(KeysScreen { of, awaited: None });
        tx.focus_when_shown(FIRST_KEY, self.controls.by_pad);
    }

    /// One step back: what was awaited, then the screen.
    pub(crate) fn back_from_keys(&mut self, tx: &mut Tx) {
        let Some(screen) = &mut self.controls.screen else {
            return;
        };
        if let Some((action, _)) = screen.awaited.take() {
            tx.focus_when_shown(view::row_key(action), tx.by_keys());
            return;
        }
        self.controls.screen = None;
        let opener = match self.screen {
            Screen::Play(_) => CHANGE_KEYS_IN_GAME,
            _ => CHANGE_KEYS,
        };
        tx.focus_when_shown(opener, self.controls.by_pad);
    }

    pub(crate) fn show_keys_of(&mut self, of: Of) {
        if let Some(screen) = &mut self.controls.screen {
            (screen.of, screen.awaited) = (of, None);
        }
    }

    pub(crate) fn await_key(&mut self, action: Action, tx: &mut Tx) {
        let until = tx.clock() + motion::KEY_AWAITED;
        if let Some(screen) = &mut self.controls.screen {
            screen.awaited = Some((action, until));
            tx.wake_at(until);
            // The keyboard's keys arrive at what has the focus.
            tx.focus(view::row_key(action), true);
        }
    }

    fn is_awaiting_key(&self) -> bool {
        let screen = self.controls.screen.as_ref();
        screen.is_some_and(|screen| screen.awaited.is_some())
    }

    /// A key was pressed while one is awaited. One of another device than the one shown is not it.
    fn give_key(&mut self, of: &Of, key: &str, tx: &mut Tx) -> bool {
        let Some(screen) = &mut self.controls.screen else {
            return false;
        };
        let Some((action, _)) = screen.awaited.filter(|_| screen.of == *of) else {
            return false;
        };
        screen.awaited = None;
        let mut keys = self.controls.store.keys(of).clone();
        keys.set(action, key);
        self.keep_keys(of, Some(keys), tx);
        true
    }

    fn keep_keys(&mut self, of: &Of, keys: Option<cartouche_input::Keys>, tx: &mut Tx) {
        if self.controls.store.set(of, keys).is_err() {
            self.say(strings::KEYS_NOT_KEPT, tx);
        }
    }

    pub(crate) fn default_keys(&mut self, tx: &mut Tx) {
        if let Some(of) = self
            .controls
            .screen
            .as_ref()
            .map(|screen| screen.of.clone())
        {
            self.keep_keys(&of, None, tx);
            // The button that was pressed leaves.
            tx.focus_when_shown(FIRST_KEY, tx.by_keys());
        }
    }

    /// The keyboard, on the screen of the keys. Returns whether the key was taken.
    pub(crate) fn keys_key(&mut self, input: &PhysicalInput, tx: &mut Tx) -> bool {
        self.controls.see(input);
        let PhysicalInput::Key {
            key,
            pressed: true,
            repeat: false,
            ..
        } = input
        else {
            // The end of the press that chose the action, or a repetition of it.
            return self.is_awaiting_key();
        };
        // Escape stays the way back.
        if !self.is_awaiting_key() || *key == PhysicalKeyCode::Escape {
            return false;
        }
        if let Some(name) = dom_code(*key) {
            self.give_key(&Of::Keyboard, name, tx);
        }
        true
    }
}

fn arrow(way: Way) -> Key {
    match way {
        Way::Up => Key::Up,
        Way::Down => Key::Down,
        Way::Left => Key::Left,
        Way::Right => Key::Right,
    }
}
