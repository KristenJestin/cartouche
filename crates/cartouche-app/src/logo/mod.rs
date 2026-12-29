//! The logo, one pose at a time: a cartridge with a face, that says what the app is doing. Nothing
//! here knows the screen nor the time: numbers go in, a small image of dots comes out.
//!
//! Four contacts are four quarters, and it is whole when all is there. In its slot, all is well.
//! Tilted, something failed. Out of its slot and asleep, the server is away.
//!
//! The unit is a dot of the small drawing, and a time is a number of images, fifteen to a second.

mod opening;
mod shown;

pub(crate) use opening::Opening;
#[cfg(test)]
use shown::Goes;
pub(crate) use shown::{Logo, ask_again, before_line, in_line, over};
use shown::{News, Says};

use crate::palette::Rgb;
use crate::pixel::bayer;
use crate::sprites::OUTLINE;

/// The side of the image, its slot included.
pub(crate) const CELL: usize = 28;
/// The cartridge in it: its left, its top and its width. It is 18 high.
pub(crate) const LEFT: usize = 2;
const TOP: usize = 5;
pub(crate) const WIDE: usize = 24;
/// Where the cartridge ends when it is in place.
const MOUTH: i32 = 23;
/// The levels a contact fills by.
const FULL: u8 = 8;

const BODY: Rgb = [0xee, 0xf3, 0xfb];
const PALE: Rgb = [0xa9, 0xb4, 0xdd];
const LABEL: Rgb = [0x2a, 0x1f, 0x66];
const CROSS: Rgb = [0x8f, 0x7b, 0xff];
const BUTTON: Rgb = [0xff, 0x6b, 0x47];
const HOLE: Rgb = [0x4a, 0x35, 0xc9];
const SLOT: Rgb = [0x2f, 0x23, 0x80];
const EDGE: Rgb = [0x6a, 0x57, 0xe0];
const DARK: Rgb = [0x14, 0x0d, 0x38];
const WHITE: Rgb = [0xff; 3];

/// The label in the cartridge, in dots of the small drawing: from its left, from its top, its width
/// and its height.
const LABEL_AT: [i32; 4] = [3, 3, 18, 8];
/// How far it goes down into its slot.
const DEEP: f32 = 5.0;
/// A cartridge with nothing left to build.
const WHOLE: u8 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Body {
    InPlace,
    /// Out of its slot.
    Out,
    Tilted,
    /// Out, while its contacts are blown on.
    Blown,
    /// It goes down into its slot, as far as there is of what comes.
    Sinking,
    /// There is as much of it as of what comes.
    Building,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Eyes {
    Open,
    /// They look around, and after ten seconds only blink.
    Searching,
    /// They look at what is under, on the left, and blink. After ten seconds they are still.
    Guiding,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contacts {
    Full,
    /// As many as there is of what comes.
    Filling,
    /// The same, when nothing comes any more.
    Held,
    /// A light goes from the first to the last.
    Leaving,
    Arriving,
}

/// What is on its label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Label {
    Eyes,
    /// The first picture goes and the second one comes, as on a tape that goes back.
    Rewinding,
    /// A flash, then the picture.
    Taken,
}

/// What each part does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Recipe {
    body: Body,
    eyes: Eyes,
    contacts: Contacts,
    label: Label,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
    Hole,
    Lit,
    Paused,
}

