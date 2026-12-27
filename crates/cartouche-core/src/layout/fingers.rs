//! What the fingers on a layout hold.

use super::{Button, Fitted, Part, Rect, stylus};

/// A finger this near a button presses it: thumbs do not look where they land.
const REACH: f32 = 10.0;
/// The middle of the d-pad presses nothing, in shares of its size.
const DPAD_REST: f32 = 0.09;
/// A direction counts up to 67.5 degrees away from it, which leaves 45 to each diagonal.
const DPAD_WIDE: f32 = 0.414_213_57;

/// What a finger does until it is lifted: decided where it lands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    /// Presses the button under it, and the next one when it slides.
    Press,
    /// Leads the d-pad, even once it slid out of it.
    Dpad,
    /// Is the stylus, kept on the edge once it left the screen.
    Stylus,
    /// Waits to be lifted where it landed.
    Tap(Tap),
}

/// What a finger does by being lifted, not by staying.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    Menu,
    Swap,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: u64,
    role: Role,
    at: (f32, f32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub buttons: Vec<Button>,
    /// In pixels of the DS's touch screen.
    pub stylus: Option<(u8, u8)>,
}

/// The fingers on the screen, by the number the system gives each.
#[derive(Default)]
pub struct Fingers(Vec<Finger>);

impl Fingers {
    /// `touch`: where the DS's touch screen is shown.
    pub fn down(&mut self, id: u64, at: (f32, f32), on: &Fitted, touch: Option<Rect>) {
        self.cancel(id);
        let on_touch = touch.is_some_and(|screen| screen.distance(at) == 0.0);
        // The edge of the touch screen belongs to the stylus, not to the button near it.
        let reach = if on_touch { 0.0 } else { REACH };
        let role = match part_near(on, at, reach) {
            Some(Part::Dpad) => Role::Dpad,
            Some(Part::Menu) => Role::Tap(Tap::Menu),
            Some(Part::Swap) => Role::Tap(Tap::Swap),
            Some(Part::Button(_)) => Role::Press,
            _ if on_touch => {
                // The DS has one stylus: another finger there does nothing.
                if self.0.iter().any(|f| f.role == Role::Stylus) {
                    return;
                }
                Role::Stylus
            }
            _ => Role::Press,
        };
        self.0.push(Finger { id, role, at });
    }

    pub fn moved(&mut self, id: u64, at: (f32, f32)) {
        if let Some(finger) = self.0.iter_mut().find(|f| f.id == id) {
            finger.at = at;
        }
    }

    /// The finger was lifted, wherever it is by then.
    pub fn up(&mut self, id: u64, at: (f32, f32), on: &Fitted) -> Option<Tap> {
        let finger = self.0.iter().position(|f| f.id == id)?;
        let Role::Tap(tap) = self.0.remove(finger).role else {
            return None;
        };
        let part = match tap {
            Tap::Menu => Part::Menu,
            Tap::Swap => Part::Swap,
        };
        (part_at(on, at) == Some(part)).then_some(tap)
    }

    /// The system took the finger away: it did nothing.
    pub fn cancel(&mut self, id: u64) {
        self.0.retain(|f| f.id != id);
    }

    /// Nothing is held any more. A finger still on the screen does nothing until it is lifted:
    /// what is under it changed.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn held(&self, on: &Fitted, touch: Option<Rect>) -> Held {
        let mut held = Held::default();
        for finger in &self.0 {
            match finger.role {
                Role::Press => match part_at(on, finger.at) {
                    Some(Part::Button(button)) => held.buttons.push(button),
                    Some(Part::Dpad) => directions(on, finger.at, &mut held.buttons),
                    _ => {}
                },
                Role::Dpad => directions(on, finger.at, &mut held.buttons),
                Role::Stylus => held.stylus = touch.map(|screen| stylus(screen, finger.at)),
                Role::Tap(_) => {}
            }
        }
        held
    }
}

fn part_at(on: &Fitted, at: (f32, f32)) -> Option<Part> {
    part_near(on, at, REACH)
}

/// The button or the d-pad at a point or, near several, the nearest.
fn part_near(on: &Fitted, at: (f32, f32), reach: f32) -> Option<Part> {
    let centre = |place: &Rect| {
        let (x, y) = place.centre();
        (at.0 - x).hypot(at.1 - y)
    };
    on.parts
        .iter()
        .filter(|(part, place)| !part.is_screen() && place.distance(at) <= reach)
        .min_by(|(_, a), (_, b)| {
            let near = |r: &Rect| (r.distance(at), centre(r));
            let (a, b) = (near(a), near(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
        .map(|(part, _)| *part)
}

fn directions(on: &Fitted, at: (f32, f32), held: &mut Vec<Button>) {
    let Some(pad) = on.place(Part::Dpad) else {
        return;
    };
    let (x, y) = pad.centre();
    let (dx, dy) = (at.0 - x, at.1 - y);
    if dx.hypot(dy) < pad.width * DPAD_REST {
        return;
    }
    if dx.abs() > dy.abs() * DPAD_WIDE {
        held.push(if dx > 0.0 {
            Button::Right
        } else {
            Button::Left
        });
    }
    if dy.abs() > dx.abs() * DPAD_WIDE {
        held.push(if dy > 0.0 { Button::Down } else { Button::Up });
    }
}
