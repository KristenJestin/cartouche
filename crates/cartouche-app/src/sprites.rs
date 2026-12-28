//! What is drawn in pixels on every screen: the buttons, their icons, the dither at the end
//! of a picture, a small drawing of a placement. Each is a small image whose pixels are the squares
//! seen on the screen.

use cartouche_core::layout::{Button, Fitted, Part};

use crate::palette::{KeyColours, Keys, Palette, Rgb, SlabColours, mix};
use crate::pixel::bayer;
use crate::press::Pose;

/// Around a button, for what shows beside the thumb that holds it.
pub(crate) const GLOW: usize = 4;
/// Under its face: what is seen of its side.
pub(crate) const LIP: usize = 2;

/// An image with holes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sprite {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Sprite {
    pub fn new(width: usize, height: usize) -> Sprite {
        Sprite {
            width,
            height,
            rgba: vec![0; width * height * 4],
        }
    }

    pub fn set(&mut self, x: usize, y: usize, [red, green, blue]: Rgb) {
        if x < self.width && y < self.height {
            let at = (y * self.width + x) * 4;
            self.rgba[at..at + 4].copy_from_slice(&[red, green, blue, 255]);
        }
    }

    pub fn at(&self, x: usize, y: usize) -> Option<Rgb> {
        let at = (y * self.width + x) * 4;
        (self.rgba[at + 3] > 0).then(|| [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2]])
    }

    /// Another one over it, from a point.
    pub fn put(&mut self, other: &Sprite, (left, top): (usize, usize)) {
        for y in 0..other.height {
            for x in 0..other.width {
                if let Some(colour) = other.at(x, y) {
                    self.set(left + x, top + y, colour);
                }
            }
        }
    }

    fn fill(&mut self, [x, y, width, height]: [usize; 4], colour: Rgb) {
        for y in y..y + height {
            for x in x..x + width {
                self.set(x, y, colour);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Shape {
    Round,
    Block,
    Cross,
}

impl Shape {
    /// Whether the middle of a square is in the shape, `width` by `height`.
    fn covers(self, x: usize, y: usize, width: usize, height: usize) -> bool {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let (w, h) = (width as f32, height as f32);
        match self {
            Shape::Round => {
                (x - w / 2.0).powi(2) + (y - h / 2.0).powi(2) <= (w / 2.0).powi(2) + 0.3
            }
            Shape::Block => {
                // Its corners lack a few squares.
                const CUT: f32 = 3.0;
                let away = |at: f32, side: f32| (CUT - at).max(at - (side - CUT)).max(0.0);
                away(x, w).powi(2) + away(y, h).powi(2) <= CUT * CUT + 0.3
            }
            Shape::Cross => {
                let from = (w - arm(width) as f32) / 2.0;
                let to = w - from;
                let is_in = |at: f32| at > from && at < to;
                let at_end = |at: f32| at < 1.0 || at > w - 1.0;
                let at_side = |at: f32| at < from + 1.0 || at > to - 1.0;
                (is_in(x) && !(at_end(y) && at_side(x))) || (is_in(y) && !(at_end(x) && at_side(y)))
            }
        }
    }
}

/// How wide an arm of the cross is. As even or odd as the cross: it is in its middle.
fn arm(side: usize) -> usize {
    (side as f32 * 0.17).round() as usize * 2 + side % 2
}

/// The directions of the cross, up first, then clockwise.
const WAYS: [(Button, f32, f32); 4] = [
    (Button::Up, 0.0, -1.0),
    (Button::Right, 1.0, 0.0),
    (Button::Down, 0.0, 1.0),
    (Button::Left, -1.0, 0.0),
];
/// At rest, then the four directions and their diagonals.
pub(crate) const CROSSES: usize = 9;

/// Which image of the cross shows these directions. Two that are opposite, by two thumbs, show
/// nothing.
pub(crate) fn cross(held: &[Button]) -> usize {
    let is = |way: usize| i32::from(held.contains(&WAYS[way].0));
    let (down, right) = (is(2) - is(0), is(1) - is(3));
    match (right, down) {
        (0, -1) => 1,
        (1, -1) => 2,
        (1, 0) => 3,
        (1, 1) => 4,
        (0, 1) => 5,
        (-1, 1) => 6,
        (-1, 0) => 7,
        (-1, -1) => 8,
        _ => 0,
    }
}

/// Whether an arm is held in an image of the cross.
fn is_way_held(cross: usize, way: usize) -> bool {
    let straight = way * 2 + 1;
    cross == straight
        || cross > 0 && cross.is_multiple_of(2) && {
            let before = cross - 1;
            let after = cross % 8 + 1;
            straight == before || straight == after
        }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Drawn {
    Up,
    /// Lower by a square, lit, with dots around.
    Held,
    /// There is nothing to press.
    Off,
    /// Of the cross: see [`cross`].
    Ways(usize),
}

/// A button of `width` by `height` squares, with [`GLOW`] around and [`LIP`] under.
pub(crate) fn button(
    shape: Shape,
    (width, height): (usize, usize),
    colours: &KeyColours,
    held: Rgb,
    drawn: Drawn,
) -> Sprite {
    let mut sprite = Sprite::new(width + 2 * GLOW, height + LIP + 2 * GLOW);
    let covers = |x: i32, y: i32| {
        let inside = |at: i32, side: usize| usize::try_from(at).ok().filter(|at| *at < side);
        match (inside(x, width), inside(y, height)) {
            (Some(x), Some(y)) => shape.covers(x, y, width, height),
            _ => false,
        }
    };
    let ways = match drawn {
        Drawn::Ways(ways) => ways,
        _ => 0,
    };
    let is_held = drawn == Drawn::Held || ways > 0;
    let is_lit = |x: i32, y: i32| {
        if ways == 0 {
            return is_held;
        }
        let half = width as f32 / 2.0;
        let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
        // An arm stops where the next one starts, and before the middle.
        dx.hypot(dy) > arm(width) as f32 * 0.64
            && WAYS.iter().enumerate().any(|(way, (_, vx, vy))| {
                let along = dx * vx + dy * vy;
                let across = (dx * vy).abs() + (dy * vx).abs();
                is_way_held(ways, way) && along > 0.0 && along >= across - 0.01
            })
    };
    let glow = GLOW as i32;
    let (w, h) = (width as i32, height as i32);
    if is_held {
        // How far each square is from what is lit. Only its edge is looked from: this is made while
        // a game runs.
        let wide = width + 2 * GLOW;
        let mut far = vec![i32::MAX; wide * (height + LIP + 2 * GLOW)];
        let at = |x: i32, y: i32| (y + glow) as usize * wide + (x + glow) as usize;
        let shines = |x: i32, y: i32| covers(x, y) && is_lit(x, y);
        for y in 0..h {
            for x in (0..w).filter(|x| shines(*x, y)) {
                far[at(x, y + 1)] = 0;
                let next = [(0, -1), (0, 1), (-1, 0), (1, 0)];
                if next.iter().all(|(i, j)| shines(x + i, y + j)) {
                    continue;
                }
                for j in -glow..=glow {
                    for i in -glow..=glow {
                        let near = &mut far[at(x + i, y + 1 + j)];
                        *near = (*near).min(i * i + j * j);
                    }
                }
            }
        }
        for y in -glow..h + glow + LIP as i32 {
            for x in -glow..w + glow {
                let far = far[at(x, y)];
                if far == 0 || far > glow * glow {
                    continue;
                }
                let amount = 1.05 - (far as f32).sqrt() / (glow as f32 + 0.6);
                if amount > bayer((x + 8) as usize % 8, (y + 8) as usize % 8) {
                    sprite.set((x + glow) as usize, (y + glow) as usize, held);
                }
            }
        }
    }
    let down = i32::from(is_held);
    for y in 0..h + LIP as i32 {
        for x in 0..w {
            let colour = if drawn == Drawn::Off {
                let is_edge = [(0, -1), (0, 1), (-1, 0), (1, 0)]
                    .iter()
                    .any(|(i, j)| !covers(x + i, y + j));
                match covers(x, y) {
                    true if is_edge => Some(colours.edge),
                    true if (x + y) % 2 == 1 => Some(colours.lip),
                    _ => None,
                }
            } else if covers(x, y - down) {
                Some(if is_held && is_lit(x, y - down) {
                    held
                } else if !covers(x, y - 1 - down) {
                    colours.edge
                } else {
                    colours.face
                })
            } else {
                let is_side = (1 + down..=LIP as i32).any(|above| covers(x, y - above));
                is_side.then_some(colours.lip)
            };
            if let Some(colour) = colour {
                sprite.set((x + glow) as usize, (y + glow) as usize, colour);
            }
        }
    }
    sprite
}

/// What a slab stands on, in squares: it is seen of it at rest.
pub(crate) const BASE: usize = 4;
/// Around a slab, for its shadow and for the ring of the focus.
pub(crate) const MARGIN: usize = 7;
const DARK: Rgb = [0x05, 0x05, 0x0c];
/// Around a logo, and what is cut of a card.
pub(crate) const OUTLINE: Rgb = [0x0b, 0x08, 0x20];

impl Pose {
    /// How much lower than at rest the slab is, in squares.
    pub fn lower(self) -> i32 {
        match self {
            Pose::Rest => 0,
            Pose::Hover | Pose::Focus => -1,
            Pose::Over => -2,
            Pose::Mid => 1,
            Pose::Down | Pose::Off => 3,
        }
    }
}

/// What a card of `width` by `height` squares stands on, its base included, with [`MARGIN`] around:
/// all of it but its face, which goes down with the press.
pub(crate) fn stand((width, height): (usize, usize), base: Rgb, ring: Rgb, pose: Pose) -> Sprite {
    let mut sprite = Sprite::new(width + 2 * MARGIN, height + 2 * MARGIN);
    let (w, h) = (width as i32, height.saturating_sub(BASE) as i32);
    let margin = MARGIN as i32;
    let block = |x: i32, y: i32| {
        let inside = (0..w).contains(&x) && (0..h).contains(&y);
        inside && x.min(w - 1 - x) / 2 + y.min(h - 1 - y) / 2 >= 2
    };
    let is_on = |x: i32, y: i32| block(x, y - pose.lower()) || block(x, y - BASE as i32);
    let near = |x: i32, y: i32, away: i32| {
        (-away..=away).any(|j| {
            let i = away - j.abs();
            is_on(x + i, y + j) || is_on(x - i, y + j)
        })
    };
    let shadow = BASE as i32 + if pose == Pose::Down { 1 } else { 3 };
    for y in -margin..height as i32 + margin {
        for x in -margin..w + margin {
            let colour = if is_on(x, y) {
                base
            } else if near(x, y, 1) {
                OUTLINE
            } else if pose == Pose::Focus && (2..=4).any(|away| near(x, y, away)) {
                ring
            } else if block(x, y - shadow) {
                DARK
            } else {
                continue;
            };
            sprite.set((x + margin) as usize, (y + margin) as usize, colour);
        }
    }
    sprite
}

/// The place of a game that is not there yet: its edge in dashes.
pub(crate) fn dashes((width, height): (usize, usize), ink: Rgb, field: Rgb) -> Sprite {
    let mut sprite = Sprite::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let (i, j) = (x.min(width - 1 - x), y.min(height - 1 - y));
            if i / 2 + j / 2 < 2 {
                continue;
            }
            let is_edge = i < 2 || j < 2 || i / 2 + j / 2 == 2;
            let along = if j < 2 { x } else { y };
            if is_edge {
                if along / 4 % 2 == 0 {
                    sprite.set(x, y, ink);
                }
            } else if bayer(x / 2 % 8, y / 2 % 8) < 0.5 {
                sprite.set(x, y, field);
            }
        }
    }
    sprite
}

/// A button of `width` by `height` squares, its base included, with [`MARGIN`] around: a slab on a
/// base, which it goes down on.
pub(crate) fn slab(
    (width, height): (usize, usize),
    colours: &SlabColours,
    ring: Rgb,
    pose: Pose,
) -> Sprite {
    let mut sprite = Sprite::new(width + 2 * MARGIN, height + 2 * MARGIN);
    let (w, h) = (width as i32, height.saturating_sub(BASE) as i32);
    let (margin, base) = (MARGIN as i32, BASE as i32);
    // Its corners lack three steps of two squares.
    let block = |x: i32, y: i32| {
        let inside = (0..w).contains(&x) && (0..h).contains(&y);
        inside && x.min(w - 1 - x) / 2 + y.min(h - 1 - y) / 2 >= 2
    };
    let down = pose.lower();
    let (is_off, is_down) = (pose == Pose::Off, pose == Pose::Down);
    let shadow = base + if is_down { 1 } else { 3 };
    let is_face = |x: i32, y: i32| block(x, y - down);
    let is_on = |x: i32, y: i32| is_face(x, y) || !is_off && block(x, y - base);
    let SlabColours {
        light, face, base, ..
    } = *colours;
    let low = mix(face, base, 0.42);
    let face = match pose {
        Pose::Off => mix(face, base, 0.72),
        Pose::Down => mix(face, base, 0.16),
        Pose::Hover | Pose::Focus => mix(face, light, 0.14),
        _ => face,
    };
    let dither = |x: i32, y: i32| bayer((x / 2) as usize % 8, (y / 2) as usize % 8);
    for y in -margin..height as i32 + margin {
        for x in -margin..w + margin {
            let far = (x + margin, y + margin);
            let colour = if is_face(x, y) {
                let line = y - down;
                let part = line as f32 / h as f32;
                let is_top = line < 2 || !is_face(x, y - 2);
                if is_off {
                    let is_even = (far.0 / 2 + far.1 / 2) % 2 == 0;
                    if is_even { face } else { mix(face, base, 0.5) }
                } else if is_top {
                    if is_down { mix(face, base, 0.5) } else { light }
                } else if is_down {
                    let is_low = (0.3 - part) * 1.6 > dither(far.0, far.1);
                    if is_low { low } else { face }
                } else {
                    let is_low = (part - 0.62) * 1.5 > dither(far.0, far.1);
                    if is_low { low } else { face }
                }
            } else if is_on(x, y) {
                base
            } else if [(-1, 0), (1, 0), (0, -1), (0, 1)]
                .iter()
                .any(|(i, j)| is_on(x + i, y + j))
            {
                if is_off { mix(base, DARK, 0.5) } else { DARK }
            } else if !is_off && block(x, y - shadow) {
                DARK
            } else {
                continue;
            };
            sprite.set(far.0 as usize, far.1 as usize, colour);
        }
    }
    if pose == Pose::Focus {
        for y in -margin..height as i32 + margin {
            for x in -margin..w + margin {
                let near = |away: i32| {
                    (-away..=away).any(|j| {
                        let i = away - j.abs();
                        is_on(x + i, y + j) || is_on(x - i, y + j)
                    })
                };
                if !is_on(x, y) && !near(1) && (2..=4).any(near) {
                    sprite.set((x + margin) as usize, (y + margin) as usize, ring);
                }
            }
        }
    }
    sprite
}

/// The cross, with an arrow on each arm.
pub(crate) fn cross_button(side: usize, colours: &KeyColours, keys: &Keys, ways: usize) -> Sprite {
    let mut sprite = button(
        Shape::Cross,
        (side, side),
        colours,
        keys.held,
        Drawn::Ways(ways),
    );
    let down = usize::from(ways > 0);
    // From the end of an arm to the tip of its arrow.
    let from = (side as f32 * 0.09).round() as usize;
    for (way, _) in WAYS.iter().enumerate() {
        let colour = if is_way_held(ways, way) {
            keys.light.ink
        } else {
            keys.light.face
        };
        for line in 0..3 {
            let wide = 2 * line + 2 - side % 2;
            let start = (side - wide) / 2;
            let (near, far) = (from + line, side - 1 - from - line);
            for at in start..start + wide {
                let (x, y) = match way {
                    0 => (at, near),
                    1 => (far, at),
                    2 => (at, far),
                    _ => (near, at),
                };
                sprite.set(x + GLOW, y + GLOW + down, colour);
            }
        }
    }
    sprite
}

/// Where the ground takes over from something, or lets go of it: `depth` squares that go from
/// `from` to `to`, both 1 when it covers everything, and 8 on the other side, to repeat.
pub(crate) fn seam(depth: usize, is_across: bool, (from, to): (f32, f32), colour: Rgb) -> Sprite {
    let (width, height) = if is_across { (depth, 8) } else { (8, depth) };
    let mut sprite = Sprite::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let at = (if is_across { x } else { y } as f32 + 0.5) / depth as f32;
            if from + (to - from) * at > bayer(x % 8, y % 8) {
                sprite.set(x, y, colour);
            }
        }
    }
    sprite
}

