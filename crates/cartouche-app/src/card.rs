//! A card of the home, drawn in the dots of the words: the last picture of a game melted into its
//! colour, its logo or its name, the light of its edges. Each is made once, away from the
//! interface's thread: see `looks.rs`.

use rune::SvgRasterOptions;

use crate::library::Console;
use crate::palette::{CardColours, Rgb, contrast, lightness, mix};
use crate::pixel::{Art, bayer};
use crate::sprites::{Mark, OUTLINE, Sprite};
use crate::theme::{self, type_};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The picture above, the logo over its end, the words and the buttons below.
    Large,
    /// As wide as a line of small ones: the picture at the right.
    Side,
    /// The logo alone, or the cover with the name.
    Small,
    /// Not a card: the page of a game. Its picture in a frame, whole, and the logo out of it or over
    /// its end. Around both there is nothing.
    Page {
        /// What is drawn when there is no picture at all.
        console: Console,
        is_centred: bool,
    },
}

impl Kind {
    fn is_centred(self) -> bool {
        matches!(
            self,
            Kind::Small
                | Kind::Page {
                    is_centred: true,
                    ..
                }
        )
    }
}

/// What is around the picture of a page, in dots: on three sides, then under it.
pub(crate) const FRAME: usize = 3;
pub(crate) const FRAME_UNDER: usize = 8;

/// The face of a card, in dots, from its top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cut {
    pub kind: Kind,
    pub width: u16,
    pub height: u16,
    /// Where the picture is seen: its left, its top, its width and its height.
    pub picture: [u16; 4],
    /// What the logo or the name has.
    pub sign: [u16; 4],
    /// The strip of a small one, for its words.
    pub foot: u16,
    /// Those words are the name of the game: a cover is not written on too.
    pub is_named_below: bool,
    /// The screen's pixels to a dot.
    pub dot: u16,
}

impl Cut {
    /// Where a picture of this size goes, in the screen's pixels: whole ones to each of its own, as
    /// few as cover the place, its middle in the middle.
    pub fn picture_at(&self, (width, height): (usize, usize)) -> [i32; 4] {
        let [x, y, wide, high] = self.picture.map(|dots| i32::from(dots * self.dot));
        let (width, height) = (width.max(1) as i32, height.max(1) as i32);
        let zoom = |place: i32, side: i32| (place + side - 1) / side;
        let zoom = zoom(wide, width).max(zoom(high, height)).max(1);
        let (width, height) = (width * zoom, height * zoom);
        [
            x + (wide - width) / 2,
            y + (high - height) / 2,
            width,
            height,
        ]
    }
}

impl Cut {
    /// What a cover is brought to when it takes the place of the picture: about as large as a game's
    /// own pixels, at a whole number of the screen's.
    pub(crate) fn cover_size(&self) -> (usize, usize) {
        let [_, _, wide, high] = self.picture.map(|dots| usize::from(dots * self.dot));
        let pixel = wide.max(high).div_ceil(120).max(1);
        (wide.div_ceil(pixel).max(1), high.div_ceil(pixel).max(1))
    }
}

/// What a game has to be shown with.
#[derive(Default)]
pub(crate) struct Has {
    /// Its last picture, or its cover, is seen under the card.
    pub has_picture: bool,
    pub cover: Option<Art>,
    pub logo: Option<Sprite>,
    pub name: String,
}

