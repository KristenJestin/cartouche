//! What is drawn in pixels: a game's image, brought to large cells, that goes away under an ordered
//! dither. Each is one small image, made once off the interface's thread, that the screen shows a
//! whole number of times larger.

use rune::{ImageError, ImageLimits, SvgRasterOptions, downsample_rgba, raster_rgba_contain};

use crate::palette::{Palette, Rgb, slate};
use crate::theme;

/// Colours a cover is brought to: with thousands it looks like a blurred photograph, not pixels.
const COVER_COLOURS: usize = 64;
/// The most a cover is read at. It is brought to a fraction of it.
const READ: u32 = 640;

/// An image, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Art {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Rgb>,
}

impl Art {
    pub fn new(width: usize, height: usize, colour: Rgb) -> Art {
        Art {
            width,
            height,
            pixels: vec![colour; width * height],
        }
    }

    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Art {
        let pixels = rgba.as_chunks::<4>().0.iter();
        Art {
            width: width as usize,
            height: height as usize,
            pixels: pixels.map(|p| [p[0], p[1], p[2]]).collect(),
        }
    }

    /// A picture file, no larger than needed here.
    pub fn read(bytes: &[u8]) -> Result<Art, ImageError> {
        let (width, height, rgba) = raster_rgba_contain(bytes, READ, READ, ImageLimits::default())?;
        Ok(Art::from_rgba(width, height, &rgba))
    }

    /// Of the two screens of a DS in one picture, the main one, which is on top.
    pub fn main_screen(mut self) -> Art {
        if (self.width, self.height) == (256, 384) {
            self.height = 192;
            self.pixels.truncate(256 * 192);
        }
        self
    }

    pub fn into_rgba(self) -> Vec<u8> {
        let pixels = self.pixels.iter();
        pixels.flat_map(|p| [p[0], p[1], p[2], 255]).collect()
    }

    fn set(&mut self, x: usize, y: usize, colour: Rgb) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = colour;
        }
    }

    /// The part of it that fills `width` by `height`, brought to that size. `from_top`: where that
    /// part is in what is left over, from 0 to 1.
    fn filling(&self, width: usize, height: usize, from_top: f32) -> Art {
        let (w, h) = (self.width as f32, self.height as f32);
        let scale = (width as f32 / w).max(height as f32 / h);
        let whole = |side: f32, least: usize| ((side * scale).round() as usize).max(least);
        let whole = self.resized(whole(w, width), whole(h, height));
        let left = (whole.width - width) / 2;
        let top = ((whole.height - height) as f32 * from_top) as usize;
        let lines = whole
            .pixels
            .chunks_exact(whole.width)
            .skip(top)
            .take(height);
        Art {
            width,
            height,
            pixels: lines
                .flat_map(|line| &line[left..left + width])
                .copied()
                .collect(),
        }
    }

    fn resized(&self, width: usize, height: usize) -> Art {
        // Rune only makes smaller.
        let (w, h) = (width.min(self.width), height.min(self.height));
        let smaller = if (w, h) == (self.width, self.height) {
            self.clone()
        } else {
            let from = (self.width as u32, self.height as u32);
            let rgba = self.clone().into_rgba();
            match downsample_rgba(from.0, from.1, &rgba, w as u32, h as u32) {
                Ok(rgba) => Art::from_rgba(w as u32, h as u32, &rgba),
                Err(_) => self.clone(),
            }
        };
        if (smaller.width, smaller.height) == (width, height) {
            return smaller;
        }
        let mut larger = Art::new(width, height, [0; 3]);
        for y in 0..height {
            for x in 0..width {
                let (from_x, from_y) = (x * smaller.width / width, y * smaller.height / height);
                larger.pixels[y * width + x] = smaller.pixels[from_y * smaller.width + from_x];
            }
        }
        larger
    }

    /// With at most `count` colours: the pixels are cut in two along the channel that varies the
    /// most, again and again, and each part takes its mean.
    fn with_colours(mut self, count: usize) -> Art {
        let range = |part: &[usize], pixels: &[Rgb]| {
            (0..3)
                .map(|channel| {
                    let values = || part.iter().map(|i| pixels[*i][channel]);
                    let (low, high) = (values().min(), values().max());
                    let range = high.unwrap_or_default() - low.unwrap_or_default();
                    (usize::from(range), channel)
                })
                .max()
                .unwrap_or_default()
        };
        let all: Vec<usize> = (0..self.pixels.len()).collect();
        let first = range(&all, &self.pixels);
        let mut parts = vec![(first, all)];
        while parts.len() < count {
            // The widest, and among the wide ones the one that covers the most.
            let Some(widest) = (0..parts.len())
                .filter(|i| parts[*i].0.0 > 0)
                .max_by_key(|i| parts[*i].0.0 * parts[*i].1.len().isqrt())
            else {
                break;
            };
            let ((_, channel), mut part) = parts.swap_remove(widest);
            part.sort_unstable_by_key(|i| self.pixels[*i][channel]);
            // Between two values: both halves get narrower.
            let value = |i: usize| self.pixels[part[i]][channel];
            let mut half = part.len() / 2;
            while half < part.len() && value(half) == value(half - 1) {
                half += 1;
            }
            if half == part.len() {
                half = part.len() / 2;
                while value(half) == value(half - 1) {
                    half -= 1;
                }
            }
            let rest = part.split_off(half);
            for part in [part, rest] {
                parts.push((range(&part, &self.pixels), part));
            }
        }
        for (_, part) in parts {
            let mean = [0, 1, 2].map(|channel| {
                let sum: usize = part
                    .iter()
                    .map(|i| usize::from(self.pixels[*i][channel]))
                    .sum();
                (sum / part.len().max(1)) as u8
            });
            for i in part {
                self.pixels[i] = mean;
            }
        }
        self
    }
}