/// A placement, `cell` points to a square.
pub(crate) fn miniature(
    fitted: &Fitted,
    window: (f32, f32),
    cell: f32,
    palette: &Palette,
) -> Sprite {
    let cells = |points: f32| (points / cell).round() as usize;
    let keys = palette.keys();
    let mut sprite = Sprite::new(cells(window.0).max(1), cells(window.1).max(1));
    sprite.fill([0, 0, sprite.width, sprite.height], palette.around);
    for (part, place) in &fitted.parts {
        let (x, y) = (cells(place.x), cells(place.y));
        let (width, height) = (cells(place.right()) - x, cells(place.bottom()) - y);
        let (shape, colour) = match part {
            Part::Main => {
                sprite.fill([x, y, width, height], keys.mid.lip);
                sprite.fill([x, y, width, 1], keys.mid.edge);
                continue;
            }
            Part::Second => {
                sprite.fill([x, y, width, height], keys.mid.face);
                sprite.fill([x, y, width, 1], keys.mid.edge);
                continue;
            }
            Part::Dpad => (Shape::Cross, keys.light.face),
            Part::Button(Button::A | Button::B | Button::X | Button::Y) => {
                (Shape::Round, keys.light.face)
            }
            Part::Button(_) => (Shape::Block, keys.light.lip),
            Part::Menu | Part::Swap => (Shape::Block, keys.low.edge),
        };
        // A cross is as high as wide, whatever the rounding.
        let height = if shape == Shape::Block { height } else { width };
        for i in 0..width {
            for j in 0..height {
                // The cut corners of a real button would leave nothing of one this small.
                if shape == Shape::Block || shape.covers(i, j, width, height) {
                    sprite.set(x + i, y + j, colour);
                }
            }
        }
    }
    sprite
}