/// The dots over the picture, with holes where it is seen, and whether the game is named there:
/// not when its name is in letters that ours has not.
pub(crate) fn draw(cut: &Cut, has: &Has, colours: &CardColours) -> (Sprite, bool) {
    let [_, _, wide, high] = cut.sign.map(usize::from);
    let logo = has.logo.as_ref();
    let sign = logo
        .and_then(|logo| logo_in(logo, (wide, high), colours))
        .or_else(|| {
            let is_seen = cut.is_named_below && has.cover.is_some();
            (!is_seen)
                .then(|| name_in(&has.name, (wide, high), cut.kind, colours))
                .flatten()
        });
    let mut face = Sprite::new(cut.width.into(), cut.height.into());
    match cut.kind {
        Kind::Small => small(&mut face, cut, has, sign.as_ref(), colours),
        Kind::Page { console, .. } => framed(&mut face, cut, has.has_picture, console, colours),
        _ => melted(&mut face, cut, has.has_picture, colours),
    }
    if let Some(sign) = &sign {
        let (x, y) = place(cut, sign, has);
        if cut.kind == Kind::Small {
            shade(&mut face, sign, (x + 2, y + 3), colours.deep);
        }
        face.put(sign, (x, y));
    }
    if !matches!(cut.kind, Kind::Page { .. }) {
        edges(&mut face, colours);
    }
    (face, sign.is_some())
}

/// Where a logo or a name goes.
fn place(cut: &Cut, sign: &Sprite, has: &Has) -> (usize, usize) {
    let [x, y, wide, high] = cut.sign.map(usize::from);
    let (free_x, free_y) = (
        wide.saturating_sub(sign.width),
        high.saturating_sub(sign.height),
    );
    match cut.kind {
        // It stands on the words, and a little higher when there is only the colour above.
        Kind::Large if has.has_picture => (x, y + free_y),
        Kind::Large => (x, (y + free_y) * 3 / 5),
        Kind::Side => (x, y + free_y / 2),
        // On the words under it.
        Kind::Page {
            is_centred: true, ..
        } => (x + free_x / 2, y + free_y),
        Kind::Page { .. } => (x, y + free_y / 2),
        Kind::Small if has.logo.is_none() && has.cover.is_some() => (x + free_x / 2, y + free_y),
        Kind::Small => (x + free_x / 2, y + free_y / 2),
    }
}

/// The frame of the picture of a page, or the console of the game when there is no picture.
fn framed(
    face: &mut Sprite,
    cut: &Cut,
    has_picture: bool,
    console: Console,
    colours: &CardColours,
) {
    const LIGHT: usize = 2;
    const BASE: usize = 4;
    let [left, top, wide, high] = cut.picture.map(usize::from);
    let mark = match console {
        Console::Ds => Mark::Ds,
        Console::Gba => Mark::Gba,
    };
    let art = mark.drawn(OUTLINE);
    let size = (high / 2 / art.height).min(wide / 2 / art.width).max(1);
    let (art_left, art_top) = (
        wide.saturating_sub(art.width * size) / 2,
        (high * 44 / 100).saturating_sub(art.height * size / 2),
    );
    for y in 0..high + FRAME + FRAME_UNDER {
        for x in 0..wide + 2 * FRAME {
            // From the picture.
            let inside = |at: usize, long: usize| at.checked_sub(FRAME).filter(|at| *at < long);
            let colour = if let (Some(i), Some(j)) = (inside(x, wide), inside(y, high)) {
                if has_picture {
                    continue;
                }
                let dither = bayer(i / 2 % 8, j / 2 % 8);
                let part = |at: usize, from: usize, long: usize| {
                    at.checked_sub(from)
                        .map(|at| at / size)
                        .filter(|at| *at < long)
                };
                let on = part(i, art_left, art.width).zip(part(j, art_top, art.height));
                if on.is_some_and(|(x, y)| art.at(x, y).is_some()) {
                    let down = (j - art_top) as f32 / (art.height * size) as f32;
                    if down > dither {
                        colours.main.face
                    } else {
                        colours.main.light
                    }
                } else {
                    let (wide, high) = (wide as f32, high as f32);
                    let away = (i as f32 - wide / 2.0).hypot(j as f32 - high * 0.45);
                    let tone = 3.2 - away / wide * 4.6 + dither;
                    colours.tones[tone.clamp(0.0, 3.0) as usize]
                }
            } else {
                let is_ring =
                    |at: usize, long: usize| (FRAME - LIGHT..long + FRAME + LIGHT).contains(&at);
                let is_across = is_ring(x, wide);
                if is_across && is_ring(y, high) {
                    colours.light
                } else if is_across && (0..BASE).contains(&(y.wrapping_sub(high + FRAME + LIGHT))) {
                    colours.base
                } else {
                    OUTLINE
                }
            };
            face.set(left + x - FRAME, top + y - FRAME, colour);
        }
    }
}

