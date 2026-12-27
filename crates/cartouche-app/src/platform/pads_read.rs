//! What Android says of its gamepads (`Gamepads.kt`), as the events common to every system.

use std::collections::HashMap;

use cartouche_input::{Axis, Control, Device, Event, PadId, Way};

/// The order `Gamepads.kt` gives them in.
pub(super) const AXES: [Axis; 8] = [
    Axis::LeftX,
    Axis::LeftY,
    Axis::RightX,
    Axis::RightY,
    Axis::L2,
    Axis::R2,
    Axis::HatX,
    Axis::HatY,
];

/// Android's `KeyEvent.KEYCODE_BACK`.
const BACK: i32 = 4;

/// Android names the buttons by their place, as on an Xbox gamepad: its A is at the bottom, even
/// where the letter printed is another.
fn control(key_code: i32) -> Option<Control> {
    Some(match key_code {
        96 => Control::South,
        97 => Control::East,
        99 => Control::West,
        100 => Control::North,
        102 => Control::L1,
        103 => Control::R1,
        104 => Control::L2,
        105 => Control::R2,
        106 => Control::L3,
        107 => Control::R3,
        108 => Control::Start,
        // Some gamepads send "back" for the button on the left of the middle.
        109 | BACK => Control::Select,
        110 => Control::Middle,
        19 => Control::Dpad(Way::Up),
        20 => Control::Dpad(Way::Down),
        21 => Control::Dpad(Way::Left),
        22 => Control::Dpad(Way::Right),
        // C, Z, then the numbered ones.
        98 | 101 | 188..=203 => Control::Other(key_code as u16),
        _ => return None,
    })
}

struct Known {
    device: Device,
    is_gamepad: bool,
    axes: [f32; AXES.len()],
}

/// The devices that say they are gamepads.
#[derive(Default)]
pub(super) struct Reader(HashMap<PadId, Known>);

impl Reader {
    pub fn came(&mut self, id: PadId, device: Device) -> Event {
        let known = self.0.entry(id).or_insert_with(|| Known {
            device: device.clone(),
            is_gamepad: false,
            axes: [0.0; AXES.len()],
        });
        known.is_gamepad |= device.is_gamepad();
        known.device = device.clone();
        Event::Came(id, device)
    }

    pub fn left(&mut self, id: PadId) -> Option<Event> {
        self.0.remove(&id).map(|_| Event::Left(id))
    }

    /// Everything that is there, for an app that starts again in the same program.
    pub fn all(&self) -> Vec<Event> {
        let known = self.0.iter();
        known
            .map(|(id, known)| Event::Came(*id, known.device.clone()))
            .collect()
    }

    /// `None`: not a gamepad's, and Android does with it as usual. The arrows and the "back" of a
    /// keyboard that says it is a gamepad stay a keyboard's.
    pub fn button(&mut self, id: PadId, key_code: i32, pressed: bool) -> Option<Event> {
        let known = self.0.get_mut(&id)?;
        let control = control(key_code)?;
        if !known.is_gamepad {
            if control.way().is_some() || key_code == BACK {
                return None;
            }
            known.is_gamepad = true;
        }
        Some(Event::Button(id, control, pressed))
    }

    /// The axes that moved. `None` as above.
    pub fn axes(&mut self, id: PadId, now: [f32; AXES.len()]) -> Option<Vec<Event>> {
        let known = self.0.get_mut(&id).filter(|known| known.is_gamepad)?;
        let before = std::mem::replace(&mut known.axes, now);
        let moved = AXES.into_iter().zip(before.into_iter().zip(now));
        let moved = moved.filter(|(_, (before, now))| before != now);
        Some(
            moved
                .map(|(axis, (_, now))| Event::Axis(id, axis, now))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DPAD_UP: i32 = 19;
    const BUTTON_A: i32 = 96;
    const VOLUME_UP: i32 = 24;

    fn gamepad() -> Device {
        Device {
            has_face_buttons: true,
            has_directions: true,
            ..Device::default()
        }
    }

    #[test]
    fn the_back_button_of_a_gamepad_is_its_select() {
        let mut reader = Reader::default();
        reader.came(1, gamepad());
        let select = Event::Button(1, Control::Select, true);
        assert_eq!(reader.button(1, BACK, true), Some(select));
        assert_eq!(reader.button(1, VOLUME_UP, true), None);
    }

    #[test]
    fn a_keyboard_that_says_it_is_a_gamepad_keeps_its_arrows() {
        let mut reader = Reader::default();
        let keyboard = Device {
            is_keyboard: true,
            ..gamepad()
        };
        reader.came(1, keyboard);
        assert_eq!(reader.button(1, DPAD_UP, true), None);
        assert_eq!(reader.button(1, BACK, true), None);
        assert_eq!(reader.axes(1, [1.0; 8]), None);
        // It was one after all, with keys to write.
        assert!(reader.button(1, BUTTON_A, true).is_some());
        assert!(reader.button(1, DPAD_UP, true).is_some());
    }

    #[test]
    fn a_device_that_is_not_known_or_left_says_nothing() {
        let mut reader = Reader::default();
        assert_eq!(reader.button(1, BUTTON_A, true), None);
        reader.came(1, gamepad());
        assert_eq!(reader.all(), [Event::Came(1, gamepad())]);
        assert_eq!(reader.left(1), Some(Event::Left(1)));
        assert_eq!(reader.left(1), None);
        assert_eq!(reader.axes(1, [1.0; 8]), None);
    }

    #[test]
    fn only_the_axes_that_moved_are_said() {
        let mut reader = Reader::default();
        reader.came(1, gamepad());
        let mut axes = [0.0; 8];
        axes[6] = -1.0;
        let left = Event::Axis(1, Axis::HatX, -1.0);
        assert_eq!(reader.axes(1, axes), Some(vec![left]));
        assert_eq!(reader.axes(1, axes), Some(vec![]));
    }
}
