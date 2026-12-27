//! Where the screens and the buttons of a game are, as data.
//!
//! A [`Layout`] is a drawing: a canvas and what is placed on it. [`Layout::fit`] puts it on a real
//! screen, whatever its size, and [`Fingers`] says what the fingers on it hold. An editor of
//! layouts only changes the drawing.

mod fingers;
mod standard;

pub use fingers::{Fingers, Held, Tap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Console {
    Gba,
    Ds,
}

/// How the player holds the game. Each has its own layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Portrait,
    Landscape,
    /// Without touch buttons: a keyboard or a gamepad.
    HandsOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    A,
    B,
    X,
    Y,
    L,
    R,
    Start,
    Select,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The largest screen, the only one of the GBA. The DS shows its top screen there, unless the
    /// player swapped the two.
    Main,
    /// The other screen of the DS.
    Second,
    /// Never one of the four directions: they are the [`Part::Dpad`].
    Button(Button),
    Dpad,
    Menu,
    /// Swaps the two screens of the DS.
    Swap,
}

impl Part {
    pub fn is_screen(self) -> bool {
        matches!(self, Part::Main | Part::Second)
    }
}

/// Which side of the real screen a part stays near when that screen is not shaped as the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Left, or top.
    Start,
    Middle,
    /// Right, or bottom.
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// How far a point is from the rectangle; 0 inside.
    fn distance(&self, (x, y): (f32, f32)) -> f32 {
        let dx = (self.x - x).max(x - self.right()).max(0.0);
        let dy = (self.y - y).max(y - self.bottom()).max(0.0);
        dx.hypot(dy)
    }
}

/// A part on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub part: Part,
    pub place: Rect,
    /// Across, then down.
    pub near: (Side, Side),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The main screen's height over its width when it takes the whole width at the top; the
    /// canvas is then what is under it. `None`: the main screen is on the canvas.
    pub banner: Option<f32>,
    /// The size the places were drawn for, in points.
    pub canvas: (f32, f32),
    /// What comes last is above the others.
    pub parts: Vec<Placed>,
}

/// The banner leaves at least this share of the height to what is under it.
const BANNER_MOST: f32 = 0.6;

impl Layout {
    /// The layout a player who changed nothing gets, in an area of this size.
    pub fn standard(console: Console, hold: Hold, area: (f32, f32)) -> Layout {
        standard::layout(console, hold, area)
    }

    /// Puts the layout in `area`: the screen without what the camera and the system's bars cover.
    pub fn fit(&self, area: Rect) -> Fitted {
        let mut parts = Vec::with_capacity(self.parts.len() + 1);
        let mut rest = area;
        if let Some(ratio) = self.banner {
            let height = (area.width * ratio).min(area.height * BANNER_MOST);
            let width = height / ratio;
            let x = area.x + (area.width - width) / 2.0;
            parts.push((Part::Main, Rect::new(x, area.y, width, height)));
            rest.y += height;
            rest.height -= height;
        }
        let scale = self.scale((rest.width, rest.height));
        for Placed { part, place, near } in &self.parts {
            let place = Rect {
                x: rest.x + along(near.0, place.x, self.canvas.0, rest.width, scale),
                y: rest.y + along(near.1, place.y, self.canvas.1, rest.height, scale),
                width: place.width * scale,
                height: place.height * scale,
            };
            parts.push((*part, place));
        }
        Fitted { parts }
    }

    /// The canvas is as large as it can be, and whole.
    fn scale(&self, (width, height): (f32, f32)) -> f32 {
        (width / self.canvas.0).min(height / self.canvas.1).max(0.0)
    }
}

/// Where a coordinate of the canvas falls along one side of the real screen.
fn along(near: Side, at: f32, canvas: f32, real: f32, scale: f32) -> f32 {
    let spare = real - canvas * scale;
    at * scale
        + match near {
            Side::Start => 0.0,
            Side::Middle => spare / 2.0,
            Side::End => spare,
        }
}

/// A layout on a real screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fitted {
    /// What comes last is above the others.
    pub parts: Vec<(Part, Rect)>,
}

impl Fitted {
    pub fn place(&self, part: Part) -> Option<Rect> {
        self.parts.iter().find(|(p, _)| *p == part).map(|(_, r)| *r)
    }
}

/// The pixel of the DS's touch screen under a point, `screen` being where it is shown. A point
/// beside it gives the nearest pixel of its edge.
pub fn stylus(screen: Rect, (x, y): (f32, f32)) -> (u8, u8) {
    let pixel = |at: f32, from: f32, size: f32, count: f32| {
        ((at - from) / size * count).floor().clamp(0.0, count - 1.0) as u8
    };
    (
        pixel(x, screen.x, screen.width, 256.0),
        pixel(y, screen.y, screen.height, 192.0),
    )
}

#[cfg(test)]
mod tests;
