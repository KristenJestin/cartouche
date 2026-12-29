//! What draws in pixels on every screen: the ground, the grid of the squares, the sprites already
//! made, and the button with its icon and its name.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use cartouche_core::layout::{Button as Console, Placement, Rect};
use cartouche_input::Action;
use rune::tok::TextStyle;
use rune::{El, ImageFilter, Pixels, Tx, el, text};

use crate::home::State;
use crate::palette::{DIM, KeyColours, Keys, Palette, Rgb, SlabColours, TEXT, mix, slate};
use crate::pixel::slate_art;
use crate::press::{Pose, Press, Presses};
use crate::sprites::{self, BASE, Drawn, GLOW, LIP, MARGIN, Mark, Shape, Sprite};
use crate::strings;
use crate::theme::{colour, type_};

/// The squares everything is drawn with: a whole number of the screen's pixels each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grid {
    pub scale: f32,
    /// Points to a square.
    pub unit: f32,
    /// Points to a square of the words, of the buttons and of their icons.
    pub dot: f32,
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
            dot: type_::dot(scale) / scale,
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

    /// No more than that, in whole squares of a button.
    pub fn dots(&self, points: f32) -> f32 {
        self.count(points) as f32 * self.dot
    }

    fn count(&self, points: f32) -> usize {
        (points / self.dot + 0.01).floor().max(1.0) as usize
    }

    /// On a whole pixel of the screen.
    pub fn snap(&self, at: f32) -> f32 {
        (at * self.scale).round() / self.scale
    }

    /// `squares` in the middle of a side, from its start.
    pub fn middle(&self, start: f32, side: f32, squares: usize) -> f32 {
        self.centred(start, side, squares as f32 * self.unit)
    }

    fn centred(&self, start: f32, side: f32, length: f32) -> f32 {
        self.snap(start + (side - length) / 2.0) - start
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Which {
    Button(Shape, usize, usize, KeyColours, Drawn),
    Slab(usize, usize, SlabColours, Pose),
    Slate(usize, usize),
    Stand(usize, usize, Rgb, Pose),
    Dashes(usize, usize),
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
    pub presses: &'a Presses,
}

/// A button with an icon and a name.
#[derive(Clone)]
pub(crate) struct Button {
    pub key: String,
    pub mark: Option<Mark>,
    /// What is drawn in the place of the icon, and how wide it is.
    pub sign: Option<(El, f32)>,
    /// The key that does the same, in the place of the icon.
    pub cap: Option<String>,
    pub name: String,
    /// What a reader says, when it is not the name.
    pub label: Option<String>,
    /// Beside the name, where there is room.
    pub hint: Option<String>,
    /// Under the name.
    pub under: Option<String>,
    /// The one in the colour of the game.
    pub is_main: bool,
    /// One of a list: its words start where those of the others do.
    pub is_row: bool,
    pub is_off: bool,
    /// Something else says that it is pressed.
    pub is_held: bool,
    /// When it is neither the main one nor as the others.
    pub colours: Option<SlabColours>,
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
            sign: None,
            cap: None,
            name: name.into(),
            label: None,
            hint: None,
            under: None,
            is_main: false,
            is_row: false,
            is_off: false,
            is_held: false,
            colours: None,
            press: Rc::new(press),
        }
    }

    pub fn main(self) -> Button {
        Button {
            is_main: true,
            ..self
        }
    }

    /// Without an icon.
    pub fn word(
        key: impl Into<String>,
        name: impl Into<String>,
        press: impl Fn(&mut State, &mut Tx) + 'static,
    ) -> Button {
        Button {
            mark: None,
            ..Button::new(key, Mark::Play, name, press)
        }
    }

    /// Its icon alone: the name is only said.
    pub fn alone(self) -> Button {
        Button {
            label: self.label.or(Some(self.name)),
            name: String::new(),
            ..self
        }
    }
}

const ICON: usize = 11;
/// In squares: before the words and after them, then between the icon and them.
const PAD: usize = 8;
const GAP: usize = 6;
/// As high as a button is on every screen, in points.
pub(crate) const HIGH: f32 = 52.0;

