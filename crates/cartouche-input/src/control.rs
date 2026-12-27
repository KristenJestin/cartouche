//! What a gamepad has to press, by its place: what is printed on it changes from one to another.

use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    South,
    East,
    West,
    North,
    L1,
    R1,
    L2,
    R2,
    /// The sticks, pressed.
    L3,
    R3,
    Select,
    Start,
    /// The maker's button, between the two others.
    Middle,
    Dpad(Way),
    /// The left stick, pushed far enough.
    Stick(Way),
    /// A button whose place is not known, by the system's number.
    Other(u16),
}

const NAMED: [(Control, &str); 21] = {
    use Control::*;
    use Way::*;
    [
        (South, "south"),
        (East, "east"),
        (West, "west"),
        (North, "north"),
        (L1, "l1"),
        (R1, "r1"),
        (L2, "l2"),
        (R2, "r2"),
        (L3, "l3"),
        (R3, "r3"),
        (Select, "select"),
        (Start, "start"),
        (Middle, "middle"),
        (Dpad(Up), "dpad-up"),
        (Dpad(Down), "dpad-down"),
        (Dpad(Left), "dpad-left"),
        (Dpad(Right), "dpad-right"),
        (Stick(Up), "stick-up"),
        (Stick(Down), "stick-down"),
        (Stick(Left), "stick-left"),
        (Stick(Right), "stick-right"),
    ]
};

impl Control {
    /// How it is written in the file of the keys: it never changes.
    pub fn name(self) -> Cow<'static, str> {
        match NAMED.iter().find(|(control, _)| *control == self) {
            Some((_, name)) => (*name).into(),
            None => {
                let Control::Other(number) = self else {
                    unreachable!("every other control is named")
                };
                format!("button-{number}").into()
            }
        }
    }

    pub fn from_name(name: &str) -> Option<Control> {
        if let Some((control, _)) = NAMED.iter().find(|(_, named)| *named == name) {
            return Some(*control);
        }
        let number = name.strip_prefix("button-")?;
        number.parse().ok().map(Control::Other)
    }

    pub fn way(self) -> Option<Way> {
        match self {
            Control::Dpad(way) | Control::Stick(way) => Some(way),
            _ => None,
        }
    }
}
