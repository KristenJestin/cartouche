//! The layouts of a player who changed nothing. Portrait and the DS in landscape are the mock-ups',
//! drawn for a phone of 360 by 800 points whose camera takes 24 at the top.

use super::Button::{A, B, L, R, Select, Start, X, Y};
use super::Side::{End, Middle, Start as Near};
use super::{Console, Hold, Layout, Part, Placed, Rect, Side};

const LEFT_TOP: (Side, Side) = (Near, Near);
const LEFT_BOTTOM: (Side, Side) = (Near, End);
const RIGHT_TOP: (Side, Side) = (End, Near);
const RIGHT_BOTTOM: (Side, Side) = (End, End);
const MIDDLE_TOP: (Side, Side) = (Middle, Near);
const MIDDLE_BOTTOM: (Side, Side) = (Middle, End);
const CENTRE: (Side, Side) = (Middle, Middle);

const GBA_RATIO: f32 = 160.0 / 240.0;
const DS_RATIO: f32 = 192.0 / 256.0;

pub(super) fn layout(console: Console, hold: Hold, area: (f32, f32)) -> Layout {
    match (console, hold) {
        (Console::Gba, Hold::Portrait) => gba_portrait(),
        (Console::Gba, Hold::Landscape) => gba_landscape(),
        (Console::Gba, Hold::HandsOff) => gba_hands_off(),
        (Console::Ds, Hold::Portrait) => ds_portrait(),
        (Console::Ds, Hold::Landscape) => ds_landscape(),
        (Console::Ds, Hold::HandsOff) => {
            let (beside, above) = (ds_beside(), ds_above());
            // A same width of screen is a same scale: both draw them 640 points wide.
            if beside.scale(area) >= above.scale(area) {
                beside
            } else {
                above
            }
        }
    }
}

fn put(part: Part, [x, y, width, height]: [f32; 4], near: (Side, Side)) -> Placed {
    Placed {
        part,
        place: Rect::new(x, y, width, height),
        near,
    }
}

fn button(button: super::Button, place: [f32; 4], near: (Side, Side)) -> Placed {
    put(Part::Button(button), place, near)
}

fn gba_portrait() -> Layout {
    Layout {
        banner: Some(GBA_RATIO),
        canvas: (360.0, 536.0),
        parts: vec![
            button(L, [16.0, 66.0, 112.0, 56.0], LEFT_TOP),
            button(R, [232.0, 66.0, 112.0, 56.0], RIGHT_TOP),
            put(Part::Menu, [156.0, 70.0, 48.0, 48.0], MIDDLE_TOP),
            put(Part::Dpad, [12.0, 212.0, 168.0, 168.0], LEFT_BOTTOM),
            button(A, [266.0, 232.0, 68.0, 68.0], RIGHT_BOTTOM),
            button(B, [202.0, 302.0, 68.0, 68.0], RIGHT_BOTTOM),
            button(Select, [100.0, 448.0, 72.0, 48.0], MIDDLE_BOTTOM),
            button(Start, [188.0, 448.0, 72.0, 48.0], MIDDLE_BOTTOM),
        ],
    }
}

/// The canvas is narrower than most phones, so that the game keeps the whole height beside a
/// camera: the buttons then cover its edges, and are see-through.
fn gba_landscape() -> Layout {
    Layout {
        banner: None,
        canvas: (720.0, 360.0),
        parts: vec![
            put(Part::Main, [90.0, 0.0, 540.0, 360.0], CENTRE),
            button(L, [12.0, 12.0, 104.0, 48.0], LEFT_TOP),
            put(Part::Dpad, [4.0, 126.0, 126.0, 126.0], LEFT_BOTTOM),
            button(Select, [12.0, 304.0, 72.0, 44.0], LEFT_BOTTOM),
            button(R, [604.0, 12.0, 104.0, 48.0], RIGHT_TOP),
            put(Part::Menu, [660.0, 72.0, 48.0, 48.0], RIGHT_TOP),
            button(A, [656.0, 142.0, 60.0, 60.0], RIGHT_BOTTOM),
            button(B, [594.0, 206.0, 60.0, 60.0], RIGHT_BOTTOM),
            button(Start, [636.0, 304.0, 72.0, 44.0], RIGHT_BOTTOM),
        ],
    }
}

