//! The gamepads that are there, and what is pressed on them.

use crate::{Control, Way};

/// The number the system gives a device as long as it stays connected.
pub type PadId = u32;

/// What the system says of a device that may be a gamepad.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    /// The buttons under the right thumb.
    pub has_face_buttons: bool,
    /// A d-pad or a stick.
    pub has_directions: bool,
    /// It types letters.
    pub is_keyboard: bool,
}

impl Device {
    /// Sensors, fingerprint readers and some keyboards also say they are gamepads.
    pub fn is_gamepad(&self) -> bool {
        self.has_face_buttons && self.has_directions && !self.is_keyboard
    }

    /// By its maker. A system may lose who made it: then only the name says it.
    pub fn letters(&self) -> Letters {
        let name = self.name.to_ascii_lowercase();
        let called = |words: &[&str]| self.vendor == 0 && words.iter().any(|w| name.contains(w));
        if self.vendor == 0x057e || called(&["nintendo"]) {
            Letters::Nintendo
        } else if self.vendor == 0x054c
            || called(&["sony", "playstation", "dualsense", "dualshock"])
        {
            Letters::PlayStation
        } else {
            Letters::Xbox
        }
    }

    /// The same for all the gamepads of a model.
    pub fn model(&self) -> String {
        match (self.vendor, self.product) {
            (0, 0) => self.name.clone(),
            (vendor, product) => format!("{vendor:04x}:{product:04x}"),
        }
    }
}

/// What is printed on the four buttons under the right thumb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Letters {
    /// A at the bottom, B on the right, X on the left, Y at the top. Most gamepads, so also
    /// the ones we do not know.
    Xbox,
    /// A on the right, B at the bottom, X at the top, Y on the left, as on the console.
    Nintendo,
    /// Shapes instead of letters.
    PlayStation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    L2,
    R2,
    /// A d-pad that is two axes.
    HatX,
    HatY,
}

/// What the reading of the devices says, the same on every system.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Came(PadId, Device),
    Left(PadId),
    Button(PadId, Control, bool),
    /// From -1 to 1, towards the right and the bottom; a trigger from 0 to 1.
    Axis(PadId, Axis, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Came(PadId),
    /// What it held was released just before.
    Left {
        /// It was the one in the player's hands.
        in_hands: bool,
    },
    Pressed(PadId, Control),
    Released(PadId, Control),
    /// Where the right stick is, from -1 to 1 on both sides; 0 at rest.
    RightStick(f32, f32),
}

/// A direction or a trigger is pressed past the first and released under the second. A worn stick
/// rests well under them, and one that trembles does not press twice.
const PRESSED: f32 = 0.5;
const RELEASED: f32 = 0.4;
/// Under this the right stick is at rest, even off its centre.
const REST: f32 = 0.25;

struct Pad {
    id: PadId,
    device: Device,
    is_gamepad: bool,
    /// The same control may come as a button and as an axis: each lets go of its own.
    buttons: Vec<Control>,
    axes: Vec<Control>,
    right: (f32, f32),
}

impl Pad {
    fn holds(&self, control: Control) -> bool {
        self.buttons.contains(&control) || self.axes.contains(&control)
    }

    fn set(&mut self, by_axis: bool, control: Control, on: bool, changes: &mut Vec<Change>) {
        let before = self.holds(control);
        let held = if by_axis {
            &mut self.axes
        } else {
            &mut self.buttons
        };
        held.retain(|held| *held != control);
        if on {
            held.push(control);
        }
        match (before, self.holds(control)) {
            (false, true) => changes.push(Change::Pressed(self.id, control)),
            (true, false) => changes.push(Change::Released(self.id, control)),
            _ => {}
        }
    }

    fn axis(&mut self, axis: Axis, value: f32, changes: &mut Vec<Change>) {
        use Way::{Down, Left, Right, Up};
        let value = if value.is_finite() { value } else { 0.0 };
        let (less, more) = match axis {
            Axis::LeftX => (Some(Control::Stick(Left)), Control::Stick(Right)),
            Axis::LeftY => (Some(Control::Stick(Up)), Control::Stick(Down)),
            Axis::HatX => (Some(Control::Dpad(Left)), Control::Dpad(Right)),
            Axis::HatY => (Some(Control::Dpad(Up)), Control::Dpad(Down)),
            Axis::L2 => (None, Control::L2),
            Axis::R2 => (None, Control::R2),
            Axis::RightX | Axis::RightY => {
                let before = at_rest(self.right);
                match axis {
                    Axis::RightX => self.right.0 = value,
                    _ => self.right.1 = value,
                }
                let now = at_rest(self.right);
                if now != before {
                    changes.push(Change::RightStick(now.0, now.1));
                }
                return;
            }
        };
        for (control, value) in [(less, -value), (Some(more), value)] {
            if let Some(control) = control {
                let limit = if self.axes.contains(&control) {
                    RELEASED
                } else {
                    PRESSED
                };
                self.set(true, control, value > limit, changes);
            }
        }
    }
}