/// The icons of the game and of its menu, a letter to a square, 11 at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mark {
    Play,
    Snapshot,
    Saves,
    Keys,
    Placement,
    Restart,
    Leave,
    Done,
    Back,
    Menu,
    Swap,
    /// The place where the player is.
    Here,
    /// Into the app, and out of it.
    Import,
    Export,
    Device,
    Server,
    Cancel,
    Search,
    Add,
    Grid,
    /// From the server to this device, and what stops it.
    Get,
    Stop,
    /// The server does not answer.
    Away,
    /// The console of a game.
    Ds,
    Gba,
}

impl Mark {
    fn lines(self) -> &'static [&'static str] {
        match self {
            Mark::Play => &[
                "#.....", "##....", "###...", "####..", "#####.", "######", "#####.", "####..",
                "###...", "##....", "#.....",
            ],
            Mark::Snapshot => &[
                "...#####...",
                "###########",
                "#.........#",
                "#...###...#",
                "#..#...#..#",
                "#..#...#..#",
                "#...###...#",
                "#.........#",
                "###########",
            ],
            Mark::Saves => &[
                "...#####...",
                ".##.....##.",
                ".#...#...#.",
                "#....#....#",
                "#....#....#",
                "#....####.#",
                "#.........#",
                "#.........#",
                ".#.......#.",
                ".##.....##.",
                "...#####...",
            ],
            Mark::Keys => &[
                "..#######..",
                ".#########.",
                "##.####.###",
                "#...##.#.##",
                "##.####.###",
                "###########",
                "###.....###",
                "##.......##",
            ],
            // A screen between a cross and two buttons.
            Mark::Placement => &[
                "###########",
                "#.........#",
                "#.........#",
                "###########",
                "...........",
                "..#......##",
                ".###.....##",
                "..#...##...",
                "......##...",
            ],
            Mark::Restart => &[
                "....####..#",
                "..##....#.#",
                ".#.......##",
                ".#.....####",
                "#..........",
                "#..........",
                "#.........#",
                ".#.......#.",
                ".#.......#.",
                "..##...##..",
                "....###....",
            ],
            Mark::Leave => &[
                "#######....",
                "#.....#....",
                "#.......#..",
                "#.......##.",
                "#..########",
                "#.......##.",
                "#.......#..",
                "#.....#....",
                "#######....",
            ],
            Mark::Done => &[
                ".........##",
                "........##.",
                ".......##..",
                "##....##...",
                ".##..##....",
                "..####.....",
                "...##......",
            ],
            Mark::Back => &[
                "...#......",
                "..##......",
                ".##.......",
                "##########",
                ".##.......",
                "..##......",
                "...#......",
            ],
            Mark::Menu => &[
                "#########",
                ".........",
                ".........",
                "#########",
                ".........",
                ".........",
                "#########",
            ],
            Mark::Swap => &[
                "..#.....#..",
                ".###....#..",
                "#.#.#...#..",
                "..#.....#..",
                "..#.....#..",
                "..#...#.#.#",
                "..#....###.",
                "..#.....#..",
            ],
            Mark::Here => &[
                "..#####..",
                ".##...##.",
                "##.....##",
                "#...#...#",
                "##.....##",
                ".##...##.",
                "..##.##..",
                "...###...",
                "....#....",
            ],
            Mark::Import => &[
                "....#....",
                "....#....",
                "....#....",
                "....#....",
                "#########",
                "....#....",
                "....#....",
                "....#....",
                "....#....",
            ],
            Mark::Export => &[
                ".....#.....",
                "....###....",
                "...#.#.#...",
                ".....#.....",
                ".....#.....",
                ".....#.....",
                "#....#....#",
                "#.........#",
                "#.........#",
                "###########",
            ],
            Mark::Device => &[
                "#######", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#",
                "#######", "#..#..#", "#######",
            ],
            Mark::Server => &[
                "###########",
                "#.........#",
                "#.#.#.....#",
                "#.........#",
                "###########",
                "#.........#",
                "#.#.#.....#",
                "#.........#",
                "###########",
            ],
            Mark::Cancel => &[
                "#.......#",
                ".#.....#.",
                "..#...#..",
                "...#.#...",
                "....#....",
                "...#.#...",
                "..#...#..",
                ".#.....#.",
                "#.......#",
            ],
            Mark::Search => &[
                "..####.....",
                ".#....#....",
                "#......#...",
                "#......#...",
                "#......#...",
                "#......#...",
                ".#....#....",
                "..#####....",
                ".......##..",
                "........##.",
                ".........##",
            ],
            Mark::Add => &[
                "....#....",
                "....#....",
                "....#....",
                "....#....",
                "#########",
                "....#....",
                "....#....",
                "....#....",
                "....#....",
            ],
            Mark::Grid => &[
                "####.####",
                "#..#.#..#",
                "#..#.#..#",
                "####.####",
                ".........",
                "####.####",
                "#..#.#..#",
                "#..#.#..#",
                "####.####",
            ],
            Mark::Get => &[
                "....#....",
                "....#....",
                "....#....",
                "....#....",
                "#...#...#",
                ".##.#.##.",
                "..#####..",
                "...###...",
                "....#....",
                ".........",
                "#########",
            ],
            Mark::Stop => &[
                "########", "########", "########", "########", "########", "########", "########",
                "########",
            ],
            Mark::Away => &[
                "#..#####...",
                ".##.....##.",
                "#.#.......#",
                "...#####...",
                "..#.#...#..",
                ".....#.....",
                "....#.#....",
                ".......#...",
                ".....#..#..",
                ".........#.",
                "..........#",
            ],
            Mark::Ds => &[
                "###########",
                "##.......##",
                "##.......##",
                "##.......##",
                "###########",
                ".#########.",
                "###########",
                "#.#.....#.#",
                "###.....###",
                "#.#.....#.#",
                "###########",
            ],
            Mark::Gba => &[
                "..###############..",
                ".#################.",
                "#####.........#####",
                "##.##.........##.##",
                "#...#.........#.###",
                "##.##.........#####",
                "#####.........#####",
                ".####.........####.",
                "..###############..",
            ],
        }
    }

    pub fn drawn(self, colour: Rgb) -> Sprite {
        let lines = self.lines();
        let mut sprite = Sprite::new(lines[0].len(), lines.len());
        for (y, line) in lines.iter().enumerate() {
            for (x, square) in line.bytes().enumerate() {
                if square == b'#' {
                    sprite.set(x, y, colour);
                }
            }
        }
        sprite
    }
}