/// What is seen of the label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Face {
    Eyes,
    Flash,
    /// The second picture.
    Picture,
    /// How far the tape went.
    Tape(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pose {
    /// How far down it is.
    pub(crate) y: i32,
    pub(crate) is_tilted: bool,
    /// How much of the slot is seen.
    pub(crate) slot: i32,
    /// How far each eye is closed: 0, 1 or 2.
    pub(crate) lids: i32,
    /// Where they look, to the right and down: -1, 0 or 1.
    pub(crate) look: (i32, i32),
    pub(crate) contacts: [u8; 4],
    pub(crate) inks: [Ink; 4],
    /// How far the breath went. 0: there is none.
    pub(crate) puff: i32,
    /// How much of it is there, from 0 to 100, from its foot up.
    pub(crate) build: u8,
    pub(crate) face: Face,
}

/// After so many images, nobody looks at it any more.
const LONG: u32 = 150;
/// Its images, where the eyes look, and their lids.
type Beat = (u32, (i32, i32), i32);
const BLINK: [Beat; 3] = [(1, (0, 0), 1), (1, (0, 0), 2), (1, (0, 0), 1)];
const SEARCH: [Beat; 13] = [
    (6, (0, 0), 0),
    (12, (-1, 0), 0),
    (8, (-1, 1), 0),
    (1, (0, 0), 0),
    (12, (1, 0), 0),
    (8, (1, -1), 0),
    (3, (0, 0), 0),
    BLINK[0],
    BLINK[1],
    BLINK[2],
    (12, (0, 0), 0),
    (8, (0, -1), 0),
    (2, (0, 0), 0),
];

/// The tape is at its start again after so many images.
const TAPE: u32 = 45;

/// The beat that a loop is at.
fn along(beats: &[Beat], image: u32) -> ((i32, i32), i32) {
    let whole: u32 = beats.iter().map(|beat| beat.0).sum();
    let mut left = image % whole;
    for (long, look, lids) in beats {
        if left < *long {
            return (*look, *lids);
        }
        left -= long;
    }
    ((0, 0), 0)
}

/// Open for so long, then a blink.
fn blinking(open: u32, image: u32) -> ((i32, i32), i32) {
    along(&[(open, (0, 0), 0), BLINK[0], BLINK[1], BLINK[2]], image)
}

impl Recipe {
    /// What it looks like `image` images after it began. `part`: of what comes, from 0 to 1.
    fn pose(self, image: u32, part: f32) -> Pose {
        let (y, is_tilted, slot) = match self.body {
            Body::InPlace => (0, false, 0),
            Body::Out | Body::Blown => (-3, false, 4),
            Body::Tilted => (1, true, 4),
            Body::Sinking => ((part * DEEP).round() as i32, false, 4),
            Body::Building => (0, false, 0),
        };
        let puff = match self.body {
            Body::Blown if image < 7 => image as i32,
            _ => 0,
        };
        let (look, lids) = match self.eyes {
            Eyes::Open => ((0, 0), 0),
            Eyes::Closed => ((0, 0), 2),
            Eyes::Searching if image < LONG => along(&SEARCH, image),
            Eyes::Searching => blinking(45, image - LONG),
            Eyes::Guiding if (15..33).contains(&image) => ((-1, 1), 0),
            Eyes::Guiding if image < LONG => blinking(57, image),
            Eyes::Guiding => ((0, 0), 0),
        };
        // Down to a level it has: never more than there is.
        let filled = |rank: usize| (part * 4.0 - rank as f32).clamp(0.0, 1.0);
        let level = |rank| (filled(rank) * f32::from(FULL)) as u8;
        let lit = match self.contacts {
            Contacts::Leaving => Some(image % 12 / 2),
            Contacts::Arriving => 3_u32.checked_sub(image % 12 / 2),
            _ => None,
        };
        let coming = match self.contacts {
            Contacts::Filling => Some(Ink::Lit),
            Contacts::Held => Some(Ink::Paused),
            _ => None,
        };
        let ranks = [0, 1, 2, 3];
        let build = match self.body {
            Body::Building => (part * f32::from(WHOLE)) as u8,
            _ => WHOLE,
        };
        let face = match self.label {
            Label::Eyes => Face::Eyes,
            Label::Rewinding => Face::Tape(image % TAPE),
            Label::Taken if image == 0 => Face::Flash,
            Label::Taken => Face::Picture,
        };
        Pose {
            y,
            is_tilted,
            slot,
            lids,
            look,
            contacts: ranks.map(|rank| coming.map_or(FULL, |_| level(rank))),
            inks: ranks.map(|rank| match coming {
                Some(ink) if (1..FULL).contains(&level(rank)) => ink,
                None if lit == Some(rank as u32) => Ink::Lit,
                _ => Ink::Hole,
            }),
            puff,
            build,
            face,
        }
    }

    /// The pose that says the same when nothing may move.
    fn still(self, part: f32) -> Pose {
        let image = match (self.eyes, self.contacts) {
            (Eyes::Searching, _) => 6,
            (Eyes::Guiding, _) => 15,
            // On the side it goes to.
            (_, Contacts::Leaving | Contacts::Arriving) => 6,
            _ => 0,
        };
        let mut pose = self.pose(image, part);
        if self.label != Label::Eyes {
            pose.face = Face::Picture;
        }
        pose
    }

    /// When the next image that is another one is. `None`: it stands still from now on.
    fn next_change(self, image: u32, part: f32) -> Option<u32> {
        let now = self.pose(image, part);
        // Longer than any of its loops.
        (image + 1..=image + LONG).find(|next| self.pose(*next, part) != now)
    }
}

impl Pose {
    /// One notch from this one to another: it never jumps. Only what is said to be there goes away
    /// at once.
    fn towards(self, to: Pose) -> Pose {
        let near = |from: i32, to: i32, most: i32| to.clamp(from - most, from + most);
        let mut next = Pose {
            y: near(self.y, to.y, 2),
            slot: near(self.slot, to.slot, 2),
            lids: near(self.lids, to.lids, 1),
            look: (
                near(self.look.0, to.look.0, 1),
                near(self.look.1, to.look.1, 1),
            ),
            // One that failed is no longer built.
            build: if to.is_tilted {
                to.build
            } else {
                to.build
                    .clamp(self.build.saturating_sub(WHOLE / 4), self.build + WHOLE / 4)
            },
            ..to
        };
        for (level, from) in next.contacts.iter_mut().zip(self.contacts) {
            *level = (*level).min(from + FULL / 2);
        }
        next
    }
}

/// The two drawings: the large one has twice the dots, and rounder edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drawing {
    Small,
    Large,
}