/// What a game is shown with.
#[derive(Clone, Debug)]
pub enum Image {
    /// The game's own screen, whose pixels stay what they are.
    Picture(Art),
    Cover(Art),
    /// Nothing but the first letter of its name.
    Letter(char),
    /// The app's own drawing, when there is no game.
    Cartridge,
}

/// How the image goes away under the ground, and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fade {
    /// The whole of a phone held upright: the words are under the image.
    Tall,
    /// The same above a grid.
    TallHead,
    /// A phone on its side: the words are at the bottom left.
    Side,
    /// A window of a computer, likewise.
    Wide,
    /// One of a grid, with its name at the bottom.
    Tile,
    /// Nothing covers it here: what shows it has its own edges.
    Bare,
}

impl Fade {
    /// Where the middle of a game's screen is wanted, both from 0 to 1.
    pub fn middle(self) -> (f32, f32) {
        match self {
            Fade::Tall => (0.5, 0.4),
            Fade::TallHead => (0.5, 0.36),
            Fade::Side => (0.68, 0.38),
            Fade::Wide => (0.55, 0.45),
            Fade::Tile => (0.5, 0.4),
            Fade::Bare => (0.5, 0.5),
        }
    }
}

/// The size of what is made, in base units: a whole number of the screen's pixels each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Frame {
    pub width: u16,
    pub height: u16,
    /// Units to a pixel of the image, then to a dot of the dither.
    pub pixel: u8,
    pub dot: u8,
    pub fade: Fade,
    /// What the next game takes at the right, a dot of the ground included.
    pub peek: u16,
}

/// How much of the colour covers the dot (x, y) before it is one.
pub fn bayer(x: usize, y: usize) -> f32 {
    let mut value = 0;
    // Each doubling of the matrix puts one more pair of bits below the ones before.
    for bit in 0..3 {
        let quarter = match (x >> bit & 1, y >> bit & 1) {
            (0, 0) => 0,
            (1, 0) => 2,
            (0, _) => 3,
            _ => 1,
        };
        value = value * 4 + quarter;
    }
    (value as f32 + 0.5) / 64.0
}