#[cfg(test)]
mod tests {
    use Button::{Down, Left, Right, Up};

    use super::*;

    fn keys() -> Keys {
        Palette::named("Moss Harbour").keys()
    }

    #[test]
    fn a_button_has_a_light_at_its_top_a_side_under_it_and_cut_corners() {
        let keys = keys();
        for shape in [Shape::Round, Shape::Block, Shape::Cross] {
            let sprite = button(shape, (24, 24), &keys.low, keys.held, Drawn::Up);
            let middle = GLOW + 12;
            let at = |y: usize| sprite.at(middle, y);
            assert_eq!(at(GLOW - 1), None);
            assert_eq!(at(GLOW), Some(keys.low.edge));
            assert_eq!(at(GLOW + 1), Some(keys.low.face));
            assert_eq!(at(GLOW + 23), Some(keys.low.face));
            assert_eq!(at(GLOW + 24), Some(keys.low.lip));
            assert_eq!(at(GLOW + 25), Some(keys.low.lip));
            assert_eq!(at(GLOW + 26), None);
            assert_eq!(sprite.at(GLOW, GLOW), None, "{shape:?}");
        }
    }

    /// From the top of a sprite to the first square of a slab's face, in its middle, how much of its
    /// base is seen, then of its shadow.
    fn seen(pose: Pose) -> (usize, usize, usize) {
        let colours = SlabColours::neutral();
        let sprite = slab((40, 34), &colours, [255; 3], pose);
        let column: Vec<_> = (0..sprite.height).map(|y| sprite.at(27, y)).collect();
        let is_not_face = |at: &Option<Rgb>| at.is_none_or(|at| at == DARK || at == [255; 3]);
        let top = column.iter().take_while(|at| is_not_face(at)).count();
        let base = column
            .iter()
            .filter(|at| **at == Some(colours.base))
            .count();
        let bottom = column.iter().rposition(|at| *at == Some(colours.base));
        let under = column[bottom.unwrap_or(top) + 1..].iter();
        (top, base, under.filter(|at| **at == Some(DARK)).count())
    }