impl Drawing {
    fn fine(self) -> i32 {
        match self {
            Drawing::Small => 1,
            Drawing::Large => 2,
        }
    }

    /// The dots of a side of its image.
    pub(crate) fn side(self) -> usize {
        CELL * self.fine() as usize
    }
}

/// Dots, of which some are nothing.
#[derive(Clone)]
struct Canvas {
    side: i32,
    dots: Vec<Option<Rgb>>,
}

impl Canvas {
    fn new(side: i32) -> Canvas {
        Canvas {
            side,
            dots: vec![None; (side * side) as usize],
        }
    }

    fn at(&self, x: i32, y: i32) -> Option<Rgb> {
        let is_in = (0..self.side).contains(&x) && (0..self.side).contains(&y);
        is_in
            .then(|| self.dots[(y * self.side + x) as usize])
            .flatten()
    }

    fn put(&mut self, x: i32, y: i32, ink: Option<Rgb>) {
        if (0..self.side).contains(&x) && (0..self.side).contains(&y) {
            self.dots[(y * self.side + x) as usize] = ink;
        }
    }

    /// `cut`: what each line lacks on both sides, from the top and from the bottom.
    fn block(&mut self, [x, y, width, height]: [i32; 4], cut: &[i32], ink: Rgb) {
        for line in 0..height {
            let cut = |line: i32| cut.get(line as usize).copied().unwrap_or(0);
            let lacks = cut(line).max(cut(height - 1 - line));
            for across in lacks..width - lacks {
                self.put(x + across, y + line, Some(ink));
            }
        }
    }
}

/// A picture at the size of the label, line after line.
type Art = Vec<Rgb>;

/// The middle of a picture, straight RGBA, as wide as the label and as high as it leaves.
fn art(rgba: &[u8], (width, height): (usize, usize), drawing: Drawing) -> Art {
    let fine = drawing.fine() as usize;
    let (columns, lines) = (LABEL_AT[2] as usize * fine, LABEL_AT[3] as usize * fine);
    let side = (width as f32 / columns as f32).min(height as f32 / lines as f32);
    let from = |whole: usize, count: usize| (whole as f32 - side * count as f32) / 2.0;
    let (left, top) = (from(width, columns), from(height, lines));
    let part = |from: f32, at: usize, whole: usize| {
        let start = (from + side * at as f32) as usize;
        let end = ((from + side * (at + 1) as f32) as usize).max(start + 1);
        start.min(whole - 1)..end.min(whole)
    };
    let mut art = Vec::with_capacity(columns * lines);
    for line in 0..lines {
        for column in 0..columns {
            let (mut sum, mut count) = ([0_u32; 3], 0);
            for y in part(top, line, height) {
                for x in part(left, column, width) {
                    let dot = &rgba[(y * width + x) * 4..][..3];
                    for (sum, ink) in sum.iter_mut().zip(dot) {
                        *sum += u32::from(*ink);
                    }
                    count += 1;
                }
            }
            art.push(sum.map(|sum| (sum / count) as u8));
        }
    }
    art
}