/// The colour of a large card, which takes over from the picture dot after dot.
fn melted(face: &mut Sprite, cut: &Cut, has_picture: bool, colours: &CardColours) {
    // Its dots are twice those of the words.
    let half = |dots: usize| dots as f32 / 2.0;
    let (wide, high) = (half(face.width), half(face.height));
    let [left, _, _, bottom] = cut.picture.map(|dots| half(dots.into()));
    for y in 0..face.height {
        for x in 0..face.width {
            let (i, j) = ((x / 2) as f32, (y / 2) as f32);
            let dither = bayer(x / 2 % 8, y / 2 % 8);
            let (over, tone) = match (has_picture, cut.kind) {
                (false, _) => {
                    let away = (i - wide / 2.0).hypot(j - high * 0.4);
                    (1.0, 2.9 - away / wide * 3.0)
                }
                (true, Kind::Side) => (1.0 - (i - left) / (wide * 0.17), 1.6 - i / wide * 1.4),
                (true, _) => (
                    1.0 - (bottom - j) / (high * 0.16),
                    1.7 - (j - bottom) / (high - bottom).max(1.0) * 1.5,
                ),
            };
            if over > dither {
                let tone = (tone + dither).clamp(0.0, 3.0) as usize;
                face.set(x, y, colours.tones[tone]);
            }
        }
    }
}

/// A small one: its colour, lit from its middle, or the cover when nothing else shows the game.
fn small(face: &mut Sprite, cut: &Cut, has: &Has, sign: Option<&Sprite>, colours: &CardColours) {
    let (width, height) = (face.width, face.height);
    let above = height - usize::from(cut.foot);
    let cell = width.div_ceil(96);
    let cover = has.cover.as_ref().filter(|_| has.logo.is_none());
    let cover = cover.map(|cover| {
        let (columns, lines) = (width.div_ceil(cell), above.div_ceil(cell));
        let mut cover = cover.as_pixels(columns, lines);
        for pixel in &mut cover.pixels {
            *pixel = lit(*pixel, colours.tones[2]);
        }
        cover
    });
    let named = sign.map_or(0, |sign| sign.height) as f32;
    for y in 0..height {
        for x in 0..width {
            let dither = bayer(x / 2 % 8, y / 2 % 8);
            let (across, down) = (x as f32 / width as f32, y as f32 / above as f32);
            let colour = if y >= above {
                if y == above {
                    colours.tones[3]
                } else {
                    colours.base
                }
            } else if let Some(cover) = &cover {
                // The name is over the colour of the card, however many lines it has.
                let from = (1.0 - (named + 8.0) / above as f32).min(0.42);
                if (down - from) / 0.3 < dither {
                    cover.pixels[y / cell * cover.width + x / cell]
                } else {
                    colours.tones[usize::from(dither < 0.3)]
                }
            } else {
                let tone = 3.1 - (across - 0.5).hypot((down - 0.5) * 0.8) * 3.2;
                colours.tones[(tone + dither).clamp(0.0, 4.0) as usize]
            };
            face.set(x, y, colour);
        }
    }
}

/// A cover that is nearly black would be a hole in the ground: its blacks take some of the colour
/// of the card.
fn lit(pixel: Rgb, colour: Rgb) -> Rgb {
    const DARK: f32 = 0.42;
    let light = lightness(pixel);
    if light < DARK {
        mix(pixel, colour, 0.8 * (1.0 - light / DARK))
    } else {
        pixel
    }
}