/// A mask of 8 by 8 dots that goes from full to nothing, for what the interface draws itself.
pub(crate) fn edge() -> Vec<u8> {
    let dot = |i: usize| {
        let down = ((i / 8) as f32 + 0.5) / 8.0;
        let is_on = 1.05 - down > bayer(i % 8, i / 8);
        [255, 255, 255, if is_on { 255 } else { 0 }]
    };
    (0..64).flat_map(dot).collect()
}

/// How far the ground drew back from an image that goes to the place it has in the game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Back {
    /// From 0, on the home, to 1.
    pub gone: f32,
    /// Where the bottom of the image ends, from 0 at the top of the frame to 1 at its bottom.
    pub bottom: f32,
    /// How tall what the ground covers is, next to the frame: it goes on under a head.
    pub tall: f32,
}

impl Back {
    /// On the home.
    pub const NOT: Back = Back {
        gone: 0.0,
        bottom: 0.0,
        tall: 1.0,
    };
}

/// How much of the ground there is at (x, y), both from 0 to 1.
fn ground_at(fade: Fade, x: f32, y: f32, back: Back) -> f32 {
    let ramp = |from: f32, to: f32| (y - from) / (to - from);
    // Under the image, the ground stays at its bottom.
    let under =
        |from: f32, to: f32| ramp(from, to) + (from - back.bottom) * back.gone / (to - from);
    // The system's bar at the top of a phone.
    let top = |height: f32| 1.75 - y / height * 1.9 - 2.0 * back.gone;
    // Beside it, the ground goes slowly at first, under the words, and all of it, which is the most
    // at the corner, is gone at the end.
    let beside = |x: f32, y: f32, lean: f32, from: f32, soft: f32| {
        let at = |x: f32, y: f32| (y - lean * x - from) / soft;
        let most = at(0.0, back.tall).max(3.0);
        (at(x, y), 3.0 * back.gone + (most - 3.0) * back.gone.powi(3))
    };
    match fade {
        Fade::Tall => under(0.475, 0.59).max(top(16.0 / 185.0)),
        Fade::TallHead => under(0.46, 0.6).max(top(16.0 / 90.0)),
        Fade::Side => {
            let (here, back) = beside(x, y, 1.25, -0.3, 0.2);
            here.max(ramp(0.93, 1.0).min(1.0)) - back
        }
        Fade::Wide => {
            let (here, back) = beside(x, y, 0.95, 0.1, 0.13);
            here.max(ramp(0.8, 0.88).min(2.5)) - back
        }
        // The lowest 54 of 130.
        Fade::Tile => (y - 76.0 / 130.0) / (54.0 / 130.0) * 2.3 - 0.15,
        Fade::Bare => -1.0,
    }
}

/// How many dots there are from the top of a frame to the bottom of what is `tall` times it.
pub fn lines(frame: Frame, tall: f32) -> usize {
    let all = f32::from(frame.height) / f32::from(frame.dot) * tall;
    // A frame that is not a whole number of dots is cut in the last one.
    (all - 0.001).ceil() as usize
}

/// The ground over an image, alone: a dot to a pixel, with holes. Its width, its height, its colours.
pub fn ground(frame: Frame, colour: Rgb, back: Back) -> (u32, u32, Vec<u8>) {
    let dots = |units: u16| usize::from(units).div_ceil(usize::from(frame.dot));
    let (columns, lines) = (dots(frame.width), lines(frame, back.tall));
    // As `compose` counts them.
    let part =
        |at: usize, units: u16| (at as f32 + 0.5) / (f32::from(units) / f32::from(frame.dot));
    let dots = holed(columns, lines, colour, |x, y| {
        ground_at(
            frame.fade,
            part(x, frame.width),
            part(y, frame.height),
            back,
        )
    });
    (columns as u32, lines as u32, dots)
}

