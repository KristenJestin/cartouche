//! The DS's stylus held by the right stick: it moves a mark over the touch screen, and a button
//! puts it down.

use cartouche_core::layout::Rect;
use rune::Live;

use crate::theme::{motion, size};

/// The touch screen, in its own pixels.
const SCREEN: (f32, f32) = (256.0, 192.0);
/// From one side to the other in a little more than a second, with the stick at its end.
const SPEED: f32 = 220.0;

pub(super) struct Pointer {
    /// Where the stick is pushed, from -1 to 1.
    pub stick: (f32, f32),
    at: (f32, f32),
    before: f64,
    /// The mark is seen until then.
    until: f64,
    is_shown: bool,
    /// The mark's place in the window, and whether it is seen.
    pub place: Live<[f32; 2]>,
    pub light: Live<f32>,
}

impl Default for Pointer {
    fn default() -> Pointer {
        Pointer {
            stick: (0.0, 0.0),
            at: (SCREEN.0 / 2.0, SCREEN.1 / 2.0),
            before: 0.0,
            until: 0.0,
            is_shown: false,
            place: Live::new([0.0, 0.0]),
            light: Live::new(0.0),
        }
    }
}

impl Pointer {
    /// The pixel under it.
    pub fn at(&self) -> (u8, u8) {
        (self.at.0 as u8, self.at.1 as u8)
    }

    /// Where the touch screen is shown now.
    pub fn place(&self, on: Option<Rect>) {
        let Some(on) = on else { return };
        self.place.set([
            on.x + self.at.0 / SCREEN.0 * on.width - size::POINTER / 2.0,
            on.y + self.at.1 / SCREEN.1 * on.height - size::POINTER / 2.0,
        ]);
    }

    /// Seen from the next image on, for a while.
    pub fn show(&mut self) {
        self.is_shown = true;
    }

    /// Called at each image; returns whether it moved.
    pub fn step(&mut self, now: f64, runs: bool, on: Option<Rect>) -> bool {
        // After a pause the first image only starts the clock again.
        let passed = (now - self.before).clamp(0.0, 0.05) as f32;
        self.before = now;
        let (x, y) = self.stick;
        let moves = runs && on.is_some() && (x, y) != (0.0, 0.0);
        if moves {
            // Slow near the centre, to aim.
            let speed = SPEED * x.hypot(y) * passed;
            self.at = (
                (self.at.0 + x * speed).clamp(0.0, SCREEN.0 - 1.0),
                (self.at.1 + y * speed).clamp(0.0, SCREEN.1 - 1.0),
            );
            self.place(on);
        }
        if moves || std::mem::take(&mut self.is_shown) {
            self.until = now + motion::POINTER;
        }
        self.light.set(if now < self.until { 1.0 } else { 0.0 });
        moves
    }
}