/// Light above, a line around, and the corners cut.
fn edges(face: &mut Sprite, colours: &CardColours) {
    let (width, height) = (face.width, face.height);
    for y in 0..height {
        for x in 0..width {
            let (i, j) = (x.min(width - 1 - x), y.min(height - 1 - y));
            if i / 2 + j / 2 < 2 {
                face.set(x, y, OUTLINE);
            } else if y < 2 && i >= 4 {
                face.set(x, y, colours.light);
            } else if (i == 0 && j >= 4) || (y == height - 1 && i >= 4) {
                face.set(x, y, colours.line);
            }
        }
    }
}

/// What a logo throws on the card: every other dot.
fn shade(face: &mut Sprite, sign: &Sprite, (left, top): (usize, usize), colour: Rgb) {
    for y in 0..sign.height {
        for x in 0..sign.width {
            if sign.at(x, y).is_some() && (left + x + top + y).is_multiple_of(2) {
                face.set(left + x, top + y, colour);
            }
        }
    }
}

/// The colours a logo is brought to.
const LOGO_COLOURS: usize = 16;

/// A logo of any size and shape, brought to the dots of a place, with a line around that makes it
/// stand out. `None` when nothing of it is left.
fn logo_in(logo: &Sprite, (wide, high): (usize, usize), colours: &CardColours) -> Option<Sprite> {
    let [left, top, width, height] = drawn(logo)?;
    // Its line, and as much around.
    let (wide, high) = (wide.checked_sub(4)?.max(1), high.checked_sub(4)?.max(1));
    let scale = (wide as f32 / width as f32).min(high as f32 / height as f32);
    let side = |long: usize, most: usize| ((long as f32 * scale).round() as usize).clamp(1, most);
    let (columns, lines) = (side(width, wide), side(height, high));
    // Of each dot: the mean of what is drawn in it.
    let mean = |x: usize, y: usize| -> Option<Rgb> {
        let part = |at: usize, count: usize, long: usize| {
            let from = at * long / count;
            from..((at + 1) * long / count).max(from + 1)
        };
        let (across, down) = (part(x, columns, width), part(y, lines, height));
        let all = across.len() * down.len();
        let (mut sums, mut opaque) = ([0.0; 3], 0.0);
        for j in down {
            for i in across.clone() {
                let at = ((top + j) * logo.width + left + i) * 4;
                let alpha = f32::from(logo.rgba[at + 3]) / 255.0;
                opaque += alpha;
                for (sum, value) in sums.iter_mut().zip(&logo.rgba[at..at + 3]) {
                    *sum += f32::from(*value) * alpha;
                }
            }
        }
        (opaque > all as f32 * 0.5).then(|| sums.map(|sum| (sum / opaque).round() as u8))
    };
    let dots: Vec<_> = (0..columns * lines)
        .map(|at| mean(at % columns, at / columns))
        .collect();
    let on = |x: i32, y: i32| {
        let inside = (0..columns as i32).contains(&x) && (0..lines as i32).contains(&y);
        inside.then(|| dots[y as usize * columns + x as usize])?
    };
    // The means took some of its sharpness away.
    let sharp = |at: usize| -> Option<Rgb> {
        let (x, y) = ((at % columns) as i32, (at / columns) as i32);
        let dot = dots[at]?;
        let around: Vec<_> = NEXT.iter().filter_map(|(i, j)| on(x + i, y + j)).collect();
        Some([0, 1, 2].map(|channel| {
            let sum: f32 = around.iter().map(|dot| f32::from(dot[channel])).sum();
            let own = f32::from(dot[channel]);
            let mean = if around.is_empty() {
                own
            } else {
                sum / around.len() as f32
            };
            (own + (own - mean) * 0.45).clamp(0.0, 255.0) as u8
        }))
    };
    let sharp: Vec<_> = (0..dots.len()).map(sharp).collect();
    let pixels: Vec<Rgb> = sharp.iter().flatten().copied().collect();
    if pixels.is_empty() {
        return None;
    }
    // Dark at its own edge, a dark line would leave it in the dark of the card.
    let edge: Vec<_> = (0..dots.len())
        .filter(|at| {
            let (x, y) = ((at % columns) as i32, (at / columns) as i32);
            NEXT.iter().any(|(i, j)| on(x + i, y + j).is_none())
        })
        .filter_map(|at| dots[at])
        .collect();
    let dark = edge.iter().filter(|dot| contrast(**dot, OUTLINE) < 2.4);
    let line = if dark.count() * 2 > edge.len() {
        colours.light
    } else {
        OUTLINE
    };
    let few = Art {
        width: pixels.len(),
        height: 1,
        pixels,
    }
    .with_colours(LOGO_COLOURS);
    let mut few = few.pixels.into_iter();
    let mut sign = Sprite::new(columns + 4, lines + 4);
    for (at, dot) in sharp.iter().enumerate() {
        if dot.is_some()
            && let Some(colour) = few.next()
        {
            sign.set(at % columns + 2, at / columns + 2, colour);
        }
    }
    outline(&mut sign, line);
    Some(sign)
}