/// An image of one colour with holes: `amount` says how much of it there is at each dot.
pub(crate) fn holed(
    columns: usize,
    lines: usize,
    [red, green, blue]: Rgb,
    amount: impl Fn(usize, usize) -> f32,
) -> Vec<u8> {
    let mut rgba = vec![0; columns * lines * 4];
    for (at, dot) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at % columns, at / columns);
        if amount(x, y) > bayer(x % 8, y % 8) {
            *dot = [red, green, blue, 255];
        }
    }
    rgba
}

/// Where a game's screen of this size is in its frame, in units: its left, its top, its width and
/// its height. It may reach outside.
pub fn picture_in(frame: Frame, (width, height): (usize, usize)) -> [f32; 4] {
    let cells = |units: u16| usize::from(units).div_ceil(usize::from(frame.pixel));
    let at = place(
        frame.fade,
        (width, height),
        cells(frame.width),
        cells(frame.height),
    );
    let [left, top] = at.map(|at| at as f32);
    [left, top, width as f32, height as f32].map(|side| side * f32::from(frame.pixel))
}

/// Draws a game, and at its right what the next one looks like.
pub fn compose(
    frame: Frame,
    (image, palette): (&Image, &Palette),
    next: Option<(&Image, &Palette)>,
) -> Art {
    let (width, height) = (usize::from(frame.width), usize::from(frame.height));
    let dot = usize::from(frame.dot);
    let mut canvas = Art::new(width, height, palette.ground);
    draw(&mut canvas, frame, (0, width), image, palette);
    let (columns, lines) = (width as f32 / dot as f32, height as f32 / dot as f32);
    dither(&mut canvas, dot, (0, width), palette.ground, |x, y| {
        ground_at(frame.fade, x / columns, y / lines, Back::NOT)
    });
    let peek = usize::from(frame.peek);
    if let Some((image, colours)) = next.filter(|_| peek > dot && peek < width) {
        let left = width - peek + dot;
        for y in 0..height {
            for x in width - peek..left {
                canvas.set(x, y, palette.ground);
            }
        }
        let beside = Frame { peek: 0, ..frame };
        draw(&mut canvas, beside, (left, width), image, colours);
        if frame.fade == Fade::Wide {
            dither(&mut canvas, dot, (left, width), colours.ground, |_, y| {
                (y / lines - 0.62) / 0.13
            });
        }
    }
    canvas
}

/// Covers the dots of the columns `from..to` that `amount` says, given the middle of each in dots.
fn dither(
    canvas: &mut Art,
    dot: usize,
    (from, to): (usize, usize),
    colour: Rgb,
    amount: impl Fn(f32, f32) -> f32,
) {
    for y in 0..canvas.height.div_ceil(dot) {
        for x in 0..(to - from).div_ceil(dot) {
            if amount(x as f32 + 0.5, y as f32 + 0.5) <= bayer(x % 8, y % 8) {
                continue;
            }
            for y in y * dot..(y + 1) * dot {
                for x in x * dot..(x + 1) * dot {
                    canvas.set((from + x).min(to - 1), y, colour);
                }
            }
        }
    }
}

/// The image, between two columns.
fn draw(
    canvas: &mut Art,
    frame: Frame,
    (from, to): (usize, usize),
    image: &Image,
    palette: &Palette,
) {
    let cells = |unit: u8, units: usize| units.div_ceil(usize::from(unit));
    let (unit, art, [left, top]) = match image {
        Image::Picture(art) => {
            let pixel = frame.pixel;
            let (width, height) = (cells(pixel, to - from), cells(pixel, canvas.height));
            (
                pixel,
                art.clone(),
                place(frame.fade, (art.width, art.height), width, height),
            )
        }
        Image::Cover(art) => {
            let pixel = frame.pixel;
            let (width, height) = (cells(pixel, to - from), cells(pixel, canvas.height));
            let art = art.filling(width, height, 0.4).with_colours(COVER_COLOURS);
            (pixel, art, [0, 0])
        }
        Image::Letter(letter) => {
            let (width, height) = (cells(frame.dot, to - from), cells(frame.dot, canvas.height));
            let art = letter_art(*letter, frame.fade, width, height, palette);
            (frame.dot, art, [0, 0])
        }
        Image::Cartridge => {
            let (width, height) = (cells(frame.dot, to - from), cells(frame.dot, canvas.height));
            let art = cartridge(frame.fade, width, height, palette);
            (frame.dot, art, [0, 0])
        }
    };
    let unit = usize::from(unit);
    for y in 0..canvas.height {
        for x in from..to {
            let (column, line) = (((x - from) / unit) as i32 - left, (y / unit) as i32 - top);
            let inside = |at: i32, side: usize| usize::try_from(at).ok().filter(|at| *at < side);
            if let (Some(x_in), Some(y_in)) = (inside(column, art.width), inside(line, art.height))
            {
                canvas.set(x, y, art.pixels[y_in * art.width + x_in]);
            }
        }
    }
}

