//! What draws in pixels on every screen but the home: the grid of the squares, the sprites already
//! made, and the button with its icon and its name.

use std::cell::RefCell;
use std::collections::HashMap;

use cartouche_core::layout::{Button as Console, Placement, Rect};
use cartouche_input::Action;
use rune::{El, ImageFilter, Pixels, Tx, el, text};

use crate::home::State;
use crate::palette::{KeyColours, Keys, Palette, Rgb};
use crate::sprites::{self, Drawn, GLOW, LIP, Mark, Shape, Sprite};
use crate::strings;
use crate::theme::{colour, type_};

/// The squares everything is drawn with: a whole number of the screen's pixels each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grid {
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

    /// The nearest whole number of squares, in points.
    pub fn whole(&self, points: f32) -> f32 {
        self.squares(points) as f32 * self.unit
    }

    pub fn squares(&self, points: f32) -> usize {
        (points / self.unit).round().max(1.0) as usize
    }

    /// On a whole pixel of the screen.
    pub fn snap(&self, at: f32) -> f32 {
        (at * self.scale).round() / self.scale
    }

    /// `squares` in the middle of a side, from its start.
    pub fn middle(&self, start: f32, side: f32, squares: usize) -> f32 {
        self.snap(start + (side - squares as f32 * self.unit) / 2.0) - start
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Which {
    Button(Shape, usize, usize, KeyColours, Drawn),
    /// Its side, which of its arms are held.
    Cross(usize, usize, Keys),
    /// Its ends in hundredths.
    Seam(usize, bool, [i32; 2], Rgb),
    Mark(Mark, Rgb),
    Miniature(Placement),
}

/// The sprites already made for this window.
#[derive(Default)]
pub(crate) struct Sheet(RefCell<HashMap<Which, Pixels>>);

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

/// What a screen draws with.
#[derive(Clone, Copy)]
pub(crate) struct Brush<'a> {
    pub grid: Grid,
    pub palette: Palette,
    pub sheet: &'a Sheet,
    /// What the keyboard or the gamepad is on: the light goes to it.
    pub focused: Option<&'a str>,
}

pub(crate) type Press = Box<dyn Fn(&mut State, &mut Tx)>;

/// A button with an icon and a name.
pub(crate) struct Button {
    pub key: String,
    pub mark: Option<Mark>,
    pub name: String,
    /// What a reader says, when it is not the name.
    pub label: Option<String>,
    /// Beside the name, where there is room.
    pub hint: Option<String>,
    /// Under the name.
    pub under: Option<String>,
    /// The one light button, while the focus is seen on no other.
    pub is_main: bool,
    pub is_off: bool,
    pub press: Press,
}

impl Button {
    pub fn new(
        key: impl Into<String>,
        mark: Mark,
        name: impl Into<String>,
        press: impl Fn(&mut State, &mut Tx) + 'static,
    ) -> Button {
        Button {
            key: key.into(),
            mark: Some(mark),
            name: name.into(),
            label: None,
            hint: None,
            under: None,
            is_main: false,
            is_off: false,
            press: Box::new(press),
        }
    }

    pub fn main(self) -> Button {
        Button {
            is_main: true,
            ..self
        }
    }

    /// Its icon alone: the name is only said.
    pub fn alone(self) -> Button {
        Button {
            label: Some(self.name),
            name: String::new(),
            ..self
        }
    }
}

const ICON: usize = 11;
const GAP: f32 = 7.0;
/// As high as a button is on every screen.
pub(crate) const HIGH: f32 = 52.0;

fn name_width(name: &str) -> f32 {
    rune::text::measure(name, &[], type_::ROW, None).0.ceil()
}