    #[test]
    fn the_whole_of_a_button_goes_down_on_its_base_and_its_shadow_shortens() {
        assert_eq!(seen(Pose::Rest), (MARGIN, BASE, 3));
        assert_eq!(seen(Pose::Down), (MARGIN + 3, BASE - 3, 1));
        assert_eq!(seen(Pose::Hover), (MARGIN - 1, BASE + 1, 3));
        assert_eq!(seen(Pose::Over), (MARGIN - 2, BASE + 2, 3));
        assert_eq!(seen(Pose::Off).1, 0, "it lies flat");
    }

    #[test]
    fn a_pressed_button_has_no_light_and_only_the_focus_has_a_ring() {
        let colours = SlabColours::neutral();
        let ring = [1, 2, 3];
        for pose in [
            Pose::Rest,
            Pose::Hover,
            Pose::Focus,
            Pose::Down,
            Pose::Mid,
            Pose::Over,
            Pose::Off,
        ] {
            let sprite = slab((40, 34), &colours, ring, pose);
            let has = |colour| (0..sprite.height).any(|y| sprite.at(27, y) == Some(colour));
            let is_lit = !matches!(pose, Pose::Down | Pose::Off);
            assert_eq!(has(colours.light), is_lit, "{pose:?}");
            assert_eq!(has(ring), pose == Pose::Focus, "{pose:?}");
        }
    }