/// Where the top left of a game's screen goes, in its pixels, in what shows `width` by `height` of
/// them: its middle, where the player is, stays where nothing covers it.
fn place(fade: Fade, art: (usize, usize), width: usize, height: usize) -> [i32; 2] {
    let (width, height) = (width as f32, height as f32);
    let (w, h) = (art.0 as f32, art.1 as f32);
    let (x, y) = fade.middle();
    // And up to where the image has to go, whatever its size.
    let bottom = match fade {
        Fade::Tall => 0.6,
        Fade::TallHead => 0.62,
        Fade::Tile => 0.95,
        Fade::Side | Fade::Wide | Fade::Bare => 1.0,
    };
    let top = (y * height - h / 2.0).max(bottom * height - h).min(0.0);
    // The left of a lying screen is under the words.
    let most = match fade {
        Fade::Side => 0.1 * width,
        _ => 0.0,
    };
    let left = (x * width - w / 2.0).max(width - w).min(most);
    [left.round() as i32, top.round() as i32]
}

/// The first letter of a name as large as it goes, lit from above, with a dark lip under it.
fn letter_art(letter: char, fade: Fade, width: usize, height: usize, palette: &Palette) -> Art {
    let colours = palette.letter();
    let mut art = Art::new(width, height, colours.field);
    let (w, h) = (width as f32, height as f32);
    // Its size, and where its middle is.
    let (size, x, y) = match fade {
        Fade::Tall => ((w * 1.02).min(h * 0.48), 0.5, 0.3),
        Fade::TallHead => ((w * 0.8).min(h * 0.62), 0.5, 0.33),
        Fade::Side => ((h * 0.85).min(w * 0.6), 0.7, 0.38),
        Fade::Wide => ((h * 0.8).min(w * 0.6), 0.62, 0.36),
        Fade::Tile => (h * 0.74, 0.5, 0.36),
        Fade::Bare => ((h * 0.9).min(w * 0.9), 0.5, 0.48),
    };
    let on = letter_mask(letter, size, w * x, h * y, width, height);
    let is_on = |x: usize, y: usize| on.get(y * width + x).is_some_and(|on| *on);
    let lines = || (0..height).filter(|y| (0..width).any(|x| is_on(x, *y)));
    let (first, last) = (
        lines().next().unwrap_or(0),
        lines().next_back().unwrap_or(0),
    );
    let lip = (size / 27.0).round().max(1.0) as usize;
    for y in 0..height {
        for x in 0..width {
            let threshold = bayer(x % 8, y % 8);
            let down = (y as f32 - first as f32) / (last - first).max(1) as f32;
            let colour = if is_on(x, y) {
                if y == 0 || !is_on(x, y - 1) {
                    colours.edge
                } else if down > threshold {
                    colours.shade
                } else {
                    colours.light
                }
            } else if (1..=lip).any(|above| y >= above && is_on(x, y - above)) {
                colours.lip
            } else if (h - y as f32) / h * 0.5 < threshold - 0.55 {
                colours.dots
            } else {
                continue;
            };
            art.pixels[y * width + x] = colour;
        }
    }
    art
}