impl Brush<'_> {
    /// As wide as a button needs at least for its icon and its name.
    pub fn least(&self, name: &str) -> f32 {
        3.0 * GAP + ICON as f32 * self.grid.unit + name_width(name)
    }

    /// As wide as a button is wanted, when there is room.
    pub fn wanted(&self, name: &str) -> f32 {
        self.grid.whole(self.least(name) + 24.0)
    }

    /// Whether the light is on this button, while nothing else of the screen has it.
    pub fn is_lit(&self, key: &str, is_main: bool) -> bool {
        self.focused == Some(key) || is_main && self.focused.is_none()
    }

    /// The face of a button and its side, at a point of what holds it.
    pub fn sprite(
        &self,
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
        around(&pixels, self.grid, size, at)
    }

    pub fn cross(&self, side: usize, ways: usize, at: (f32, f32)) -> El {
        let keys = self.palette.keys();
        let pixels = self.sheet.get(Which::Cross(side, ways, keys), || {
            sprites::cross_button(side, &keys.low, &keys, ways)
        });
        around(&pixels, self.grid, (side, side), at)
    }

    /// An icon in the middle of a place of what holds it, itself at a point of the window.
    pub fn mark(&self, mark: Mark, ink: Rgb, holder: (f32, f32), place: Rect) -> El {
        let grid = self.grid;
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
    pub fn seam(&self, place: Rect, is_across: bool, ends: (f32, f32), ink: Rgb) -> El {
        let grid = self.grid;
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

    pub fn miniature(&self, placement: Placement, make: impl FnOnce() -> Sprite) -> Pixels {
        self.sheet.get(Which::Miniature(placement), make)
    }

    /// A button of the console with its name, in a place as large as it.
    pub fn console(
        &self,
        button: Console,
        (width, height): (f32, f32),
        face: Rect,
        colours: KeyColours,
        drawn: Drawn,
    ) -> El {
        let is_face = matches!(button, Console::A | Console::B | Console::X | Console::Y);
        let shape = if is_face { Shape::Round } else { Shape::Block };
        // The names are large where the button is.
        let letters = match button {
            Console::Start | Console::Select => 14.0 * (height / 40.0).min(1.15),
            _ => height * 0.45,
        };
        let lower = if drawn == Drawn::Held {
            self.grid.unit
        } else {
            0.0
        };
        let size = (self.grid.squares(width), self.grid.squares(height));
        el().absolute(0.0, 0.0)
            .size(width, height)
            .inert()
            .child(self.sprite(shape, size, colours, drawn, (face.x, face.y)))
            .child(
                el().absolute(face.x, face.y + lower)
                    .size(face.width, face.height)
                    .center()
                    .child(
                        text(strings::action(Action::Button(button)))
                            .font(type_::touch(letters))
                            .color(colour::rgb(colours.ink)),
                    ),
            )
    }

    /// A button as large as asked. `at`: where it is in the window, when it is known.
    pub fn button(&self, button: Button, (width, height): (f32, f32), at: (f32, f32)) -> El {
        let grid = self.grid;
        let keys = self.palette.keys();
        let is_light = !button.is_off && self.is_lit(&button.key, button.is_main);
        let colours = if is_light { keys.light } else { keys.dim };
        let ink = colour::rgb(colours.ink);
        let squares = (
            (width / grid.unit).round() as usize,
            ((height / grid.unit).round() as usize).saturating_sub(LIP),
        );
        let face = squares.1 as f32 * grid.unit;
        let off = (grid.snap(at.0) - at.0, grid.snap(at.1) - at.1);
        let drawn = if button.is_off { Drawn::Off } else { Drawn::Up };
        let icon = ICON as f32 * grid.unit;
        let is_alone = button.name.is_empty();
        let is_wide = width >= 190.0;
        let before = if is_wide { 12.0 } else { GAP };
        let start = match button.mark {
            Some(_) => before + icon + if is_wide { 10.0 } else { GAP },
            None => 14.0,
        };
        let hint = button.hint.filter(|_| is_wide);
        let label = match (button.label, &hint, &button.under) {
            (Some(label), ..) => label,
            (None, Some(more), _) | (None, None, Some(more)) => {
                format!("{}, {more}", button.name)
            }
            (None, None, None) => button.name.clone(),
        };
        let mark = button.mark.map(|mark| {
            let place = if is_alone {
                Rect::new(0.0, off.1, width, face)
            } else {
                Rect::new(before, off.1, icon, face)
            };
            self.mark(mark, colours.ink, at, place)
        });
        let words = (!is_alone).then(|| {
            rune::row()
                .absolute(start, off.1)
                .size(width - start - GAP, face)
                .items_center()
                .justify_between()
                .inert()
                .child(
                    rune::col()
                        .min_w(0.0)
                        .child(text(button.name).font(type_::ROW).color(ink).truncate())
                        .children(
                            button
                                .under
                                .map(|under| text(under).font(type_::HINT).color(ink).truncate()),
                        ),
                )
                .children(hint.map(|hint| text(hint).mr(6.0).font(type_::HINT).color(ink)))
        });
        let press = button.press;
        lit(el().key(button.key.clone()), button.key)
            .role("button")
            .label(label)
            .size(width, height)
            .press_offset(0.0, grid.unit)
            .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx))
            .child(self.sprite(Shape::Block, squares, colours, drawn, off))
            .children(mark)
            .children(words)
    }
}

/// What takes the light when the keyboard or the gamepad comes to it: it has no ring.
pub(crate) fn lit(what: El, key: String) -> El {
    what.focusable(true).no_focus_ring().on_focus_change(
        move |s: &mut State, is_on, tx: &mut Tx| {
            let is_seen = is_on && tx.focus_visible();
            s.lit(&key, is_seen);
        },
    )
}

impl State {
    /// The keyboard or the gamepad came to a button, or left it.
    fn lit(&mut self, key: &str, is_on: bool) {
        if is_on {
            self.focused = Some(key.to_owned());
        } else if self.focused.as_deref() == Some(key) {
            self.focused = None;
        }
    }
}