fn gba_hands_off() -> Layout {
    Layout {
        banner: None,
        canvas: (1200.0, 800.0),
        parts: vec![
            put(Part::Main, [0.0, 0.0, 1200.0, 800.0], CENTRE),
            put(Part::Menu, [1160.0, 0.0, 40.0, 40.0], RIGHT_TOP),
        ],
    }
}

fn ds_portrait() -> Layout {
    Layout {
        banner: Some(DS_RATIO),
        canvas: (360.0, 506.0),
        parts: vec![
            put(Part::Second, [56.0, 8.0, 248.0, 186.0], MIDDLE_TOP),
            button(L, [4.0, 8.0, 48.0, 84.0], LEFT_TOP),
            button(R, [308.0, 8.0, 48.0, 84.0], RIGHT_TOP),
            put(Part::Swap, [4.0, 108.0, 48.0, 48.0], LEFT_TOP),
            put(Part::Menu, [308.0, 108.0, 48.0, 48.0], RIGHT_TOP),
            put(Part::Dpad, [16.0, 248.0, 156.0, 156.0], LEFT_BOTTOM),
            button(A, [296.0, 300.0, 52.0, 52.0], RIGHT_BOTTOM),
            button(B, [242.0, 354.0, 52.0, 52.0], RIGHT_BOTTOM),
            button(X, [242.0, 246.0, 52.0, 52.0], RIGHT_BOTTOM),
            button(Y, [188.0, 300.0, 52.0, 52.0], RIGHT_BOTTOM),
            button(Select, [104.0, 428.0, 68.0, 48.0], MIDDLE_BOTTOM),
            button(Start, [188.0, 428.0, 68.0, 48.0], MIDDLE_BOTTOM),
        ],
    }
}

fn ds_landscape() -> Layout {
    Layout {
        banner: None,
        canvas: (800.0, 360.0),
        parts: vec![
            put(Part::Main, [168.0, 12.0, 448.0, 336.0], CENTRE),
            put(Part::Second, [620.0, 12.0, 168.0, 126.0], RIGHT_TOP),
            button(L, [12.0, 12.0, 144.0, 48.0], LEFT_TOP),
            button(Select, [12.0, 76.0, 68.0, 44.0], LEFT_TOP),
            button(Start, [88.0, 76.0, 68.0, 44.0], LEFT_TOP),
            put(Part::Dpad, [12.0, 142.0, 144.0, 144.0], LEFT_BOTTOM),
            put(Part::Swap, [12.0, 304.0, 68.0, 44.0], LEFT_BOTTOM),
            button(R, [620.0, 146.0, 84.0, 48.0], RIGHT_TOP),
            put(Part::Menu, [716.0, 146.0, 72.0, 48.0], RIGHT_TOP),
            button(A, [732.0, 254.0, 48.0, 48.0], RIGHT_BOTTOM),
            button(B, [680.0, 304.0, 48.0, 48.0], RIGHT_BOTTOM),
            button(X, [680.0, 204.0, 48.0, 48.0], RIGHT_BOTTOM),
            button(Y, [628.0, 254.0, 48.0, 48.0], RIGHT_BOTTOM),
        ],
    }
}

/// The screens of the DS at a same size, side by side.
fn ds_beside() -> Layout {
    Layout {
        banner: None,
        canvas: (1288.0, 480.0),
        parts: vec![
            put(Part::Main, [0.0, 0.0, 640.0, 480.0], CENTRE),
            put(Part::Second, [648.0, 0.0, 640.0, 480.0], CENTRE),
            put(Part::Swap, [1200.0, 0.0, 40.0, 40.0], RIGHT_TOP),
            put(Part::Menu, [1248.0, 0.0, 40.0, 40.0], RIGHT_TOP),
        ],
    }
}

/// One above the other, in a window taller than wide.
fn ds_above() -> Layout {
    Layout {
        banner: None,
        canvas: (640.0, 968.0),
        parts: vec![
            put(Part::Main, [0.0, 0.0, 640.0, 480.0], CENTRE),
            put(Part::Second, [0.0, 488.0, 640.0, 480.0], CENTRE),
            put(Part::Swap, [552.0, 0.0, 40.0, 40.0], RIGHT_TOP),
            put(Part::Menu, [600.0, 0.0, 40.0, 40.0], RIGHT_TOP),
        ],
    }
}