    #[test]
    fn the_words_of_a_button_are_read_on_every_square_of_its_face() {
        use crate::palette::contrast;

        let names = ["Moss Harbour", "Paper Comet", "Night Ferry", "Tin Garden"];
        let mut all: Vec<_> = names.map(|name| Palette::named(name).card.main).into();
        all.extend([Palette::house().card.main, SlabColours::neutral()]);
        for colours in all {
            for pose in [Pose::Rest, Pose::Focus, Pose::Down, Pose::Mid] {
                let sprite = slab((40, 34), &colours, [255; 3], pose);
                // The middle of the face, where the words are.
                let from = (MARGIN as i32 + pose.lower()) as usize;
                for y in from + 9..from + 21 {
                    let read = contrast(sprite.at(27, y).unwrap(), colours.ink);
                    assert!(read >= 4.5, "{pose:?}: {read}");
                }
            }
        }
    }

    #[test]
    fn a_held_button_is_lower_lit_and_seen_around_the_thumb() {
        let keys = keys();
        let up = button(Shape::Round, (24, 24), &keys.low, keys.held, Drawn::Up);
        let held = button(Shape::Round, (24, 24), &keys.low, keys.held, Drawn::Held);
        assert_eq!((up.width, up.height), (held.width, held.height));
        let middle = GLOW + 12;
        assert_eq!(held.at(middle, middle), Some(keys.held));
        // Its bottom stays where it was: one square of its side is left.
        assert_eq!(held.at(middle, GLOW + 24), Some(keys.held));
        assert_eq!(held.at(middle, GLOW + 25), Some(keys.low.lip));
        let around = |sprite: &Sprite| {
            let left = (0..GLOW).flat_map(|x| (0..sprite.height).map(move |y| (x, y)));
            left.filter(|(x, y)| sprite.at(*x, *y).is_some()).count()
        };
        assert_eq!(around(&up), 0);
        assert!(around(&held) > 10);
    }

