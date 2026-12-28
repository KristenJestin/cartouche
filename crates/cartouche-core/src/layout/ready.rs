//! The ready-made layouts. Those with touch buttons are drawn for a phone of 360 by 800 points:
//! upright, its camera takes 24 at the top; on its side, 28 at one end.

use super::Button::{A, B, L, R, Select, Start, X, Y};
use super::Side::{End, Middle, Start as Near};
use super::{Console, Hold, Layout, Part, Placed, Placement, Rect, Side};

const LEFT_TOP: (Side, Side) = (Near, Near);
const LEFT_BOTTOM: (Side, Side) = (Near, End);
const RIGHT_TOP: (Side, Side) = (End, Near);
const RIGHT_BOTTOM: (Side, Side) = (End, End);
const MIDDLE_TOP: (Side, Side) = (Middle, Near);
const MIDDLE_BOTTOM: (Side, Side) = (Middle, End);
const CENTRE: (Side, Side) = (Middle, Middle);

const GBA_RATIO: f32 = 160.0 / 240.0;
const DS_RATIO: f32 = 192.0 / 256.0;

pub(super) fn layout(
    console: Console,
    hold: Hold,
    placement: Placement,
    area: (f32, f32),
) -> Layout {
    match (console, hold, placement) {
        (Console::Gba, Hold::Portrait, Placement::Higher) => gba_higher(),
        (Console::Gba, Hold::Portrait, _) => gba_portrait(),
        (Console::Gba, Hold::Landscape, Placement::FullHeight) => gba_full_height(),
        (Console::Gba, Hold::Landscape, _) => gba_landscape(),
        (Console::Ds, Hold::Portrait, Placement::Stylus) => ds_stylus(),
        (Console::Ds, Hold::Portrait, _) => ds_portrait(),
        (Console::Ds, Hold::Landscape, Placement::Balanced) => ds_balanced(),
        (Console::Ds, Hold::Landscape, Placement::SideBySide) => ds_side_by_side(),
        (Console::Ds, Hold::Landscape, _) => ds_landscape(),
        (console, Hold::HandsOff, _) => hands_off(console, area),
    }
}