/// The icon of the app in dots, over the field a letter has.
fn cartridge(fade: Fade, width: usize, height: usize, palette: &Palette) -> Art {
    const ICON: &str = include_str!("../../../assets/icon/cartouche.svg");
    /// Its ground, which also shows between its contacts.
    const GROUND: Rgb = [0x4a, 0x35, 0xc9];
    const INKS: [Rgb; 5] = [
        [0xee, 0xf3, 0xfb],
        [0x2a, 0x1f, 0x66],
        [0x8f, 0x7b, 0xff],
        [0xff, 0x6b, 0x47],
        GROUND,
    ];
    let colours = palette.letter();
    let mut art = Art::new(width, height, colours.field);
    let (w, h) = (width as f32, height as f32);
    let (size, x, y) = match fade {
        Fade::Side => (h * 0.75, 0.76, 0.4),
        Fade::Wide => (h * 0.8, 0.66, 0.42),
        Fade::Bare => (w.min(h) * 0.8, 0.5, 0.48),
        _ => (w.min(h * 0.5), 0.5, 0.31),
    };
    // Drawn larger: the middle of a dot is one colour, its edge a mix of two.
    const FINE: usize = 5;
    let side = size as usize;
    let options = SvgRasterOptions::new((side * FINE) as u32);
    let (drawn, rgba) = match rune::svg_rgba_with_options(ICON.as_bytes(), &options) {
        Ok((width, height, rgba)) if width as usize == side * FINE && height == width => {
            (Art::from_rgba(width, height, &rgba), rgba)
        }
        // The screen still says what it has to.
        _ => return art,
    };
    let left = (w * x) as i32 - side as i32 / 2;
    let top = (h * y) as i32 - side as i32 / 2;
    // The colour most of the dot has: along an edge some of it is a mix of two.
    let ink = |x: i32, y: i32| {
        let (x, y) = (
            usize::try_from(x - left).ok()?,
            usize::try_from(y - top).ok()?,
        );
        if x >= side || y >= side {
            return None;
        }
        let mut found = [0; INKS.len()];
        for at in (0..FINE * FINE)
            .map(|i| (y * FINE + i / FINE) * side * FINE + x * FINE + i % FINE)
            // The corners of the ground are round: outside of them there is nothing.
            .filter(|at| rgba[at * 4 + 3] > 250)
        {
            let near = |ink: &Rgb| (0..3).all(|i| ink[i].abs_diff(drawn.pixels[at][i]) < 4);
            if let Some(ink) = INKS.iter().position(near) {
                found[ink] += 1;
            }
        }
        let most = (0..INKS.len()).max_by_key(|ink| found[*ink])?;
        (found[most] > 0 && INKS[most] != GROUND).then_some(INKS[most])
    };
    for y in 0..height {
        for x in 0..width {
            let at = |above: i32| ink(x as i32, y as i32 - above);
            let colour = if let Some(ink) = at(0) {
                ink
            } else if (1..=3).any(|above| at(above).is_some()) {
                colours.lip
            } else if (h - y as f32) / h * 0.5 < bayer(x % 8, y % 8) - 0.55 {
                colours.dots
            } else {
                continue;
            };
            art.pixels[y * width + x] = colour;
        }
    }
    art
}

/// The dots a letter covers, about `size` high with its middle at (`x`, `y`). Each square of the
/// letter is a whole number of dots.
fn letter_mask(letter: char, size: f32, x: f32, y: f32, width: usize, height: usize) -> Vec<bool> {
    use theme::type_::{CAPITAL, SQUARES};

    let letter = match letter {
        '&' => "&amp;".to_owned(),
        '<' => "&lt;".to_owned(),
        letter => letter.to_string(),
    };
    let square = (size * 0.8 / CAPITAL).round().max(1.0);
    let line = (y + square * CAPITAL / 2.0).round();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}"><text x="0" y="{line}" font-family="{}" font-size="{}" fill="white">{letter}</text></svg>"#,
        theme::FAMILY,
        SQUARES * square,
    );
    let options = SvgRasterOptions::new(width.max(height) as u32)
        .font_bytes(theme::FONT)
        .fallback_family(theme::FAMILY);
    let drawn = match rune::svg_rgba_with_options(svg.as_bytes(), &options) {
        Ok((w, _, rgba)) if w as usize == width => rgba,
        // Its colours are still its own.
        _ => return Vec::new(),
    };
    let is_on = |at: usize| drawn[at * 4 + 3] > 127;
    let columns = || (0..width).filter(|x| (0..height).any(|y| is_on(y * width + x)));
    let (Some(first), Some(last)) = (columns().next(), columns().next_back()) else {
        return Vec::new();
    };
    // Its middle where it is wanted.
    let from = (x - (last + 1 - first) as f32 / 2.0).round().max(0.0) as usize;
    let of = |at: usize| {
        (at % width + first)
            .checked_sub(from)
            .filter(|x| *x < width)
    };
    (0..width * height)
        .map(|at| of(at).is_some_and(|x| is_on(at / width * width + x)))
        .collect()
}

