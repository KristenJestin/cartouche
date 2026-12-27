use super::*;

fn gamepad() -> Device {
    Device {
        name: "A gamepad".into(),
        vendor: 0x1234,
        product: 0xabcd,
        has_face_buttons: true,
        has_directions: true,
        is_keyboard: false,
    }
}

fn with_one() -> Pads {
    let mut pads = Pads::default();
    assert_eq!(pads.tell(Event::Came(1, gamepad())), [Change::Came(1)]);
    pads
}

fn axis(pads: &mut Pads, axis: Axis, value: f32) -> Vec<Change> {
    pads.tell(Event::Axis(1, axis, value))
}

const UP: Control = Control::Dpad(Way::Up);

#[test]
fn a_device_that_only_says_it_is_a_gamepad_is_none() {
    let sensor = Device {
        has_face_buttons: false,
        ..gamepad()
    };
    let fingerprint_reader = Device {
        has_directions: false,
        ..gamepad()
    };
    let keyboard = Device {
        is_keyboard: true,
        ..gamepad()
    };
    for phantom in [sensor, fingerprint_reader, keyboard] {
        let mut pads = Pads::default();
        assert_eq!(pads.tell(Event::Came(1, phantom)), []);
        // A finger slides on the reader, the phone turns, an arrow is typed.
        assert_eq!(pads.tell(Event::Button(1, UP, true)), []);
        assert_eq!(axis(&mut pads, Axis::LeftX, 1.0), []);
        assert!(!pads.any());
        assert_eq!(pads.tell(Event::Left(1)), []);
    }
}

#[test]
fn a_gamepad_the_system_knows_nothing_of_is_one_at_its_first_button() {
    let mut pads = Pads::default();
    let unknown = Device {
        has_face_buttons: false,
        ..gamepad()
    };
    pads.tell(Event::Came(1, unknown));
    let button = Control::Other(3);
    assert_eq!(
        pads.tell(Event::Button(1, button, true)),
        [Change::Came(1), Change::Pressed(1, button)]
    );
    assert!(pads.any());
}

#[test]
fn a_stick_at_rest_off_its_centre_presses_nothing() {
    let mut pads = with_one();
    for value in [0.0, 0.12, 0.31, -0.22, 0.38, 0.35] {
        assert_eq!(axis(&mut pads, Axis::LeftX, value), []);
        assert_eq!(axis(&mut pads, Axis::LeftY, -value), []);
    }
    for value in [0.0, 0.15, -0.2, 0.24] {
        assert_eq!(axis(&mut pads, Axis::RightX, value), []);
    }
}

#[test]
fn a_stick_that_trembles_at_its_limit_presses_once() {
    let mut pads = with_one();
    let right = Control::Stick(Way::Right);
    let mut changes = Vec::new();
    for value in [0.49, 0.51, 0.48, 0.52, 0.45, 0.39, 0.45] {
        changes.extend(axis(&mut pads, Axis::LeftX, value));
    }
    assert_eq!(
        changes,
        [Change::Pressed(1, right), Change::Released(1, right)]
    );
}

#[test]
fn a_stick_thrown_to_the_other_side_lets_go_of_the_first() {
    let mut pads = with_one();
    axis(&mut pads, Axis::LeftY, -1.0);
    assert_eq!(
        axis(&mut pads, Axis::LeftY, 1.0),
        [
            Change::Released(1, Control::Stick(Way::Up)),
            Change::Pressed(1, Control::Stick(Way::Down))
        ]
    );
}

