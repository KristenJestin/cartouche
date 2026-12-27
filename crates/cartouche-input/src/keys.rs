//! What each key does. A key is a [`Control`](crate::Control) of a gamepad or a key of a keyboard,
//! by its name.

use cartouche_core::layout::Button;

use crate::Letters;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Button(Button),
    /// Pauses the game.
    Menu,
    /// Puts the stylus on the screen, where the right stick moved it.
    Touch,
}

/// Every action, in the order they are shown, with its name in the file of the keys.
const NAMED: [(Action, &str); 14] = {
    use Button::*;
    [
        (Action::Button(A), "a"),
        (Action::Button(B), "b"),
        (Action::Button(X), "x"),
        (Action::Button(Y), "y"),
        (Action::Button(L), "l"),
        (Action::Button(R), "r"),
        (Action::Button(Start), "start"),
        (Action::Button(Select), "select"),
        (Action::Button(Up), "up"),
        (Action::Button(Down), "down"),
        (Action::Button(Left), "left"),
        (Action::Button(Right), "right"),
        (Action::Menu, "menu"),
        (Action::Touch, "stylus"),
    ]
};

impl Action {
    /// How it is written in the file of the keys: it never changes.
    pub fn name(self) -> &'static str {
        let named = NAMED.iter().find(|(action, _)| *action == self);
        named.expect("every action is named").1
    }
}

/// A button does what is written on it; without letters, what the console's at its place does.
const fn gamepad_of(
    a: &'static [&str],
    b: &'static [&str],
    x: &'static [&str],
    y: &'static [&str],
) -> [(&'static str, &'static [&'static str]); 14] {
    [
        ("a", a),
        ("b", b),
        ("x", x),
        ("y", y),
        ("l", &["l1", "l2"]),
        ("r", &["r1", "r2"]),
        ("start", &["start"]),
        ("select", &["select"]),
        ("up", &["dpad-up", "stick-up"]),
        ("down", &["dpad-down", "stick-down"]),
        ("left", &["dpad-left", "stick-left"]),
        ("right", &["dpad-right", "stick-right"]),
        ("menu", &["middle"]),
        ("stylus", &["r3"]),
    ]
}

const XBOX: [(&str, &[&str]); 14] = gamepad_of(&["south"], &["east"], &["west"], &["north"]);
const BY_PLACE: [(&str, &[&str]); 14] = gamepad_of(&["east"], &["south"], &["north"], &["west"]);

/// By where the key is, whatever is written on it: the hand rests at the same place on every
/// keyboard. Escape always opens the menu, and the mouse is the stylus.
const KEYBOARD: [(&str, &[&str]); 12] = [
    ("a", &["KeyX"]),
    ("b", &["KeyZ"]),
    ("x", &["KeyS"]),
    ("y", &["KeyA"]),
    ("l", &["KeyQ"]),
    ("r", &["KeyW"]),
    ("start", &["Enter", "NumpadEnter"]),
    ("select", &["ShiftRight", "Backspace"]),
    ("up", &["ArrowUp"]),
    ("down", &["ArrowDown"]),
    ("left", &["ArrowLeft"]),
    ("right", &["ArrowRight"]),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys(Vec<(Action, Vec<String>)>);

impl Keys {
    pub fn gamepad(letters: Letters) -> Keys {
        Keys::standard(match letters {
            Letters::Xbox => &XBOX,
            Letters::Nintendo | Letters::PlayStation => &BY_PLACE,
        })
    }

    pub fn keyboard() -> Keys {
        Keys::standard(&KEYBOARD)
    }

    fn standard(of: &[(&str, &[&str])]) -> Keys {
        let keys = NAMED.iter().filter_map(|(action, name)| {
            let (_, keys) = of.iter().find(|(named, _)| named == name)?;
            Some((*action, keys.iter().map(|&key| key.to_owned()).collect()))
        });
        Keys(keys.collect())
    }

    pub fn action(&self, key: &str) -> Option<Action> {
        let mut all = self.0.iter();
        let found = all.find(|(_, keys)| keys.iter().any(|held| held == key));
        found.map(|(action, _)| *action)
    }

    /// Every action, with its keys.
    pub fn all(&self) -> impl Iterator<Item = (Action, &[String])> {
        self.0.iter().map(|(action, keys)| (*action, &keys[..]))
    }

    /// `key` alone does `action` from now on. An action that loses its only key takes the ones
    /// this one had: none is ever without a key.
    pub fn set(&mut self, action: Action, key: &str) {
        let old = self.action(key);
        if old == Some(action) {
            return;
        }
        let mut before = vec![key.to_owned()];
        for (each, keys) in &mut self.0 {
            if *each == action {
                std::mem::swap(keys, &mut before);
            }
        }
        for (each, keys) in &mut self.0 {
            if Some(*each) == old {
                keys.retain(|held| held != key);
                if keys.is_empty() {
                    *keys = std::mem::take(&mut before);
                }
            }
        }
    }

    pub(crate) fn write(&self) -> serde_json::Value {
        let keys = self.0.iter();
        keys.map(|(action, keys)| (action.name().to_owned(), keys.clone().into()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// `None` when it is not what [`Keys::write`] wrote. An action the file does not know, which
    /// came with an update, has its keys of `standard` that are still free.
    pub(crate) fn read(value: &serde_json::Value, standard: Keys) -> Option<Keys> {
        let written = value.as_object()?;
        let mut taken: Vec<String> = Vec::new();
        let mut keys = Vec::new();
        for (action, _) in &standard.0 {
            let mut mine = Vec::new();
            if let Some(names) = written.get(action.name()) {
                for name in names.as_array()? {
                    let name = name.as_str()?;
                    // Twice in the file: the first has it.
                    if !taken.iter().any(|taken| taken == name) {
                        taken.push(name.to_owned());
                        mine.push(name.to_owned());
                    }
                }
            }
            keys.push((*action, mine));
        }
        for ((action, mine), (_, usual)) in keys.iter_mut().zip(standard.0) {
            if !written.contains_key(action.name()) {
                *mine = usual;
                mine.retain(|key| !taken.contains(key));
            }
        }
        Some(Keys(keys))
    }
}