/// The slate behind everything outside a game: four tones mixed by the dither, the lightest at the
/// top, with small crosses hardly seen on it.
pub(crate) fn slate_art(width: usize, height: usize) -> Art {
    /// From a cross to the next.
    const STEP: usize = 26;
    let tones = slate();
    let (w, h) = (width as f32, height as f32);
    let whole = w.hypot(h);
    let light = |x: usize, y: usize| {
        let away = (x as f32 - w * 0.2).hypot(y as f32) / whole;
        (3.35 - away * 3.5).clamp(0.0, 3.0)
    };
    let mut art = Art::new(width, height, tones[0]);
    for (at, pixel) in art.pixels.iter_mut().enumerate() {
        let (x, y) = (at % width, at / width);
        // Every other line of crosses is half a step further.
        let line = (y + 3) / (STEP / 2);
        let (i, j) = ((x + 3 + line % 2 * STEP / 2) % STEP, (y + 3) % (STEP / 2));
        let is_cross = i < 6 && j < 6 && ((2..4).contains(&i) || (2..4).contains(&j));
        let tone = if is_cross {
            light(x, y).round() as usize + 1
        } else {
            (light(x, y) + bayer(x % 8, y % 8)) as usize
        };
        *pixel = tones[tone.min(3)];
    }
    art
}

