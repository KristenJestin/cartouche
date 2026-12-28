//! The buttons over a game, each an element of its own made of sprites, and what is on the grid of
//! their squares.
//!
//! Each sprite is made once for a window. What is held only changes which of them are seen, by
//! [`Live`] values: nothing builds the view again.

use std::cell::RefCell;
use std::collections::HashMap;

use cartouche_core::layout::{Button, Part, Placement, Rect};
use rune::{El, ImageFilter, Live, Pixels, el, text};

use super::Play;
use super::sprites::{self, CROSSES, Drawn, GLOW, LIP, Mark, Shape, Sprite};
use crate::palette::{KeyColours, Rgb};
use crate::strings;
use crate::theme::{colour, type_};

/// The squares everything is drawn with: a whole number of the screen's pixels each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Grid {
    scale: f32,
    /// Points to a square.
    pub unit: f32,
}

impl Grid {
    /// How many squares there are to the short side of a phone.
    const SHORT: f32 = 135.0;
    /// Points: on a larger screen the squares stay fine enough for an icon.
    const MOST: f32 = 3.1;

    pub fn new(window: (f32, f32), scale: f32) -> Grid {
        let points = (window.0.min(window.1) / Grid::SHORT).min(Grid::MOST);
        Grid {
            scale,
            unit: (points * scale).round().max(1.0) / scale,
        }
    }

    /// The side of a cell of a small drawing.
    pub fn fine(&self) -> f32 {
        (self.scale * 1.2).round().max(1.0) / self.scale
    }

    pub fn squares(&self, points: f32) -> usize {
        (points / self.unit).round().max(1.0) as usize
    }

    /// On a whole pixel of the screen.
    pub fn snap(&self, at: f32) -> f32 {
        (at * self.scale).round() / self.scale
    }

