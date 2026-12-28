//! The buttons over a game, each an element of its own made of sprites.
//!
//! Each sprite is made once for a window. What is held only changes which of them are seen, by
//! [`Live`] values: nothing builds the view again.

use cartouche_core::layout::{Button, Part, Rect};
use cartouche_input::Action;
use rune::{El, Live, el};

use super::Play;
use crate::brush::Brush;
use crate::palette::{KeyColours, Rgb};
use crate::sprites::{self, CROSSES, Drawn, Mark, Shape};
use crate::strings;

impl Play {
    /// A button, the cross, the menu or the swap: nothing else is drawn here.
    pub(super) fn touched(&self, brush: Brush, part: Part, place: Rect) -> El {
        let (grid, keys) = (brush.grid, self.palette.keys());
        let size = (grid.squares(place.width), grid.squares(place.height));
        let at = (
            grid.middle(place.x, place.width, size.0),
            grid.middle(place.y, place.height, size.1),
        );
        let face = Rect::new(
            at.0,
            at.1,
            size.0 as f32 * grid.unit,
            size.1 as f32 * grid.unit,
        );
        let holder = |key: &'static str, name: &'static str| {
            el().key(key)
                .absolute(place.x, place.y)
                .size(place.width, place.height)
                .role("button")
                .label(name)
        };
        let button = match part {
            Part::Dpad => {
                let side = size.0;
                return el()
                    .key("dpad")
                    .absolute(place.x, place.y)
                    .size(place.width, place.height)
                    .children((0..CROSSES).map(|ways| {
                        brush
                            .cross(side, ways, at)
                            .live_opacity(&self.lights.cross[ways])
                    }));
            }
            Part::Menu | Part::Swap => {
                let (key, name, mark) = if part == Part::Menu {
                    ("menu", strings::MENU, Mark::Menu)
                } else {
                    ("swap", strings::SWAP_SCREENS, Mark::Swap)
                };
                return holder(key, name)
                    .child(brush.sprite(Shape::Block, size, keys.dim, Drawn::Up, at))
                    .child(brush.mark(mark, keys.dim.ink, (place.x, place.y), face));
            }
            Part::Button(button) => button,
            Part::Main | Part::Second => return el(),
        };
        let (key, colours) = match button {
            Button::A => ("a", keys.light),
            Button::B => ("b", keys.mid),
            Button::X => ("x", keys.low),
            Button::Y => ("y", keys.low),
            Button::L => ("l", keys.low),
            Button::R => ("r", keys.low),
            Button::Start => ("start", keys.dim),
            // The directions are the cross's: a layout never holds them.
            _ => ("select", keys.dim),
        };
        let layer = |drawn: Drawn, ink: Rgb, light: &Live<f32>| {
            let colours = KeyColours { ink, ..colours };
            brush
                .console(button, (place.width, place.height), face, colours, drawn)
                .live_opacity(light)
        };
        let (rest, held) = self.lights.of(button);
        holder(key, strings::action(Action::Button(button)))
            .child(layer(Drawn::Up, colours.ink, rest))
            .child(layer(Drawn::Held, keys.light.ink, held))
    }
}

/// What is seen of the buttons, from 0 to 1.
pub(super) struct Lights {
    /// Each button at rest, then held.
    buttons: Vec<(Button, Live<f32>, Live<f32>)>,
    /// Each image of the cross.
    cross: [Live<f32>; CROSSES],
}

const BUTTONS: [Button; 8] = {
    use Button::*;
    [A, B, X, Y, L, R, Start, Select]
};

impl Lights {
    pub fn new() -> Lights {
        let at_rest = |button| (button, Live::new(1.0), Live::new(0.0));
        Lights {
            buttons: BUTTONS.map(at_rest).into(),
            cross: std::array::from_fn(|ways| Live::new(if ways == 0 { 1.0 } else { 0.0 })),
        }
    }

    fn of(&self, button: Button) -> (&Live<f32>, &Live<f32>) {
        let light = self.buttons.iter().find(|(b, ..)| *b == button);
        let (_, rest, held) = light.expect("every button has its light");
        (rest, held)
    }

    pub fn show(&self, held: &[Button]) {
        let light = |is_seen| if is_seen { 1.0 } else { 0.0 };
        for (button, rest, lit) in &self.buttons {
            let is_held = held.contains(button);
            rest.set(light(!is_held));
            lit.set(light(is_held));
        }
        let shown = sprites::cross(held);
        for (ways, image) in self.cross.iter().enumerate() {
            image.set(light(ways == shown));
        }
    }
}