/// The first letter or figure of a name.
pub fn first_letter(name: &str) -> char {
    let letter = name.chars().find(|c| c.is_alphanumeric());
    let letter = letter.or(name.chars().next()).unwrap_or('?');
    letter.to_uppercase().next().unwrap_or(letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Frame = Frame {
        width: 84,
        height: 185,
        pixel: 1,
        dot: 1,
        fade: Fade::Tall,
        peek: 0,
    };

    /// Every pixel another colour than its neighbours.
    fn picture(width: usize, height: usize) -> Art {
        let mut art = Art::new(width, height, [0; 3]);
        for (i, pixel) in art.pixels.iter_mut().enumerate() {
            *pixel = [(i % width) as u8, (i / width % 256) as u8, 200];
        }
        art
    }

    #[test]
    fn the_dither_covers_as_much_as_it_is_asked() {
        let mut thresholds: Vec<_> = (0..64).map(|i| bayer(i % 8, i / 8)).collect();
        assert_eq!(bayer(0, 0), 0.5 / 64.0);
        assert_eq!(bayer(1, 0), 32.5 / 64.0);
        assert_eq!(bayer(0, 1), 48.5 / 64.0);
        thresholds.sort_by(f32::total_cmp);
        let every: Vec<_> = (0..64).map(|i| (i as f32 + 0.5) / 64.0).collect();
        assert_eq!(thresholds, every);
    }

    #[test]
    fn the_middle_of_a_game_s_screen_stays_and_its_pixels_are_not_changed() {
        let palette = Palette::named("a game");
        let image = Image::Picture(picture(256, 192));
        let drawn = compose(FRAME, (&image, &palette), None);
        // In a line that no dither reaches, the middle third.
        let line = &drawn.pixels[60 * 84..61 * 84];
        let columns: Vec<_> = line.iter().map(|pixel| usize::from(pixel[0])).collect();
        assert_eq!(columns, (86..170).collect::<Vec<_>>());
        // Under the words, nothing but the ground.
        let words = &drawn.pixels[110 * 84..];
        assert!(words.iter().all(|pixel| *pixel == palette.ground));
        // The screen of a GBA is less high, and leaves no hole above the words.
        let image = Image::Picture(picture(240, 160));
        let drawn = compose(FRAME, (&image, &palette), None);
        assert!(drawn.pixels[20 * 84..80 * 84].iter().all(|p| p[2] == 200));
    }

    #[test]
    fn a_picture_of_the_two_screens_of_a_ds_shows_the_main_one() {
        let main = picture(256, 384).main_screen();
        assert_eq!(main, picture(256, 192));
        assert_eq!(picture(240, 160).main_screen(), picture(240, 160));
    }

    #[test]
    fn a_cover_becomes_pixels_of_few_colours() {
        let palette = Palette::house();
        let image = Image::Cover(picture(256, 256));
        let drawn = compose(FRAME, (&image, &palette), None);
        let mut colours = drawn.pixels;
        colours.sort_unstable();
        colours.dedup();
        assert!((20..=COVER_COLOURS + 1).contains(&colours.len()));
    }

    #[test]
    fn the_next_game_is_seen_at_the_right() {
        let (palette, other) = (Palette::named("a game"), Palette::named("the next"));
        let image = Image::Picture(picture(256, 192));
        let next = Image::Cover(Art::new(30, 40, [250, 10, 10]));
        let frame = Frame { peek: 5, ..FRAME };
        let drawn = compose(frame, (&image, &palette), Some((&next, &other)));
        for line in drawn.pixels.as_chunks::<84>().0.iter() {
            assert_eq!(line[79], palette.ground);
            assert_eq!(line[80..], [[250, 10, 10]; 4]);
        }
        // Without another one the image goes to the edge.
        let alone = compose(frame, (&image, &palette), None);
        assert_eq!(alone, compose(FRAME, (&image, &palette), None));
    }

    #[test]
    fn a_game_without_an_image_shows_its_first_letter() {
        assert_eq!(first_letter("« été »"), 'É');
        assert_eq!(first_letter("!"), '!');
        let palette = Palette::named("Moss Harbour");
        let colours = palette.letter();
        for fade in [
            Fade::Tall,
            Fade::TallHead,
            Fade::Side,
            Fade::Wide,
            Fade::Tile,
            Fade::Bare,
        ] {
            let art = letter_art('M', fade, 120, 110, &palette);
            let count = |colour| art.pixels.iter().filter(|p| **p == colour).count();
            assert!(count(colours.light) > 100, "{fade:?}");
            assert!(count(colours.lip) > 10, "{fade:?}");
        }
    }

    #[test]
    fn the_slate_is_dithered_from_its_four_tones_and_never_moves() {
        let art = slate_art(135, 300);
        for tone in slate() {
            assert!(art.pixels.contains(&tone), "{tone:?}");
        }
        assert!(art.pixels.iter().all(|pixel| slate().contains(pixel)));
        assert_eq!(art, slate_art(135, 300));
    }

    #[test]
    fn the_app_has_a_drawing_of_its_own() {
        let palette = Palette::house();
        let drawn = compose(FRAME, (&Image::Cartridge, &palette), None);
        let body = drawn.pixels.iter().filter(|p| **p == [0xee, 0xf3, 0xfb]);
        assert!(body.count() > 500);
    }

    #[test]
    fn an_image_of_one_dot_or_a_long_one_is_shown_all_the_same() {
        let palette = Palette::house();
        for (width, height) in [(1, 1), (500, 3), (3, 500)] {
            let image = Image::Cover(Art::new(width, height, [9, 9, 9]));
            let drawn = compose(FRAME, (&image, &palette), None);
            assert_eq!(drawn.pixels[60 * 84], [9, 9, 9], "{width} by {height}");
        }
    }
}