    #[test]
    fn a_diagonal_lights_two_arms_of_the_cross_and_no_other() {
        let keys = keys();
        for (held, lit) in [
            (vec![], vec![]),
            (vec![Up], vec![Up]),
            (vec![Up, Right], vec![Up, Right]),
            (vec![Down, Right], vec![Down, Right]),
            (vec![Left, Down], vec![Left, Down]),
            (vec![Left, Up], vec![Left, Up]),
            // Two thumbs against each other.
            (vec![Left, Right], vec![]),
        ] {
            let sprite = cross_button(44, &keys.low, &keys, cross(&held));
            // In each arm, beside its arrow.
            let near = GLOW + 11;
            let far = GLOW + 44 - 11;
            let middle = GLOW + 22;
            for (way, x, y) in [
                (Up, middle, near),
                (Right, far, middle),
                (Down, middle, far),
                (Left, near, middle),
            ] {
                let is_lit = sprite.at(x, y) == Some(keys.held);
                assert_eq!(is_lit, lit.contains(&way), "{way:?} when {held:?} are held");
            }
            assert_ne!(sprite.at(middle, middle), Some(keys.held));
        }
    }

    #[test]
    fn a_seam_goes_from_one_to_the_other_and_repeats() {
        let ink = [1, 2, 3];
        let down = seam(10, false, (1.05, -0.05), ink);
        assert_eq!((down.width, down.height), (8, 10));
        let count = |y| (0..8).filter(|x| down.at(*x, y).is_some()).count();
        assert_eq!((count(0), count(9)), (8, 0));
        assert!((3..=5).contains(&count(5)));
        let across = seam(6, true, (0.0, 1.0), ink);
        assert_eq!((across.width, across.height), (6, 8));
    }

    #[test]
    fn every_icon_is_on_the_grid_of_the_buttons() {
        for mark in [
            Mark::Play,
            Mark::Snapshot,
            Mark::Saves,
            Mark::Keys,
            Mark::Placement,
            Mark::Restart,
            Mark::Leave,
            Mark::Done,
            Mark::Back,
            Mark::Menu,
            Mark::Swap,
            Mark::Here,
            Mark::Import,
            Mark::Export,
            Mark::Device,
            Mark::Server,
            Mark::Cancel,
            Mark::Search,
            Mark::Add,
            Mark::Grid,
            Mark::Get,
            Mark::Stop,
            Mark::Away,
            Mark::Ds,
        ] {
            let lines = mark.lines();
            assert!(lines.len() <= 11 && lines[0].len() <= 11, "{mark:?}");
            assert!(lines.iter().all(|line| line.len() == lines[0].len()));
        }
    }
}