#[test]
fn a_dpad_and_triggers_come_as_axes_as_buttons_or_as_both() {
    let mut pads = with_one();
    assert_eq!(axis(&mut pads, Axis::HatY, -1.0), [Change::Pressed(1, UP)]);
    assert_eq!(pads.tell(Event::Button(1, UP, true)), [], "once");
    assert_eq!(axis(&mut pads, Axis::HatY, 0.0), [], "still held");
    assert_eq!(
        pads.tell(Event::Button(1, UP, false)),
        [Change::Released(1, UP)]
    );

    assert_eq!(axis(&mut pads, Axis::L2, 0.3), []);
    assert_eq!(
        axis(&mut pads, Axis::L2, 0.9),
        [Change::Pressed(1, Control::L2)]
    );
    assert_eq!(pads.tell(Event::Button(1, Control::L2, true)), []);
    assert_eq!(pads.tell(Event::Button(1, Control::L2, false)), []);
    assert_eq!(
        axis(&mut pads, Axis::L2, 0.0),
        [Change::Released(1, Control::L2)]
    );
}

#[test]
fn a_gamepad_that_leaves_holds_nothing_any_more() {
    let mut pads = with_one();
    pads.tell(Event::Button(1, Control::East, true));
    axis(&mut pads, Axis::LeftX, 1.0);
    axis(&mut pads, Axis::RightX, 1.0);
    assert_eq!(
        pads.tell(Event::Left(1)),
        [
            Change::Released(1, Control::East),
            Change::Released(1, Control::Stick(Way::Right)),
            Change::RightStick(0.0, 0.0),
            Change::Left { in_hands: true },
        ]
    );
    assert!(!pads.any());
    assert_eq!(pads.tell(Event::Button(1, Control::East, true)), []);
}

#[test]
fn only_the_gamepad_in_the_hands_is_missed() {
    let mut pads = with_one();
    pads.tell(Event::Came(2, gamepad()));
    pads.tell(Event::Button(2, Control::East, true));
    let left = pads.tell(Event::Left(1));
    assert_eq!(left, [Change::Left { in_hands: false }]);
    let left = pads.tell(Event::Left(2));
    assert_eq!(left.last(), Some(&Change::Left { in_hands: true }));
}

#[test]
fn a_button_pressed_again_after_everything_was_let_go_counts() {
    let mut pads = with_one();
    pads.tell(Event::Button(1, Control::East, true));
    pads.let_go();
    assert_eq!(pads.tell(Event::Button(1, Control::East, false)), []);
    assert_eq!(
        pads.tell(Event::Button(1, Control::East, true)),
        [Change::Pressed(1, Control::East)]
    );
}

#[test]
fn the_right_stick_goes_from_nothing_to_its_end() {
    let mut pads = with_one();
    let Some(Change::RightStick(x, y)) = axis(&mut pads, Axis::RightX, 0.3).pop() else {
        panic!("it moved");
    };
    assert!(x > 0.0 && x < 0.1 && y == 0.0, "{x} {y}");
    let end = axis(&mut pads, Axis::RightX, 1.0);
    assert!(matches!(end[..], [Change::RightStick(x, _)] if (x - 1.0).abs() < 1e-6));
}

#[test]
fn the_letters_are_by_the_maker_and_by_the_name_when_it_is_lost() {
    use crate::Letters::{Nintendo, PlayStation, Xbox};
    let of = |name: &str, vendor| {
        let device = Device {
            name: name.into(),
            vendor,
            ..Device::default()
        };
        device.letters()
    };
    assert_eq!(of("Xbox Wireless Controller", 0x045e), Xbox);
    assert_eq!(of("Xbox Wireless Controller", 0), Xbox);
    assert_eq!(of("A gamepad nobody knows", 0x1234), Xbox);
    assert_eq!(of("Wireless Controller", 0), Xbox, "when unsure");
    assert_eq!(of("Pro Controller", 0x057e), Nintendo);
    assert_eq!(of("Nintendo Switch Pro Controller", 0), Nintendo);
    assert_eq!(of("Wireless Controller", 0x054c), PlayStation);
    assert_eq!(of("DualSense Wireless Controller", 0), PlayStation);
    // A maker we know the number of is not told apart by what it calls its gamepad.
    assert_eq!(of("For Nintendo Switch", 0x0f0d), Xbox);
}
