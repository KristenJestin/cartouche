//! The keys the player changed, on the disk: one file, which an update leaves alone.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::Keys;

/// Whose keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Of {
    Keyboard,
    /// All the gamepads of this model ([`Device::model`](crate::Device::model)).
    Pad(String),
}

pub struct Store {
    /// `None`: the changes last as long as the program.
    file: Option<PathBuf>,
    /// Only what was changed.
    keyboard: Option<Keys>,
    pads: BTreeMap<String, Keys>,
    standard: (Keys, Keys),
    is_unreadable: bool,
}

impl Store {
    pub fn in_memory() -> Store {
        Store {
            file: None,
            keyboard: None,
            pads: BTreeMap::new(),
            standard: (Keys::keyboard(), Keys::gamepad()),
            is_unreadable: false,
        }
    }

    /// Reads the file. One that cannot be read leaves the default keys, and stays on the disk
    /// under another name once they are changed again.
    pub fn open(file: PathBuf) -> Store {
        let mut store = Store::in_memory();
        match fs::read(&file) {
            Ok(bytes) => {
                store.is_unreadable = store.read(&bytes).is_none();
            }
            Err(error) => store.is_unreadable = error.kind() != io::ErrorKind::NotFound,
        }
        store.file = Some(file);
        store
    }

    fn read(&mut self, bytes: &[u8]) -> Option<()> {
        let written: Value = serde_json::from_slice(bytes).ok()?;
        let written = written.as_object()?;
        let keyboard = match written.get("keyboard") {
            Some(keys) => Some(Keys::read(keys, Keys::keyboard())?),
            None => None,
        };
        let mut pads = BTreeMap::new();
        if let Some(written) = written.get("gamepads") {
            for (model, keys) in written.as_object()? {
                pads.insert(model.clone(), Keys::read(keys, Keys::gamepad())?);
            }
        }
        (self.keyboard, self.pads) = (keyboard, pads);
        Some(())
    }

    /// The file is there and could not be read.
    pub fn is_unreadable(&self) -> bool {
        self.is_unreadable
    }

    pub fn keys(&self, of: &Of) -> &Keys {
        match of {
            Of::Keyboard => self.keyboard.as_ref().unwrap_or(&self.standard.0),
            Of::Pad(model) => self.pads.get(model).unwrap_or(&self.standard.1),
        }
    }

    pub fn is_changed(&self, of: &Of) -> bool {
        match of {
            Of::Keyboard => self.keyboard.is_some(),
            Of::Pad(model) => self.pads.contains_key(model),
        }
    }

    /// `None` goes back to the default. The keys are these from now on, even when an error says
    /// that the file could not be written.
    pub fn set(&mut self, of: &Of, keys: Option<Keys>) -> io::Result<()> {
        match (of, keys) {
            (Of::Keyboard, keys) => self.keyboard = keys.filter(|keys| *keys != self.standard.0),
            (Of::Pad(model), Some(keys)) if keys != self.standard.1 => {
                self.pads.insert(model.clone(), keys);
            }
            (Of::Pad(model), _) => drop(self.pads.remove(model)),
        }
        self.write()
    }

    fn write(&mut self) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let pads: serde_json::Map<_, _> = self
            .pads
            .iter()
            .map(|(model, keys)| (model.clone(), keys.write()))
            .collect();
        let mut all = json!({ "gamepads": pads });
        if let Some(keyboard) = &self.keyboard {
            all["keyboard"] = keyboard.write();
        }
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        if self.is_unreadable {
            fs::rename(file, file.with_extension("unreadable.json"))?;
            self.is_unreadable = false;
        }
        replace(file, &serde_json::to_vec_pretty(&all)?)
    }
}

/// The file is the old one or the new one, never a part of either.
fn replace(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let beside = file.with_extension("new");
    let mut new = File::create(&beside)?;
    new.write_all(bytes)?;
    new.sync_all()?;
    drop(new);
    fs::rename(&beside, file)
}

#[cfg(test)]
mod tests {
    use cartouche_core::layout::Button;

    use super::*;
    use crate::{Action, Control};

    const A: Action = Action::Button(Button::A);
    const B: Action = Action::Button(Button::B);
    const UP: Action = Action::Button(Button::Up);

    fn model() -> Of {
        Of::Pad("1234:abcd".into())
    }

    fn keys_of(keys: &Keys, action: Action) -> Vec<String> {
        let (_, found) = keys.all().find(|(each, _)| *each == action).unwrap();
        found.to_vec()
    }