const NEXT: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// What is not empty of a picture.
fn drawn(logo: &Sprite) -> Option<[usize; 4]> {
    let is_on = |x: usize, y: usize| logo.rgba[(y * logo.width + x) * 4 + 3] > 120;
    let mut lines = (0..logo.height).filter(|y| (0..logo.width).any(|x| is_on(x, *y)));
    let top = lines.next()?;
    let bottom = lines.next_back().unwrap_or(top);
    let mut columns = (0..logo.width).filter(|x| (top..=bottom).any(|y| is_on(*x, y)));
    let left = columns.next()?;
    let right = columns.next_back().unwrap_or(left);
    Some([left, top, right + 1 - left, bottom + 1 - top])
}

fn outline(sign: &mut Sprite, colour: Rgb) {
    let before = sign.clone();
    for y in 0..sign.height {
        for x in 0..sign.width {
            let is_on = |(i, j): &(i32, i32)| {
                let (x, y) = (x as i32 + i, y as i32 + j);
                let inside =
                    (0..before.width as i32).contains(&x) && (0..before.height as i32).contains(&y);
                inside && before.at(x as usize, y as usize).is_some()
            };
            if before.at(x, y).is_none() && NEXT.iter().any(is_on) {
                sign.set(x, y, colour);
            }
        }
    }
}

/// Whether our letters have this one.
fn has_letter(letter: char) -> bool {
    matches!(letter, ' '..='~' | '\u{a0}'..='ž' | 'Ș'..='ț' | '–' | '—' | '‘'..='‚' | '“'..='„' | '…' | '•' | '™' | '€')
}

/// The squares of a word: a square to a dot, 17 lines, a capital from the fourth to the
/// thirteenth.
struct Word {
    width: usize,
    on: Vec<bool>,
}

const LINES: usize = 17;
const SPACE: usize = 4;

impl Word {
    fn new(word: &str) -> Word {
        /// Drawn larger: the middle of a square is on it or not.
        const FINE: usize = 4;
        let letters: String = word
            .chars()
            .take(48)
            .map(|letter| match letter {
                '&' => "&amp;".to_owned(),
                '<' => "&lt;".to_owned(),
                letter => letter.to_string(),
            })
            .collect();
        // No letter is wider.
        let wide = word.chars().take(48).count() * 14 + 2;
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{LINES}" viewBox="0 0 {wide} {LINES}"><text x="0" y="13" font-family="{}" font-size="{}" fill="white">{letters}</text></svg>"#,
            theme::FAMILY,
            type_::SQUARES,
        );
        let options = SvgRasterOptions::new((wide.max(LINES) * FINE) as u32)
            .font_bytes(theme::FONT)
            .fallback_family(theme::FAMILY);
        let empty = Word {
            width: 0,
            on: Vec::new(),
        };
        let Ok((width, _, rgba)) = rune::svg_rgba_with_options(svg.as_bytes(), &options) else {
            return empty;
        };
        if width as usize != wide * FINE {
            return empty;
        }
        let is_on = |x: usize, y: usize| {
            rgba[((y * FINE + FINE / 2) * width as usize + x * FINE + FINE / 2) * 4 + 3] > 127
        };
        let last = (0..wide).rev().find(|x| (0..LINES).any(|y| is_on(*x, y)));
        let width = last.map_or(0, |last| last + 1);
        let on = (0..width * LINES).map(|at| is_on(at % width, at / width));
        Word {
            width,
            on: on.collect(),
        }
    }
}