/// Without touch buttons: what suits a phone when the area is as long as one, or a computer.
fn hands_off(console: Console, (width, height): (f32, f32)) -> Layout {
    /// Of a phone of 16 by 9 upright; on its side, a little more than a computer's screen.
    const LONG: (f32, f32) = (1.7, 1.9);
    let is_tall = height >= width * LONG.0;
    let is_wide = width >= height * LONG.1;
    match console {
        Console::Gba if is_tall => gba_phone_upright(),
        Console::Gba if is_wide => gba_phone_on_its_side(),
        Console::Gba => gba_computer(),
        Console::Ds if is_tall => ds_phone_upright(),
        Console::Ds if is_wide => ds_phone_on_its_side((width, height)),
        Console::Ds => {
            let (beside, above) = (ds_beside(), ds_above());
            // A same width of screen is a same scale: both draw them 640 points wide.
            if beside.scale((width, height)) >= above.scale((width, height)) {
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

fn upright(ratio: f32, canvas: (f32, f32), parts: Vec<Placed>) -> Layout {
    Layout {
        banner: Some(ratio),
        canvas,
        ends: 0.0,
        parts,
    }
}

fn on_its_side(parts: Vec<Placed>) -> Layout {
    Layout {
        banner: None,
        canvas: (800.0, 360.0),
        ends: 28.0,
        parts,
    }
}

fn no_buttons(canvas: (f32, f32), parts: Vec<Placed>) -> Layout {
    Layout {
        banner: None,
        canvas,
        ends: 0.0,
        parts,
    }
}

fn gba_portrait() -> Layout {
    let parts = vec![
        button(L, [8.0, 148.0, 144.0, 56.0], LEFT_BOTTOM),
        button(R, [208.0, 148.0, 144.0, 56.0], RIGHT_BOTTOM),
        put(Part::Dpad, [8.0, 228.0, 168.0, 168.0], LEFT_BOTTOM),
        button(A, [272.0, 238.0, 80.0, 80.0], RIGHT_BOTTOM),
        button(B, [196.0, 306.0, 69.33, 69.33], RIGHT_BOTTOM),
        button(Select, [60.0, 440.0, 72.0, 48.0], MIDDLE_BOTTOM),
        put(Part::Menu, [156.0, 440.0, 48.0, 48.0], MIDDLE_BOTTOM),
        button(Start, [228.0, 440.0, 72.0, 48.0], MIDDLE_BOTTOM),
    ];
    upright(GBA_RATIO, (360.0, 536.0), parts)
}

fn gba_higher() -> Layout {
    let parts = vec![
        button(L, [8.0, 24.0, 96.0, 56.0], LEFT_TOP),
        button(Select, [116.0, 28.0, 56.0, 48.0], MIDDLE_TOP),
        button(Start, [188.0, 28.0, 56.0, 48.0], MIDDLE_TOP),
        button(R, [256.0, 24.0, 96.0, 56.0], RIGHT_TOP),
        put(Part::Dpad, [8.0, 104.0, 184.0, 184.0], LEFT_TOP),
        button(A, [272.0, 122.0, 80.0, 80.0], RIGHT_TOP),
        button(B, [204.0, 204.0, 69.33, 69.33], RIGHT_TOP),
        put(Part::Menu, [156.0, 300.0, 48.0, 48.0], MIDDLE_TOP),
    ];
    upright(GBA_RATIO, (360.0, 536.0), parts)
}

/// The game at twice its size: six pixels of most phones for each of its own.
fn gba_landscape() -> Layout {
    on_its_side(vec![
        put(Part::Main, [160.0, 20.0, 480.0, 320.0], CENTRE),
        button(Select, [28.0, 20.0, 60.0, 40.0], LEFT_TOP),
        button(Start, [96.0, 20.0, 60.0, 40.0], LEFT_TOP),
        button(L, [28.0, 86.0, 80.0, 40.0], LEFT_TOP),
        put(Part::Dpad, [28.0, 220.0, 128.0, 128.0], LEFT_BOTTOM),
        put(Part::Menu, [712.0, 20.0, 60.0, 40.0], RIGHT_TOP),
        button(R, [692.0, 86.0, 80.0, 40.0], RIGHT_TOP),
        button(A, [696.0, 204.0, 76.0, 76.0], RIGHT_BOTTOM),
        button(B, [644.0, 284.0, 64.0, 64.0], RIGHT_BOTTOM),
    ])
}

fn gba_full_height() -> Layout {
    on_its_side(vec![
        put(Part::Main, [130.0, 0.0, 540.0, 360.0], CENTRE),
        button(Select, [28.0, 20.0, 60.0, 40.0], LEFT_TOP),
        button(Start, [28.0, 72.0, 60.0, 40.0], LEFT_TOP),
        button(L, [28.0, 128.0, 80.0, 40.0], LEFT_TOP),
        put(Part::Dpad, [28.0, 248.0, 100.0, 100.0], LEFT_BOTTOM),
        put(Part::Menu, [712.0, 20.0, 60.0, 40.0], RIGHT_TOP),
        button(R, [692.0, 128.0, 80.0, 40.0], RIGHT_TOP),
        button(A, [708.0, 212.0, 64.0, 64.0], RIGHT_BOTTOM),
        button(B, [676.0, 288.0, 56.0, 56.0], RIGHT_BOTTOM),
    ])
}

fn gba_phone_upright() -> Layout {
    let parts = vec![
        put(Part::Main, [0.0, 0.0, 360.0, 240.0], MIDDLE_TOP),
        put(Part::Menu, [304.0, 560.0, 48.0, 48.0], RIGHT_BOTTOM),
    ];
    no_buttons((360.0, 640.0), parts)
}

fn gba_phone_on_its_side() -> Layout {
    let parts = vec![
        put(Part::Main, [70.0, 0.0, 540.0, 360.0], CENTRE),
        put(Part::Menu, [624.0, 296.0, 48.0, 48.0], RIGHT_BOTTOM),
    ];
    no_buttons((680.0, 360.0), parts)
}

fn gba_computer() -> Layout {
    let parts = vec![
        put(Part::Main, [0.0, 0.0, 1200.0, 800.0], CENTRE),
        put(Part::Menu, [1160.0, 0.0, 40.0, 40.0], RIGHT_TOP),
    ];
    no_buttons((1200.0, 800.0), parts)
}

fn ds_portrait() -> Layout {
    let parts = vec![
        put(Part::Second, [64.0, 8.0, 232.0, 174.0], MIDDLE_TOP),
        put(Part::Swap, [8.0, 110.0, 48.0, 48.0], LEFT_TOP),
        put(Part::Menu, [304.0, 110.0, 48.0, 48.0], RIGHT_TOP),
        button(L, [8.0, 190.0, 128.0, 48.0], LEFT_BOTTOM),
        button(R, [224.0, 190.0, 128.0, 48.0], RIGHT_BOTTOM),
        put(Part::Dpad, [10.0, 250.0, 152.0, 152.0], LEFT_BOTTOM),
        button(A, [286.0, 288.0, 64.0, 64.0], RIGHT_BOTTOM),
        button(B, [238.0, 344.0, 56.0, 56.0], RIGHT_BOTTOM),
        button(X, [242.0, 250.0, 48.0, 48.0], RIGHT_BOTTOM),
        button(Y, [190.0, 300.0, 48.0, 48.0], RIGHT_BOTTOM),
        button(Select, [96.0, 424.0, 72.0, 48.0], MIDDLE_BOTTOM),
        button(Start, [192.0, 424.0, 72.0, 48.0], MIDDLE_BOTTOM),
    ];
    upright(DS_RATIO, (360.0, 506.0), parts)
}

fn ds_stylus() -> Layout {
    let parts = vec![
        put(Part::Second, [28.0, 8.0, 304.0, 228.0], MIDDLE_TOP),
        button(L, [8.0, 244.0, 104.0, 48.0], LEFT_BOTTOM),
        put(Part::Swap, [124.0, 244.0, 48.0, 48.0], MIDDLE_BOTTOM),
        put(Part::Menu, [188.0, 244.0, 48.0, 48.0], MIDDLE_BOTTOM),
        button(R, [248.0, 244.0, 104.0, 48.0], RIGHT_BOTTOM),
        put(Part::Dpad, [12.0, 304.0, 128.0, 128.0], LEFT_BOTTOM),
        button(A, [296.0, 342.0, 56.0, 56.0], RIGHT_BOTTOM),
        button(B, [250.0, 388.0, 48.0, 48.0], RIGHT_BOTTOM),
        button(X, [250.0, 304.0, 48.0, 48.0], RIGHT_BOTTOM),
        button(Y, [202.0, 346.0, 48.0, 48.0], RIGHT_BOTTOM),
        button(Select, [110.0, 434.0, 56.0, 48.0], MIDDLE_BOTTOM),
        button(Start, [182.0, 434.0, 56.0, 48.0], MIDDLE_BOTTOM),
    ];
    upright(DS_RATIO, (360.0, 506.0), parts)
}

/// The main screen takes the whole height.
fn ds_landscape() -> Layout {
    on_its_side(vec![
        put(Part::Main, [148.0, 0.0, 480.0, 360.0], CENTRE),
        put(Part::Second, [636.0, 8.0, 136.0, 102.0], RIGHT_TOP),
        put(Part::Menu, [28.0, 8.0, 54.0, 40.0], LEFT_TOP),
        put(Part::Swap, [90.0, 8.0, 54.0, 40.0], LEFT_TOP),
        button(Select, [28.0, 60.0, 54.0, 40.0], LEFT_TOP),
        button(Start, [90.0, 60.0, 54.0, 40.0], LEFT_TOP),
        button(L, [28.0, 126.0, 80.0, 40.0], LEFT_TOP),
        put(Part::Dpad, [28.0, 232.0, 116.0, 116.0], LEFT_BOTTOM),
        button(R, [692.0, 126.0, 80.0, 40.0], RIGHT_TOP),
        button(A, [712.0, 244.0, 60.0, 60.0], RIGHT_BOTTOM),
        button(B, [674.0, 296.0, 48.0, 48.0], RIGHT_BOTTOM),
        button(X, [674.0, 204.0, 48.0, 48.0], RIGHT_BOTTOM),
        button(Y, [632.0, 250.0, 48.0, 48.0], RIGHT_BOTTOM),
    ])
}

fn ds_balanced() -> Layout {
    on_its_side(vec![
        put(Part::Main, [148.0, 8.0, 376.0, 282.0], MIDDLE_TOP),
        put(Part::Second, [528.0, 8.0, 192.0, 144.0], RIGHT_TOP),
        button(L, [28.0, 8.0, 52.0, 40.0], LEFT_TOP),
        button(Select, [28.0, 60.0, 52.0, 40.0], LEFT_TOP),
        put(Part::Swap, [28.0, 112.0, 52.0, 40.0], LEFT_TOP),
        put(Part::Dpad, [28.0, 232.0, 116.0, 116.0], LEFT_BOTTOM),
        button(R, [724.0, 8.0, 48.0, 40.0], RIGHT_TOP),
        button(Start, [724.0, 60.0, 48.0, 40.0], RIGHT_TOP),
        put(Part::Menu, [724.0, 112.0, 48.0, 40.0], RIGHT_TOP),
        button(A, [704.0, 234.0, 68.0, 68.0], RIGHT_BOTTOM),
        button(B, [658.0, 292.0, 56.0, 56.0], RIGHT_BOTTOM),
        button(X, [658.0, 188.0, 56.0, 56.0], RIGHT_BOTTOM),
        button(Y, [606.0, 240.0, 56.0, 56.0], RIGHT_BOTTOM),
    ])
}

fn ds_side_by_side() -> Layout {
    on_its_side(vec![
        put(Part::Main, [108.0, 8.0, 288.0, 216.0], MIDDLE_TOP),
        put(Part::Second, [404.0, 8.0, 288.0, 216.0], MIDDLE_TOP),
        put(Part::Swap, [36.0, 24.0, 48.0, 48.0], LEFT_TOP),
        button(Select, [28.0, 84.0, 72.0, 48.0], LEFT_BOTTOM),
        button(L, [28.0, 144.0, 72.0, 64.0], LEFT_BOTTOM),
        put(Part::Dpad, [44.0, 232.0, 116.0, 116.0], LEFT_BOTTOM),
        put(Part::Menu, [716.0, 24.0, 48.0, 48.0], RIGHT_TOP),
        button(Start, [700.0, 84.0, 72.0, 48.0], RIGHT_BOTTOM),
        button(R, [700.0, 144.0, 72.0, 64.0], RIGHT_BOTTOM),
        button(A, [708.0, 254.0, 64.0, 64.0], RIGHT_BOTTOM),
        button(B, [654.0, 296.0, 52.0, 52.0], RIGHT_BOTTOM),
        button(X, [656.0, 232.0, 48.0, 48.0], RIGHT_BOTTOM),
        button(Y, [602.0, 262.0, 48.0, 48.0], RIGHT_BOTTOM),
    ])
}

/// Both screens as wide as the phone, and nothing under a thumb.
fn ds_phone_upright() -> Layout {
    let parts = vec![
        put(Part::Main, [0.0, 0.0, 360.0, 270.0], MIDDLE_TOP),
        put(Part::Second, [0.0, 278.0, 360.0, 270.0], MIDDLE_TOP),
        put(Part::Swap, [8.0, 560.0, 48.0, 48.0], LEFT_BOTTOM),
        put(Part::Menu, [304.0, 560.0, 48.0, 48.0], RIGHT_BOTTOM),
    ];
    no_buttons((360.0, 640.0), parts)
}

/// The main screen takes the whole height, the other one what is left of the width.
fn ds_phone_on_its_side((width, height): (f32, f32)) -> Layout {
    let second = (width / height * 360.0 - 488.0).clamp(256.0, 312.0);
    let right = 488.0 + second;
    let parts = vec![
        put(Part::Main, [0.0, 0.0, 480.0, 360.0], CENTRE),
        put(
            Part::Second,
            [488.0, 0.0, second, second * DS_RATIO],
            MIDDLE_TOP,
        ),
        put(Part::Swap, [488.0, 296.0, 48.0, 48.0], MIDDLE_BOTTOM),
        put(Part::Menu, [right - 76.0, 296.0, 48.0, 48.0], MIDDLE_BOTTOM),
    ];
    no_buttons((right, 360.0), parts)
}

/// The screens of the DS at a same size, side by side.
fn ds_beside() -> Layout {
    let parts = vec![
        put(Part::Main, [0.0, 0.0, 640.0, 480.0], CENTRE),
        put(Part::Second, [648.0, 0.0, 640.0, 480.0], CENTRE),
        put(Part::Swap, [1200.0, 0.0, 40.0, 40.0], RIGHT_TOP),
        put(Part::Menu, [1248.0, 0.0, 40.0, 40.0], RIGHT_TOP),
    ];
    no_buttons((1288.0, 480.0), parts)
}

/// One above the other, in a window taller than wide.
fn ds_above() -> Layout {
    let parts = vec![
        put(Part::Main, [0.0, 0.0, 640.0, 480.0], CENTRE),
        put(Part::Second, [0.0, 488.0, 640.0, 480.0], CENTRE),
        put(Part::Swap, [552.0, 0.0, 40.0, 40.0], RIGHT_TOP),
        put(Part::Menu, [600.0, 0.0, 40.0, 40.0], RIGHT_TOP),
    ];
    no_buttons((640.0, 968.0), parts)
}