    #[test]
    fn every_key_of_the_default_is_a_control_and_does_one_thing() {
        let keys = Keys::gamepad();
        for (action, controls) in keys.all() {
            assert!(!controls.is_empty(), "{action:?}");
            for name in controls {
                let control = Control::from_name(name).unwrap();
                assert_eq!(control.name(), name.as_str());
                assert_eq!(keys.action(name), Some(action));
            }
        }
        assert_eq!(Control::from_name("button-300"), Some(Control::Other(300)));
        assert_eq!(Control::Other(300).name(), "button-300");
    }

    #[test]
    fn a_and_b_are_by_their_place() {
        let keys = Keys::gamepad();
        assert_eq!(keys.action("east"), Some(A));
        assert_eq!(keys.action("south"), Some(B));
    }

    #[test]
    fn a_changed_key_does_one_thing_and_no_action_is_left_without_one() {
        let mut keys = Keys::gamepad();
        keys.set(A, "south");
        assert_eq!(keys_of(&keys, A), ["south"]);
        assert_eq!(keys_of(&keys, B), ["east"], "the two changed places");
        keys.set(UP, "l2");
        assert_eq!(keys_of(&keys, UP), ["l2"]);
        assert_eq!(keys_of(&keys, Action::Button(Button::L)), ["l1"]);
        keys.set(A, "button-300");
        assert_eq!(keys_of(&keys, A), ["button-300"]);
        let before = keys.clone();
        keys.set(A, "button-300");
        assert_eq!(keys, before);
    }

    #[test]
    fn the_changed_keys_are_kept_per_model_and_survive_an_update() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("data/keys.json");
        let mut store = Store::open(file.clone());
        assert!(!store.is_unreadable());
        let mut keys = store.keys(&model()).clone();
        keys.set(A, "south");
        store.set(&model(), Some(keys.clone())).unwrap();
        let mut keyboard = store.keys(&Of::Keyboard).clone();
        keyboard.set(A, "Space");
        store.set(&Of::Keyboard, Some(keyboard.clone())).unwrap();

        let mut store = Store::open(file.clone());
        assert_eq!(store.keys(&model()), &keys);
        assert_eq!(store.keys(&Of::Keyboard), &keyboard);
        let other = Of::Pad("1234:0001".into());
        assert_eq!(store.keys(&other), &Keys::gamepad());

        store.set(&model(), None).unwrap();
        assert!(!store.is_changed(&model()));
        assert_eq!(Store::open(file).keys(&model()), &Keys::gamepad());
    }

    /// The version that wrote the file had no stylus, and its player had given its key to A.
    #[test]
    fn an_action_that_comes_with_an_update_never_takes_a_key_of_the_player() {
        let mut written = Keys::gamepad().write();
        let names = written.as_object_mut().unwrap();
        names.remove("stylus");
        names.remove("menu");
        names.insert("a".into(), json!(["r3"]));
        let keys = Keys::read(&written, Keys::gamepad()).unwrap();
        assert_eq!(keys.action("r3"), Some(A));
        assert_eq!(keys.action("middle"), Some(Action::Menu));
    }

    #[test]
    fn an_unreadable_file_gives_the_default_and_is_said_and_kept() {
        for bytes in [&b"{ half"[..], b"[]", br#"{"gamepads":{"x":{"a":3}}}"#, b""] {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("keys.json");
            fs::write(&file, bytes).unwrap();
            let mut store = Store::open(file.clone());
            assert!(store.is_unreadable());
            assert_eq!(store.keys(&model()), &Keys::gamepad());
            assert_eq!(fs::read(&file).unwrap(), bytes, "reading writes nothing");

            let mut keys = Keys::gamepad();
            keys.set(A, "south");
            store.set(&model(), Some(keys.clone())).unwrap();
            let kept = fs::read(folder.path().join("keys.unreadable.json"));
            assert_eq!(kept.unwrap(), bytes);
            let again = Store::open(file);
            assert!(!again.is_unreadable());
            assert_eq!(again.keys(&model()), &keys);
        }
    }

    #[test]
    fn keys_that_cannot_be_written_are_used_and_it_is_said() {
        let folder = tempfile::tempdir().unwrap();
        let in_the_way = folder.path().join("data");
        fs::write(&in_the_way, "").unwrap();
        let mut store = Store::open(in_the_way.join("keys.json"));
        let mut keys = Keys::gamepad();
        keys.set(A, "south");
        assert!(store.set(&model(), Some(keys.clone())).is_err());
        assert_eq!(store.keys(&model()), &keys);
    }
}