/// The image of a pose, straight RGBA. A dark line is around it: it is read over any picture.
/// `pictures`: those of its label.
fn paint(pose: &Pose, drawing: Drawing, pictures: Option<&[Art; 2]>) -> Vec<u8> {
    let fine = drawing.fine();
    let side = drawing.side() as i32;
    let is_small = drawing == Drawing::Small;
    let (body, foot, round): (&[i32], &[i32], &[i32]) = if is_small {
        (&[1], &[1], &[1])
    } else {
        (&[3, 1, 1], &[2, 1], &[3, 1, 1])
    };
    let mut cartridge = Canvas::new(side);
    let (x, y) = (LEFT as i32 * fine, TOP as i32 * fine);
    let wide = WIDE as i32 * fine;
    // The part that is held, then the one that goes in the slot.
    cartridge.block([x, y, wide, 15 * fine], body, BODY);
    for line in 0..3 * fine {
        let lacks = foot.get((3 * fine - 1 - line) as usize).unwrap_or(&0);
        for across in *lacks..18 * fine - lacks {
            let y = y + 15 * fine + line;
            cartridge.put(x + 3 * fine + across, y, Some(BODY));
        }
    }
    if pose.build < WHOLE {
        built(&mut cartridge, pose.build, [x, y, wide, 18 * fine]);
    }
    let [left, top, width, height] = LABEL_AT.map(|side| side * fine);
    let label = [x + left, y + top, width, height];
    let is_flash = pose.face == Face::Flash;
    cartridge.block(label, &[1], if is_flash { WHITE } else { LABEL });
    match (pose.face, pictures) {
        (Face::Flash, _) => {}
        (Face::Picture | Face::Tape(_), Some(pictures)) => {
            pictured(&mut cartridge, pose.face, fine, label, pictures);
        }
        _ => face(&mut cartridge, pose, drawing, label, round),
    }
    // They come with the last of it.
    let contacts = pose.contacts.iter().zip(pose.inks);
    let contacts = contacts.filter(|_| pose.build >= WHOLE);
    for (rank, (level, ink)) in contacts.enumerate() {
        let high = 4 * fine;
        let filled = high * i32::from(*level) / i32::from(FULL);
        let ink = match ink {
            Ink::Hole => HOLE,
            Ink::Lit => BUTTON,
            Ink::Paused => CROSS,
        };
        let left = x + (5 + 4 * rank as i32) * fine;
        for line in 0..high {
            let ink = if line >= high - filled { ink } else { PALE };
            for across in 0..2 * fine {
                cartridge.put(left + across, y + 13 * fine + line, Some(ink));
            }
        }
    }
    if pose.is_tilted {
        cartridge = tilted(&cartridge, fine);
    }
    outlined(&in_slot(&cartridge, pose, fine))
}

/// What is not there yet of the cartridge is a hollow.
fn built(canvas: &mut Canvas, build: u8, [x, y, width, height]: [i32; 4]) {
    let build = f32::from(build) / f32::from(WHOLE);
    for line in 0..height {
        let up = 1.0 - (line as f32 + 0.5) / height as f32;
        for across in 0..width {
            let is_there = (build * 1.3 - up) / 0.3 > bayer(across as usize % 8, line as usize % 8);
            if !is_there && canvas.at(x + across, y + line).is_some() {
                canvas.put(x + across, y + line, Some(SLOT));
            }
        }
    }
}

/// The pictures on the label, within its corners.
fn pictured(canvas: &mut Canvas, face: Face, fine: i32, label: [i32; 4], [now, then]: &[Art; 2]) {
    let [left, top, width, height] = label;
    for line in 0..height {
        for across in 0..width {
            let is_end = |at: i32, whole: i32| at == 0 || at == whole - 1;
            if is_end(line, height) && is_end(across, width) {
                continue;
            }
            let ink = |art: &Art, x: i32| art.get((line * width + x) as usize).copied();
            let ink = match face {
                // Two light bars go up, and the pictures go to the right.
                Face::Tape(at) => {
                    let at = at as i32;
                    let x = across - at % 9 * 2 * fine;
                    if (line + at * fine) % (5 * fine) < fine {
                        Some(BODY)
                    } else if x < 0 {
                        ink(then, x + width)
                    } else {
                        ink(now, x)
                    }
                }
                _ => ink(then, across),
            };
            canvas.put(left + across, top + line, ink);
        }
    }
}

