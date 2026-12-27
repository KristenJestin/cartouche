//! The gamepads of a computer.

use cartouche_input::{Axis, Control, Device, Event, Letters, PadId, Way};
use gilrs::{Button, EventType, Gamepad, Gilrs, GilrsBuilder, MappingSource};

/// Reads them on a thread of its own, which sleeps until one says something. `tell` is called at
/// each event, in order.
pub(crate) fn gamepads(tell: impl Fn(Event) + Send + 'static) {
    let reading = std::thread::Builder::new().name("gamepads".into());
    let started = reading.spawn(move || match reader() {
        Ok(reader) => read(reader, tell),
        // Everything else works without them.
        Err(error) => eprintln!("the gamepads cannot be read: {error}"),
    });
    if let Err(error) = started {
        eprintln!("the gamepads cannot be read: {error}");
    }
}

fn reader() -> Result<Gilrs, Box<gilrs::Error>> {
    // Where a trigger that is an axis is pressed, then released.
    GilrsBuilder::new()
        .set_axis_to_btn(0.5, 0.4)
        .build()
        .map_err(Box::new)
}

fn read(mut reader: Gilrs, tell: impl Fn(Event)) {
    for (id, gamepad) in reader.gamepads() {
        tell(Event::Came(number(id), device(&gamepad)));
    }
    loop {
        let Some(event) = reader.next_event_blocking(None) else {
            continue;
        };
        let id = number(event.id);
        let said = match event.event {
            EventType::Connected => {
                let gamepad = reader.gamepad(event.id);
                Some(Event::Came(id, device(&gamepad)))
            }
            EventType::Disconnected => Some(Event::Left(id)),
            EventType::ButtonPressed(button, code) => {
                let button = placed_on(reader.gamepad(event.id), button);
                Some(Event::Button(id, control(button, code), true))
            }
            EventType::ButtonReleased(button, code) => {
                let button = placed_on(reader.gamepad(event.id), button);
                Some(Event::Button(id, control(button, code), false))
            }
            EventType::AxisChanged(axis, value, _) => {
                use gilrs::Axis::*;
                // Up is positive there.
                let read = match axis {
                    LeftStickX => Some((Axis::LeftX, value)),
                    LeftStickY => Some((Axis::LeftY, -value)),
                    RightStickX => Some((Axis::RightX, value)),
                    RightStickY => Some((Axis::RightY, -value)),
                    DPadX => Some((Axis::HatX, value)),
                    DPadY => Some((Axis::HatY, -value)),
                    LeftZ | RightZ | Unknown => None,
                };
                read.map(|(axis, value)| Event::Axis(id, axis, value))
            }
            _ => None,
        };
        if let Some(said) = said {
            tell(said);
        }
    }
}

fn number(id: gilrs::GamepadId) -> PadId {
    usize::from(id) as PadId
}

fn device(gamepad: &Gamepad<'_>) -> Device {
    let has_button = |button| gamepad.button_code(button).is_some();
    let has_axis = |axis| gamepad.axis_code(axis).is_some();
    Device {
        name: gamepad.name().to_owned(),
        vendor: gamepad.vendor_id().unwrap_or_default(),
        product: gamepad.product_id().unwrap_or_default(),
        has_face_buttons: gamepad.mapping_source() != MappingSource::None
            && has_button(gilrs::Button::South)
            && has_button(gilrs::Button::East),
        has_directions: has_button(gilrs::Button::DPadUp)
            || has_axis(gilrs::Axis::DPadX)
            || has_axis(gilrs::Axis::LeftStickX),
        // Not said. One that says it is a gamepad hides nothing here: a computer has no touch
        // buttons.
        is_keyboard: false,
    }
}

fn placed_on(gamepad: Gamepad<'_>, button: Button) -> Button {
    let source = gamepad.mapping_source();
    placed(button, source, &device(&gamepad))
}

/// gilrs's "West" and "North" are places when SDL's list knows the model. Without it, they are
/// Linux's `BTN_Y` and `BTN_X` under other names, which most drivers give by the letter: X, on
/// the left, comes as "North". Sony's and Nintendo's drivers give them by place.
fn placed(button: Button, source: MappingSource, device: &Device) -> Button {
    let by_letter = cfg!(target_os = "linux")
        && source == MappingSource::Driver
        && device.letters() == Letters::Xbox;
    match button {
        Button::West if by_letter => Button::North,
        Button::North if by_letter => Button::West,
        other => other,
    }
}

fn control(button: Button, code: gilrs::ev::Code) -> Control {
    use gilrs::Button::*;
    match button {
        South => Control::South,
        East => Control::East,
        West => Control::West,
        North => Control::North,
        LeftTrigger => Control::L1,
        RightTrigger => Control::R1,
        LeftTrigger2 => Control::L2,
        RightTrigger2 => Control::R2,
        LeftThumb => Control::L3,
        RightThumb => Control::R3,
        Select => Control::Select,
        Start => Control::Start,
        Mode => Control::Middle,
        DPadUp => Control::Dpad(Way::Up),
        DPadDown => Control::Dpad(Way::Down),
        DPadLeft => Control::Dpad(Way::Left),
        DPadRight => Control::Dpad(Way::Right),
        // The system's kind of event comes first in the number, and says nothing here.
        C | Z | Unknown => Control::Other(code.into_u32() as u16),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn x_and_y_are_read_by_their_place_with_or_without_sdl_s_list() {
        use Button::{North, South, West};
        let of = |vendor| Device {
            vendor,
            ..Device::default()
        };
        let driver = MappingSource::Driver;
        // An Xbox gamepad whose identity was lost: its X, on the left, comes as "North".
        for vendor in [0, 0x045e, 0x1234] {
            assert_eq!(placed(North, driver, &of(vendor)), West);
            assert_eq!(placed(West, driver, &of(vendor)), North);
            assert_eq!(placed(South, driver, &of(vendor)), South);
            let listed = MappingSource::SdlMappings;
            assert_eq!(placed(North, listed, &of(vendor)), North);
            assert_eq!(placed(West, listed, &of(vendor)), West);
        }
        for vendor in [0x054c, 0x057e] {
            assert_eq!(placed(North, driver, &of(vendor)), North);
            assert_eq!(placed(West, driver, &of(vendor)), West);
        }
    }
}