    /// `squares` in the middle of a side, from its start.
    fn middle(&self, start: f32, side: f32, squares: usize) -> f32 {
        self.snap(start + (side - squares as f32 * self.unit) / 2.0) - start
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Which {
    Button(Shape, usize, usize, KeyColours, Drawn),
    Cross(usize, usize),
    /// Its ends in hundredths.
    Seam(usize, bool, [i32; 2], Rgb),
    Mark(Mark, Rgb),
    Miniature(Placement),
}

/// The sprites already made for this window.
#[derive(Default)]
pub(super) struct Sheet(RefCell<HashMap<Which, Pixels>>);

impl Sheet {
    fn get(&self, which: Which, make: impl FnOnce() -> Sprite) -> Pixels {
        let mut made = self.0.borrow_mut();
        let sprite = made.entry(which).or_insert_with(|| {
            let sprite = make();
            Pixels::from_rgba(sprite.width as u32, sprite.height as u32, sprite.rgba)
        });
        sprite.clone()
    }

    /// The window is another one: its sprites have other sizes.
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

/// An image over an element, from a point of it, `squares` large.
fn image(pixels: &Pixels, (x, y): (f32, f32), squares: (usize, usize), unit: f32) -> El {
    el().absolute(x, y)
        .size(squares.0 as f32 * unit, squares.1 as f32 * unit)
        .pixels(pixels)
        .image_filter(ImageFilter::Nearest)
        .inert()
}

impl Play {
    /// The face of a button and its side, at a point of what holds it.
    pub(super) fn sprite(
        &self,
        grid: Grid,
        shape: Shape,
        size: (usize, usize),
        colours: KeyColours,
        drawn: Drawn,
        at: (f32, f32),
    ) -> El {
        let held = self.palette.keys().held;
        let which = Which::Button(shape, size.0, size.1, colours, drawn);
        let pixels = self.sheet.get(which, || {
            sprites::button(shape, size, &colours, held, drawn)
        });
        around(&pixels, grid, size, at)
    }

    fn cross(&self, grid: Grid, side: usize, ways: usize, at: (f32, f32)) -> El {
        let keys = self.palette.keys();
        let pixels = self.sheet.get(Which::Cross(side, ways), || {
            sprites::cross_button(side, &keys.low, &keys, ways)
        });
        around(&pixels, grid, (side, side), at)
    }

    /// An icon in the middle of a place of what holds it, itself at a point of the window.
    pub(super) fn mark(
        &self,
        grid: Grid,
        mark: Mark,
        ink: Rgb,
        holder: (f32, f32),
        place: Rect,
    ) -> El {
        let sprite = mark.drawn(ink);
        let size = (sprite.width, sprite.height);
        let pixels = self.sheet.get(Which::Mark(mark, ink), || sprite);
        let at = (
            place.x + grid.middle(holder.0 + place.x, place.width, size.0),
            place.y + grid.middle(holder.1 + place.y, place.height, size.1),
        );
        image(&pixels, at, size, grid.unit)
    }

    /// Squares of a colour over a whole place, that go away from one side to the other.
    /// `is_across`: from left to right.
    pub(super) fn seam(
        &self,
        grid: Grid,
        place: Rect,
        is_across: bool,
        ends: (f32, f32),
        ink: Rgb,
    ) -> El {
        let long = if is_across { place.width } else { place.height };
        let depth = grid.squares(long);
        let hundredths = [ends.0, ends.1].map(|end| (end * 100.0) as i32);
        let pixels = self
            .sheet
            .get(Which::Seam(depth, is_across, hundredths, ink), || {
                sprites::seam(depth, is_across, ends, ink)
            });
        let long = depth as f32 * grid.unit;
        let repeat = 8.0 * grid.unit;
        let (size, tile) = if is_across {
            ((long, place.height), [long, repeat])
        } else {
            ((place.width, long), [repeat, long])
        };
        el().absolute(grid.snap(place.x), grid.snap(place.y))
            .size(size.0, size.1)
            .pixels_tile(&pixels, tile)
            .image_filter(ImageFilter::Nearest)
            .inert()
    }

    pub(super) fn miniature(&self, placement: Placement, make: impl FnOnce() -> Sprite) -> Pixels {
        self.sheet.get(Which::Miniature(placement), make)
    }

    /// A button, the cross, the menu or the swap: nothing else is drawn here.
    pub(super) fn touched(&self, grid: Grid, part: Part, place: Rect) -> El {
        let keys = self.palette.keys();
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
                        self.cross(grid, side, ways, at)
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
                    .child(self.sprite(grid, Shape::Block, size, keys.dim, Drawn::Up, at))
                    .child(self.mark(grid, mark, keys.dim.ink, (place.x, place.y), face));
            }
            Part::Button(button) => button,
            Part::Main | Part::Second => return el(),
        };
        let (key, name, colours) = match button {
            Button::A => ("a", "A", keys.light),
            Button::B => ("b", "B", keys.mid),
            Button::X => ("x", "X", keys.low),
            Button::Y => ("y", "Y", keys.low),
            Button::L => ("l", "L", keys.low),
            Button::R => ("r", "R", keys.low),
            Button::Start => ("start", strings::START_BUTTON, keys.dim),
            // The directions are the cross's: a layout never holds them.
            _ => ("select", strings::SELECT_BUTTON, keys.dim),
        };
        let is_face = matches!(button, Button::A | Button::B | Button::X | Button::Y);
        let shape = if is_face { Shape::Round } else { Shape::Block };
        // The names are large where the button is.
        let letters = match button {
            Button::Start | Button::Select => 14.0 * (place.height / 40.0).min(1.15),
            _ => place.height * 0.45,
        };
        let layer = |drawn: Drawn, ink: Rgb, light: &Live<f32>| {
            let lower = if drawn == Drawn::Held { grid.unit } else { 0.0 };
            el().absolute(0.0, 0.0)
                .size(place.width, place.height)
                .inert()
                .live_opacity(light)
                .child(self.sprite(grid, shape, size, colours, drawn, at))
                .child(
                    el().absolute(face.x, face.y + lower)
                        .size(face.width, face.height)
                        .center()
                        .child(
                            text(name)
                                .font(type_::touch(letters))
                                .color(colour::rgb(ink)),
                        ),
                )
        };
        let (rest, held) = self.lights.of(button);
        holder(key, name)
            .child(layer(Drawn::Up, colours.ink, rest))
            .child(layer(Drawn::Held, keys.light.ink, held))
    }
}

/// A sprite whose face starts at a point: its glow is around.
fn around(pixels: &Pixels, grid: Grid, size: (usize, usize), at: (f32, f32)) -> El {
    let glow = GLOW as f32 * grid.unit;
    image(
        pixels,
        (at.0 - glow, at.1 - glow),
        (size.0 + 2 * GLOW, size.1 + LIP + 2 * GLOW),
        grid.unit,
    )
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