/// The cross and the button, which are its eyes.
fn face(canvas: &mut Canvas, pose: &Pose, drawing: Drawing, label: [i32; 4], round: &[i32]) {
    let fine = drawing.fine();
    let [left, top, ..] = label;
    let open = [6, 4, 2][pose.lids.clamp(0, 2) as usize] * fine;
    let aside = pose.look.0 * fine;
    // In the small drawing, higher or lower would touch the edge.
    let middle = top + 4 * fine + pose.look.1 * (fine - 1);
    let x = left + 2 * fine + aside;
    for line in 0..open {
        let y = middle - open / 2 + line;
        let is_arm = (middle - fine..middle + fine).contains(&y);
        for across in 0..6 * fine {
            if is_arm || (2 * fine..4 * fine).contains(&across) {
                canvas.put(x + across, y, Some(CROSS));
            }
        }
    }
    let wide = if fine == 1 { 6 } else { 10 };
    let high = open.min(wide);
    let x = left + 10 * fine + aside + fine - 1;
    for line in 0..high {
        let of_round = (wide - high) / 2 + line;
        let cut = |line: i32| round.get(line as usize).copied().unwrap_or(0);
        let is_end = high < wide && high > 2 && (line == 0 || line == high - 1);
        let lacks = cut(of_round)
            .max(cut(wide - 1 - of_round))
            .max(i32::from(is_end));
        for across in lacks..wide - lacks {
            canvas.put(x + across, middle - high / 2 + line, Some(BUTTON));
        }
    }
}

/// Lines and columns that slide by one dot: no hole, and nothing is blurred. The small drawing has
/// only the columns: with both its contacts would break.
fn tilted(cartridge: &Canvas, fine: i32) -> Canvas {
    let mut out = Canvas::new(cartridge.side);
    let slide = |far: i32| (far as f32 / 7.0 + 0.5).floor() as i32;
    let (middle, foot) = (cartridge.side / 2, (TOP as i32 + 18) * fine);
    for y in 0..cartridge.side {
        for x in 0..cartridge.side {
            if let Some(ink) = cartridge.at(x, y) {
                let to = if fine == 1 {
                    x
                } else {
                    x - slide(y - foot) - fine
                };
                out.put(to, y + slide(to - middle), Some(ink));
            }
        }
    }
    out
}

/// The cartridge at its height, behind the edge of its slot, with the breath under it.
fn in_slot(cartridge: &Canvas, pose: &Pose, fine: i32) -> Canvas {
    let side = cartridge.side;
    let mut out = Canvas::new(side);
    let line = (MOUTH + 4 - pose.slot) * fine;
    let has_slot = pose.slot > 0;
    if has_slot {
        for y in line - fine..line + fine {
            for x in 3 * fine..25 * fine {
                out.put(x, y, Some(DARK));
            }
        }
    }
    for y in 0..side {
        for x in 0..side {
            let to = y + pose.y * fine;
            if let Some(ink) = cartridge.at(x, y)
                && !(has_slot && to >= line)
            {
                out.put(x, to, Some(ink));
            }
        }
    }
    if has_slot {
        // Before a line it stands right on top of a button, which is not as wide at its corners.
        let end = if fine == 1 { line + 2 } else { side };
        for y in line..end.min(side) {
            let is_edge = y < line + fine;
            let lacks = (fine - (y - line)).max(0);
            for x in lacks..side - lacks {
                out.put(x, y, Some(if is_edge { EDGE } else { SLOT }));
            }
        }
    }
    if pose.puff > 0 {
        for (x, y) in [(0, 0), (3, 1), (-3, 1), (-6, 0), (1, 2)] {
            let (x, y) = ((pose.puff * 5 + x) * fine, (MOUTH - 5 + y) * fine);
            for dot in 0..fine * fine {
                out.put(x + dot % fine, y + dot / fine, Some(BUTTON));
            }
        }
    }
    out
}

fn outlined(canvas: &Canvas) -> Vec<u8> {
    let side = canvas.side;
    let around = [-1, 0, 1].map(|y| [-1, 0, 1].map(|x| (x, y)));
    let at = |x: i32, y: i32| {
        canvas.at(x, y).or_else(|| {
            let mut around = around.iter().flatten();
            let is_near = around.any(|(i, j)| canvas.at(x + i, y + j).is_some());
            is_near.then_some(OUTLINE)
        })
    };
    (0..side * side)
        .flat_map(|dot| match at(dot % side, dot / side) {
            Some([red, green, blue]) => [red, green, blue, 255],
            None => [0; 4],
        })
        .collect()
}

#[cfg(test)]
mod tests;