impl Brush<'_> {
    /// The words, on this screen.
    pub fn words(&self) -> TextStyle {
        type_::words(self.grid.scale)
    }

    fn width_of(&self, words: &str) -> f32 {
        rune::text::measure(words, &[], self.words(), None).0
    }

    /// As wide as a button needs at least for its icon and its name.
    pub fn least(&self, name: &str) -> f32 {
        let squares = 2 * PAD + ICON + if name.is_empty() { 0 } else { GAP + 1 };
        squares as f32 * self.grid.dot + self.width_of(name)
    }

    /// The same for one that may have a key, or no icon. A whole number of squares.
    pub fn needs(&self, button: &Button) -> f32 {
        let sign = self.sign_width(button);
        let gap = if sign == 0.0 { 0 } else { GAP };
        let squares = (2 * PAD + gap + 1) as f32 * self.grid.dot;
        self.grid
            .dots((squares + sign + self.width_of(&button.name)).ceil() + self.grid.dot)
    }

    /// What is before the name.
    fn sign_width(&self, button: &Button) -> f32 {
        match (&button.cap, button.mark) {
            _ if let Some((_, wide)) = &button.sign => *wide,
            (Some(cap), _) => self.width_of(cap).ceil() + 8.0 * self.grid.dot,
            (None, Some(_)) => self.icon_side(),
            (None, None) => 0.0,
        }
    }

    pub fn icon_side(&self) -> f32 {
        ICON as f32 * self.grid.dot
    }

    /// As wide as a button is wanted, when there is room.
    pub fn wanted(&self, name: &str) -> f32 {
        self.grid.dots(self.least(name) + 16.0)
    }

    /// How a button is drawn.
    fn pose(&self, button: &Button) -> Pose {
        if button.is_off {
            return Pose::Off;
        }
        if button.is_held {
            return Pose::Down;
        }
        self.pose_of(&button.key)
    }

    /// How something that is pressed as a button is drawn.
    pub fn pose_of(&self, key: &str) -> Pose {
        match self.presses.pose(key) {
            None | Some(Pose::Hover) if self.focused == Some(key) => Pose::Focus,
            pose => pose.unwrap_or(Pose::Rest),
        }
    }

    /// How far down the words of something pressed go, when it is not a slab.
    pub fn lower(&self, key: &str) -> f32 {
        if self.pose_of(key) == Pose::Down {
            self.grid.dot
        } else {
            0.0
        }
    }

    /// The slate, behind a whole screen.
    pub fn slate(&self, (width, height): (f32, f32)) -> El {
        let unit = self.grid.unit;
        let cells = |side: f32| (side / unit).ceil().max(1.0) as usize;
        let size = (cells(width), cells(height));
        let pixels = self.sheet.get(Which::Slate(size.0, size.1), || {
            let art = slate_art(size.0, size.1);
            Sprite {
                width: art.width,
                height: art.height,
                rgba: art.into_rgba(),
            }
        });
        image(&pixels, (0.0, 0.0), size, unit).key("slate")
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
        self.marked(mark, ink, holder, place, self.grid.unit)
    }

    /// The same as large as the words are.
    pub fn small_mark(&self, mark: Mark, ink: Rgb, holder: (f32, f32), place: Rect) -> El {
        self.marked(mark, ink, holder, place, self.grid.dot)
    }

    /// An icon beside words, in a row.
    pub fn icon(&self, mark: Mark, ink: Rgb) -> El {
        let side = self.icon_side();
        let place = Rect::new(0.0, 0.0, side, side);
        el().size(side, side)
            .child(self.small_mark(mark, ink, (0.0, 0.0), place))
    }

    fn marked(&self, mark: Mark, ink: Rgb, holder: (f32, f32), place: Rect, unit: f32) -> El {
        let grid = self.grid;
        let sprite = mark.drawn(ink);
        let size = (sprite.width, sprite.height);
        let pixels = self.sheet.get(Which::Mark(mark, ink), || sprite);
        let (width, height) = (size.0 as f32 * unit, size.1 as f32 * unit);
        let at = (
            place.x + grid.centred(holder.0 + place.x, place.width, width),
            place.y + grid.centred(holder.1 + place.y, place.height, height),
        );
        image(&pixels, at, size, unit)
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

    /// The name on a button of the console, about `size` large: no smaller than what is read, when
    /// it fits.
    pub fn named(&self, name: &str, size: f32, width: f32) -> TextStyle {
        let wished = type_::touch(size, self.grid.scale);
        let is_small = wished.size < self.words().size;
        if is_small && self.width_of(name) + 2.0 * self.grid.dot <= width {
            self.words()
        } else {
            wished
        }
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
            Console::Start | Console::Select => 19.0 * (height / 40.0).min(1.15),
            _ => height * 0.6,
        };
        let name = strings::action(Action::Button(button));
        // These two are side by side: the same size for both.
        let longest = match button {
            Console::Start => strings::action(Action::Button(Console::Select)),
            _ => name,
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
                        text(name)
                            .font(self.named(longest, letters, face.width))
                            .color(colour::rgb(colours.ink)),
                    ),
            )
    }

    /// The slab of a button, as many squares as `size` holds.
    pub fn slab(&self, colours: SlabColours, size: (f32, f32), pose: Pose, at: (f32, f32)) -> El {
        let grid = self.grid;
        let (width, height) = (grid.count(size.0), grid.count(size.1));
        let pixels = self
            .sheet
            .get(Which::Slab(width, height, colours, pose), || {
                sprites::slab((width, height), &colours, TEXT, pose)
            });
        let around = MARGIN as f32 * grid.dot;
        image(
            &pixels,
            (at.0 - around, at.1 - around),
            (width + 2 * MARGIN, height + 2 * MARGIN),
            grid.dot,
        )
    }

    /// What a card stands on. Its size in squares, the base included.
    pub fn stand(&self, size: (usize, usize), base: Rgb, pose: Pose) -> El {
        let which = Which::Stand(size.0, size.1, base, pose);
        let pixels = self
            .sheet
            .get(which, || sprites::stand(size, base, TEXT, pose));
        let around = MARGIN as f32 * self.grid.dot;
        let all = (size.0 + 2 * MARGIN, size.1 + 2 * MARGIN);
        image(&pixels, (-around, -around), all, self.grid.dot)
    }

    /// The edge of a place that is free, likewise.
    pub fn dashes(&self, size: (usize, usize)) -> El {
        let pixels = self.sheet.get(Which::Dashes(size.0, size.1), || {
            sprites::dashes(size, DIM, slate()[3])
        });
        image(&pixels, (0.0, 0.0), size, self.grid.dot)
    }

    /// The colours of a button.
    pub fn slab_colours(&self, is_main: bool) -> SlabColours {
        if is_main {
            self.palette.card.main
        } else {
            SlabColours::neutral()
        }
    }

    /// A button as large as asked. `at`: where it is in the window, when it is known.
    pub fn button(&self, button: Button, (width, height): (f32, f32), at: (f32, f32)) -> El {
        let (grid, dot) = (self.grid, self.grid.dot);
        let pose = self.pose(&button);
        let colours = button
            .colours
            .unwrap_or_else(|| self.slab_colours(button.is_main));
        let written = if button.is_off {
            mix(colours.ink, colours.base, 0.45)
        } else {
            colours.ink
        };
        let ink = colour::rgb(written);
        let off = (grid.snap(at.0) - at.0, grid.snap(at.1) - at.1);
        // The words and the icon go down with the slab.
        let top = off.1 + pose.lower() as f32 * dot;
        let face = grid.dots(height) - BASE as f32 * dot;
        let pad = PAD as f32 * dot;
        let is_alone = button.name.is_empty();
        let name_width = self.width_of(&button.name).ceil();
        let sign = self.sign_width(&button);
        let gap = if sign == 0.0 || is_alone {
            0.0
        } else {
            GAP as f32 * dot
        };
        let label = match (&button.label, &button.hint, &button.under) {
            (Some(label), ..) => label.clone(),
            (None, Some(more), _) | (None, None, Some(more)) => {
                format!("{}, {more}", button.name)
            }
            (None, None, None) => button.name.clone(),
        };
        let taken = sign + gap + name_width;
        let start = if button.is_row || button.under.is_some() {
            pad
        } else {
            grid.snap((width - taken) / 2.0).max(4.0 * dot)
        };
        let hint = button
            .hint
            .filter(|hint| pad + taken + 2.0 * pad + self.width_of(hint) <= width);
        let place = Rect::new(start, top, sign, face);
        let sign = match (button.cap, button.mark) {
            _ if button.sign.is_some() => (button.sign)
                .map(|(sign, _)| sign.absolute(start, top + grid.centred(0.0, face, 16.0 * dot))),
            (Some(cap), _) => Some(
                el().absolute(start, top + grid.centred(0.0, face, 18.0 * dot))
                    .size(sign, 18.0 * dot)
                    .center()
                    .inert()
                    .fill(colour::rgb(colours.base))
                    .child(text(cap).font(self.words()).color(ink)),
            ),
            (None, mark) => mark.map(|mark| self.small_mark(mark, written, at, place)),
        };
        let words = (!is_alone).then(|| {
            let from = start + place.width + gap;
            rune::row()
                .absolute(from, top)
                .size((width - from - 3.0 * dot).max(0.0), face)
                .items_center()
                .justify_between()
                .inert()
                .child(
                    rune::col()
                        .max_w((width - from - 3.0 * dot).max(0.0))
                        .child(text(button.name).font(self.words()).color(ink).truncate())
                        .children(
                            button
                                .under
                                .map(|under| text(under).font(self.words()).color(ink).wrap()),
                        ),
                )
                .children(
                    hint.map(|hint| text(hint).mr(pad - 3.0 * dot).font(self.words()).color(ink)),
                )
        });
        let (key, press) = (button.key, button.press);
        let what = lit(el().key(key.clone()), key.clone())
            .role("button")
            .label(label)
            .size(width, height)
            .child(self.slab(colours, (width, height), pose, off))
            .children(sign)
            .children(words);
        // Over the ones around it: its ring needs the room.
        let what = if pose == Pose::Focus {
            what.paint_order(1)
        } else {
            what
        };
        if button.is_off {
            return what.aria_disabled(true);
        }
        pressable(what, key, press)
    }
}

/// What goes down when it is pressed, as every button does.
pub(crate) fn pressable(what: El, key: String, press: Press) -> El {
    let (held, over) = (key.clone(), key.clone());
    what.on_pressing_change(move |s: &mut State, is_down, tx: &mut Tx| {
        s.pressing(&held, is_down, tx);
    })
    .on_hover_change(move |s: &mut State, is_over, _: &mut Tx| s.hovered(&over, is_over))
    .on_press(move |s: &mut State, tx: &mut Tx| s.pressed(&key, &press, tx))
}

/// What says that the keyboard or the gamepad comes to it, and draws it itself: Rune has no ring
/// for it.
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