/// The words of each line, and how wide it is.
type Line<'a> = (Vec<&'a Word>, usize);

fn broken(words: &[Word], most: usize) -> Vec<Line<'_>> {
    let mut lines: Vec<Line> = Vec::new();
    for word in words {
        match lines.last_mut() {
            Some((line, wide)) if *wide + SPACE + word.width <= most => {
                line.push(word);
                *wide += SPACE + word.width;
            }
            _ => lines.push((vec![word], word.width)),
        }
    }
    lines
}

/// The name of a game in relief, as large as the place allows. `None` when our letters do not have
/// all of it.
fn name_in(
    name: &str,
    (wide, high): (usize, usize),
    kind: Kind,
    colours: &CardColours,
) -> Option<Sprite> {
    if !name.chars().all(has_letter) {
        return None;
    }
    let words: Vec<_> = name.split_whitespace().map(Word::new).collect();
    if words.is_empty() || wide < 24 || high < 18 {
        return None;
    }
    let (wide_in, high_in) = (wide - 8, high - 8);
    let largest = if kind == Kind::Small { 3 } else { 6 };
    let fits = |size: &usize| {
        let lines = broken(&words, wide_in / size);
        let widest = lines.iter().map(|(_, wide)| wide * size).max();
        widest <= Some(wide_in) && lines.len() * 12 * size + size <= high_in
    };
    let size = (1..=largest).rev().find(fits).unwrap_or(1);
    let mut lines = broken(&words, wide_in / size);
    // A long name in a low card: its lines are closer, then the last ones are not there.
    let step = if size == 1 && lines.len() * 12 + 1 > high_in {
        11
    } else {
        12 * size
    };
    let more = Word::new("…");
    let most = (high_in.saturating_sub(1) / step).max(1);
    if lines.len() > most {
        lines.truncate(most);
        if let Some((line, long)) = lines.last_mut() {
            while line.len() > 1 && *long + more.width + 1 > wide_in {
                *long -= SPACE + line.pop().map_or(0, |word| word.width);
            }
            line.push(&more);
            *long = (*long + 1 + more.width).min(wide_in);
        }
    }
    let widest = lines.iter().map(|(_, wide)| *wide).max().unwrap_or(0);
    let width = (widest * size).min(wide_in) + 8;
    let height = lines.len() * step + size + 8;
    // Of each dot, the line of words it is of, counted from one.
    let mut on = vec![0; width * height];
    for (rank, (line, long)) in lines.iter().enumerate() {
        let mut left = if kind.is_centred() {
            (width.saturating_sub(long * size)) / 2
        } else {
            4
        };
        for word in line {
            for at in 0..word.on.len() * size * size {
                let (x, y) = (at % (word.width * size), at / (word.width * size));
                let is_on = word.on[y / size * word.width + x / size];
                let y = (3 + rank * step + y).checked_sub(2 * size);
                if let (true, Some(y)) = (is_on, y)
                    && left + x < width - 2
                    && y < height
                {
                    on[y * width + left + x] = rank + 1;
                }
            }
            let gap = if std::ptr::eq(*word, &more) { 1 } else { SPACE };
            left += (word.width + gap) * size;
        }
    }
    let of = |x: usize, y: usize| on[y * width + x];
    let mut sign = Sprite::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let rank = of(x, y);
            if rank > 0 {
                let down = y as f32 - 3.0 - ((rank - 1) * step) as f32;
                let part = down / (11 * size) as f32 * 1.3 - 0.2;
                let colour = if y == 0 || of(x, y - 1) == 0 {
                    [255; 3]
                } else if part > bayer(x % 8, y % 8) {
                    colours.main.face
                } else {
                    colours.main.light
                };
                sign.set(x, y, colour);
            } else if (1..=size).any(|above| y >= above && of(x, y - above) > 0) {
                sign.set(x, y, colours.deep);
            }
        }
    }
    outline(&mut sign, OUTLINE);
    Some(sign)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Palette;

    const BLACK: Rgb = [6, 6, 8];

    fn colours() -> CardColours {
        Palette::named("Moss Harbour").card
    }

    /// A block of one colour in the middle of nothing.
    fn logo(width: usize, height: usize, colour: Rgb) -> Sprite {
        let mut logo = Sprite::new(width + 20, height + 10);
        for y in 0..height {
            for x in 0..width {
                logo.set(x + 10, y + 5, colour);
            }
        }
        logo
    }

    fn large() -> Cut {
        Cut {
            kind: Kind::Large,
            width: 252,
            height: 270,
            picture: [0, 0, 252, 180],
            sign: [9, 140, 190, 60],
            foot: 0,
            is_named_below: false,
            dot: 4,
        }
    }

    fn small(width: u16, height: u16) -> Cut {
        Cut {
            kind: Kind::Small,
            width,
            height,
            picture: [0; 4],
            sign: [5, 17, width - 10, height - 23],
            foot: 0,
            is_named_below: false,
            dot: 4,
        }
    }

    #[test]
    fn a_logo_of_any_shape_fits_its_place_and_keeps_its_proportions() {
        for (width, height) in [
            (1024, 90),
            (900, 1024),
            (300, 300),
            (12, 5),
            (1000, 3),
            (2, 700),
        ] {
            let logo = logo(width, height, [240, 200, 20]);
            for place in [(190, 60), (100, 40), (60, 20)] {
                let sign = logo_in(&logo, place, &colours()).expect("a logo");
                let what = format!("{width} by {height} in {place:?}");
                assert!(sign.width <= place.0 && sign.height <= place.1, "{what}");
                let (wide, high) = ((sign.width - 4) as f32, (sign.height - 4) as f32);
                // It takes one of the two sides whole.
                assert!(sign.width == place.0 || sign.height == place.1, "{what}");
                let wanted = width as f32 / height as f32;
                let off = (wide / wanted - high)
                    .abs()
                    .min((high * wanted - wide).abs());
                assert!(off <= 1.0, "{what}: {wide} by {high}");
            }
        }
    }

    #[test]
    fn a_logo_nearly_black_or_white_stands_out_from_the_card() {
        for (colour, name) in [
            (BLACK, "black"),
            ([250; 3], "white"),
            ([30, 60, 160], "blue"),
        ] {
            let sign = logo_in(&logo(200, 80, colour), (120, 50), &colours()).unwrap();
            let middle = sign.height / 2;
            let (line, inside) = (sign.at(1, middle).unwrap(), sign.at(2, middle).unwrap());
            assert!(contrast(line, inside) >= 1.6, "{name}: {line:?} {inside:?}");
            let stands_out = |ground: Rgb| contrast(line, ground).max(contrast(inside, ground));
            for ground in colours().tones {
                assert!(stands_out(ground) >= 1.5, "{name} over {ground:?}");
            }
        }
    }

    #[test]
    fn an_empty_logo_leaves_the_name() {
        let empty = Sprite::new(300, 100);
        assert_eq!(logo_in(&empty, (120, 50), &colours()), None);
        let has = |logo| Has {
            logo,
            name: "Moss Harbour".into(),
            ..Has::default()
        };
        let cut = small(120, 70);
        let (with, is_named) = draw(&cut, &has(Some(empty)), &colours());
        assert!(is_named);
        assert_eq!(with, draw(&cut, &has(None), &colours()).0);
    }

    #[test]
    fn a_name_fits_whatever_its_length_and_is_large_when_it_is_short() {
        let long = "The Extraordinarily Long Adventures of the Lighthouse Keepers: Chapter Two";
        let names = [
            "Io",
            "Moss Harbour",
            "Élan & Cœur <3",
            long,
            &"W".repeat(90),
        ];
        for name in names {
            for kind in [Kind::Large, Kind::Small] {
                for place in [(190, 60), (100, 40), (70, 26)] {
                    let sign = name_in(name, place, kind, &colours()).expect(name);
                    let size = (sign.width, sign.height);
                    assert!(size.0 <= place.0 && size.1 <= place.1, "{name}: {size:?}");
                    let has = |colour| {
                        (0..size.0 * size.1)
                            .any(|at| sign.at(at % size.0, at / size.0) == Some(colour))
                    };
                    assert!(has([255; 3]) && has(OUTLINE), "{name}");
                }
            }
        }
        let high = |name| {
            name_in(name, (190, 60), Kind::Large, &colours())
                .unwrap()
                .height
        };
        assert!(high("Io") > 40);
    }

    #[test]
    fn a_name_in_other_letters_is_left_to_the_system() {
        let has = Has {
            name: "ポケット".into(),
            ..Has::default()
        };
        assert!(!draw(&small(120, 70), &has, &colours()).1);
    }

    #[test]
    fn the_last_picture_is_whole_pixels_of_the_screen_and_covers_its_place() {
        for size in [(240, 160), (256, 192), (13, 400)] {
            for dot in 1..=5 {
                let cut = Cut { dot, ..large() };
                let [x, y, width, height] = cut.picture_at(size);
                let zoom = width / size.0 as i32;
                assert_eq!(
                    (width, height),
                    (size.0 as i32 * zoom, size.1 as i32 * zoom)
                );
                let [_, _, wide, high] = cut.picture.map(|dots| i32::from(dots * dot));
                assert!(x <= 0 && y <= 0 && x + width >= wide && y + height >= high);
            }
        }
    }

    #[test]
    fn the_picture_is_seen_as_it_is_then_melts_into_the_colour_of_the_game() {
        let has = Has {
            has_picture: true,
            name: "Moss Harbour".into(),
            ..Has::default()
        };
        let cut = large();
        let (face, _) = draw(&cut, &has, &colours());
        let holes = |y: usize| (2..250).filter(|x| face.at(*x, y).is_none()).count();
        assert_eq!(holes(60), 248, "nothing over its middle");
        // Beside the name.
        let beside = |y: usize| (200..250).filter(|x| face.at(*x, y).is_none()).count();
        assert!((10..40).contains(&beside(160)), "{}", beside(160));
        for y in 180..270 {
            assert_eq!(holes(y), 0, "line {y}");
        }
        let tones = colours().tones;
        assert!((2..250).all(|x| face.at(x, 240).is_some_and(|dot| tones.contains(&dot))));
    }

    #[test]
    fn a_nearly_black_cover_is_not_a_hole_in_the_ground() {
        let has = Has {
            cover: Some(Art::new(60, 80, BLACK)),
            name: "Moss Harbour".into(),
            ..Has::default()
        };
        let (face, _) = draw(&small(120, 80), &has, &colours());
        let cover = face.at(60, 6).unwrap();
        assert!(lightness(cover) > lightness(crate::palette::slate()[3]) + 0.05);
        assert_eq!(face.at(60, 0), Some(colours().light));
        assert_eq!(face.at(0, 40), Some(colours().line));
    }
}