/// The stick without its rest: 0 up to its edge, then all the way to 1.
fn at_rest((x, y): (f32, f32)) -> (f32, f32) {
    let far = x.hypot(y);
    if far <= REST {
        return (0.0, 0.0);
    }
    let kept = ((far - REST) / (1.0 - REST)).min(1.0) / far;
    (x * kept, y * kept)
}

#[derive(Default)]
pub struct Pads {
    all: Vec<Pad>,
    in_hands: Option<PadId>,
}

impl Pads {
    /// What an event of the system changes, in order.
    pub fn tell(&mut self, event: Event) -> Vec<Change> {
        let mut changes = Vec::new();
        match event {
            Event::Came(id, device) => self.came(id, device, &mut changes),
            Event::Left(id) => {
                if let Some(at) = self.all.iter().position(|pad| pad.id == id) {
                    let mut pad = self.all.remove(at);
                    release_all(&mut pad, &mut changes);
                    if pad.is_gamepad {
                        let in_hands = self.in_hands == Some(id) || !self.any();
                        changes.push(Change::Left { in_hands });
                    }
                    self.in_hands = self.in_hands.filter(|in_hands| *in_hands != id);
                }
            }
            Event::Button(id, control, on) => {
                if let Some(pad) = self.all.iter_mut().find(|pad| pad.id == id) {
                    // The system knew too little of it: a button that only a gamepad has says it.
                    if on && !pad.is_gamepad && control.way().is_none() {
                        pad.is_gamepad = true;
                        changes.push(Change::Came(id));
                    }
                    if pad.is_gamepad {
                        pad.set(false, control, on, &mut changes);
                    }
                }
            }
            Event::Axis(id, axis, value) => {
                if let Some(pad) = self.all.iter_mut().find(|pad| pad.id == id)
                    && pad.is_gamepad
                {
                    pad.axis(axis, value, &mut changes);
                }
            }
        }
        for change in &changes {
            if let Change::Pressed(id, _) = change {
                self.in_hands = Some(*id);
            }
        }
        changes
    }

    fn came(&mut self, id: PadId, device: Device, changes: &mut Vec<Change>) {
        let is_gamepad = device.is_gamepad();
        if let Some(pad) = self.all.iter_mut().find(|pad| pad.id == id) {
            // The system says more of one that is there.
            pad.device = device;
            if is_gamepad && !pad.is_gamepad {
                pad.is_gamepad = true;
                changes.push(Change::Came(id));
            }
            return;
        }
        self.all.push(Pad {
            id,
            device,
            is_gamepad,
            buttons: Vec::new(),
            axes: Vec::new(),
            right: (0.0, 0.0),
        });
        if is_gamepad {
            changes.push(Change::Came(id));
        }
    }

    /// The system will not say what is released from now on: everything is.
    pub fn let_go(&mut self) {
        for pad in &mut self.all {
            release_all(pad, &mut Vec::new());
        }
    }

    pub fn any(&self) -> bool {
        self.all.iter().any(|pad| pad.is_gamepad)
    }

    /// The one that was pressed last, or else the first.
    pub fn in_hands(&self) -> Option<&Device> {
        let mut pads = self.all.iter().filter(|pad| pad.is_gamepad);
        let used = pads.clone().find(|pad| Some(pad.id) == self.in_hands);
        used.or_else(|| pads.next()).map(|pad| &pad.device)
    }

    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        let pads = self.all.iter().filter(|pad| pad.is_gamepad);
        pads.map(|pad| &pad.device)
    }

    pub fn device(&self, id: PadId) -> Option<&Device> {
        let pad = self.all.iter().find(|pad| pad.id == id);
        pad.map(|pad| &pad.device)
    }
}

fn release_all(pad: &mut Pad, changes: &mut Vec<Change>) {
    let mut held = std::mem::take(&mut pad.buttons);
    for control in std::mem::take(&mut pad.axes) {
        if !held.contains(&control) {
            held.push(control);
        }
    }
    changes.extend(held.into_iter().map(|c| Change::Released(pad.id, c)));
    if at_rest(std::mem::take(&mut pad.right)) != (0.0, 0.0) {
        changes.push(Change::RightStick(0.0, 0.0));
    }
}

#[cfg(test)]
mod tests;
