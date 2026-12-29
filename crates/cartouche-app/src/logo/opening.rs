//! The opening: the logo leaves the place where the system shows the icon while the app starts, and
//! goes to its own place on the home, on which the colour of the icon closes.
//!
//! The home is under it and answers from the first image on. Nothing waits for this: a press ends
//! it, and so does whatever takes the place of the home.

use std::cell::Cell;

use rune::{El, ImageFilter, Live, Pixels, Tx, el};

use super::{Drawing, HOLE, News, Pose, Says, paint};
use crate::brush::Grid;
use crate::home::{Screen, State};
use crate::pixel::bayer;
use crate::theme::motion;

/// The points to a dot of what the system shows: `splash_logo.xml` has as many.
const UNIT: f32 = 3.0;
/// The steps, the first of which is what the system shows. All of them are over in 0.53 s.
const STEPS: usize = 8;
/// It leaves after this one, and hops at that one.
const LEAVES: usize = 2;
const HOPS: usize = 6;

/// A place, in points: its left, its top, its width and its height.
type At = [f32; 4];

/// What is drawn at a step.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moment {
    pose: Pose,
    drawing: Drawing,
    at: At,
    /// How much of the ground of the icon is left, from 1 to 0.
    ground: f32,
}

/// `home`: where it goes, and how it is drawn there. `None`: it has no place there.
fn moment(step: usize, home: Option<(At, Drawing)>, window: (f32, f32), scale: f32) -> Moment {
    let mut pose = News::of(Says::Nothing).recipe().pose(0, 1.0);
    pose.lids = [0, 1, 2, 1].get(step).copied().unwrap_or(0);
    if step == HOPS && home.is_some() {
        pose.y = -1;
    }
    let ground = 1.0 - step as f32 / HOPS as f32;
    let whole = Drawing::Large.side() as f32 * UNIT;
    let from = (window.0 / 2.0, window.1 / 2.0);
    let start = [from.0 - whole / 2.0, from.1 - whole / 2.0, whole, whole];
    let still = Moment {
        pose,
        drawing: Drawing::Large,
        at: start,
        ground: ground.max(0.0),
    };
    let Some((end, drawn)) = home.filter(|_| step > LEAVES) else {
        return still;
    };
    let way = (step - LEAVES) as f32 / (STEPS - 1 - LEAVES) as f32;
    if way >= 1.0 {
        return Moment {
            drawing: drawn,
            at: end,
            ..still
        };
    }
    // Fast, then slower and slower.
    let gone = 1.0 - (1.0 - way).powf(2.2);
    let wished = whole * (end[2] / whole).powf(gone);
    // The small one as soon as its dots would be no larger than those it ends with, twice.
    let is_far = wished >= 2.0 * end[2];
    let drawing = if is_far { Drawing::Large } else { drawn };
    let dots = drawing.side() as f32;
    // Each dot is whole pixels, and it never grows on its way.
    let dot = wished * scale / dots;
    let dot = if is_far { dot.ceil() } else { dot.floor() };
    let side = (dot / scale * dots).max(end[2]);
    let start = |from: f32, first: f32, long: f32| {
        let middle = from + (first + long / 2.0 - from) * gone;
        ((middle - side / 2.0) * scale).round() / scale
    };
    let at = [
        start(from.0, end[0], end[2]),
        start(from.1, end[1], end[3]),
        side,
        side,
    ];
    Moment {
        drawing,
        at,
        ..still
    }
}

/// What is left of the ground of the icon: dots in a circle around the logo.
fn ground(moment: &Moment, (width, height): (f32, f32), dot: f32) -> (u32, u32, Vec<u8>) {
    if moment.ground >= 1.0 {
        return (1, 1, [HOLE[0], HOLE[1], HOLE[2], 255].into());
    }
    let count = |points: f32| (points / dot).ceil().max(1.0) as usize;
    let (columns, lines) = (count(width), count(height));
    let [x, y, wide, high] = moment.at;
    let (x, y) = ((x + wide / 2.0) / dot, (y + high / 2.0) / dot);
    let far = x.max(columns as f32 - x).hypot(y.max(lines as f32 - y));
    let soft = far * 0.3;
    let radius = (far + soft) * moment.ground;
    let mut rgba = Vec::with_capacity(columns * lines * 4);
    for line in 0..lines {
        for column in 0..columns {
            let away = (column as f32 + 0.5 - x).hypot(line as f32 + 0.5 - y);
            let is_left = (radius - away) / soft > bayer(column % 8, line % 8);
            let ink = [HOLE[0], HOLE[1], HOLE[2], 255];
            rgba.extend(if is_left { ink } else { [0; 4] });
        }
    }
    (columns as u32, lines as u32, rgba)
}

type Size = ((f32, f32), f32);

pub(crate) struct Opening {
    image: Pixels,
    ground: Pixels,
    place: Live<At>,
    /// The window the view last used, with its scale. The view only has `&State`.
    window: Cell<Option<Size>>,
    /// The first image was drawn: only the logo and its ground, so that it comes as soon as it can.
    has_begun: bool,
    /// The home was laid out with what it shows.
    has_home: bool,
    /// Where it goes, once that is known.
    home: Option<Option<At>>,
    /// When it began to move, and in which window.
    began: Option<(f64, Size)>,
    step: usize,
    is_cut: bool,
}

impl Opening {
    pub(crate) fn new() -> Opening {
        let opening = Opening {
            image: Pixels::new(),
            ground: Pixels::new(),
            place: Live::new([0.0; 4]),
            window: Cell::new(None),
            has_begun: false,
            has_home: false,
            home: None,
            began: None,
            step: 0,
            is_cut: false,
        };
        opening.draw(&moment(0, None, (0.0, 0.0), 1.0), ((1.0, 1.0), 1.0));
        opening
    }

    fn draw(&self, moment: &Moment, (window, scale): Size) {
        let side = moment.drawing.side() as u32;
        self.image
            .set(side, side, paint(&moment.pose, moment.drawing, None));
        let dot = Grid::new(window, scale).unit;
        let (columns, lines, dots) = ground(moment, window, dot);
        self.ground.set(columns, lines, dots);
        self.place.set(moment.at);
    }

    /// Nothing of the home would be seen under the first image.
    pub(crate) fn hides_home(&self) -> bool {
        !self.has_begun
    }

    /// Over everything else.
    pub(crate) fn shown(&self, window: (f32, f32), scale: f32) -> El {
        self.window.set(Some((window, scale)));
        if self.began.is_none() {
            self.place.set(moment(0, None, window, scale).at);
        }
        // Whole dots: the last ones are cut by the window.
        let dot = Grid::new(window, scale).unit;
        let whole = |side: f32| (side / dot).ceil() * dot;
        let [x, y, width, height] = self.place.get();
        el().key("opening")
            .absolute(0.0, 0.0)
            .size(window.0, window.1)
            .inert()
            .a11y_hidden()
            .child(
                el().key("opening-ground")
                    .absolute(0.0, 0.0)
                    .size(whole(window.0), whole(window.1))
                    .pixels(&self.ground)
                    .image_filter(ImageFilter::Nearest),
            )
            .child(
                el().key("opening-cartridge")
                    .absolute(x, y)
                    .size(width, height)
                    .pixels(&self.image)
                    .live_rect(&self.place)
                    .image_filter(ImageFilter::Nearest),
            )
    }
}

impl State {
    /// The player did something: they are not kept waiting, nor shown anything else.
    pub(crate) fn cut_opening(&mut self, tx: &mut Tx) {
        if let Some(opening) = &mut self.opening {
            opening.is_cut = true;
            tx.wake_at(tx.clock());
        }
    }

    /// Called at each image. Returns whether the view changed: only at its end.
    pub(crate) fn poll_opening(&mut self, now: f64, tx: &mut Tx) -> bool {
        // Of its place on the home: nothing else is large there.
        let drawn = match self.shown() {
            Some(_) if self.unreadable().is_none() => Drawing::Small,
            _ => Drawing::Large,
        };
        let is_read = self.library.is_some() || self.unreadable().is_some();
        let is_home = matches!(self.screen, Screen::Home) && !self.is_covered();
        let is_still = self.is_still.get();
        let Some(opening) = &mut self.opening else {
            return false;
        };
        if opening.is_cut || is_still || !is_home {
            self.opening = None;
            return true;
        }
        let Some(size) = opening.window.get() else {
            // Not even the first image.
            return false;
        };
        if !opening.has_begun {
            opening.has_begun = true;
            tx.wake_at(now);
            return true;
        }
        let Some((since, began)) = opening.began else {
            // Under it nothing would be seen yet: what is read wakes the app.
            if is_read {
                match opening.home {
                    Some(_) => opening.began = Some((now, size)),
                    None if opening.has_home => read_home(tx),
                    None => opening.has_home = true,
                }
                tx.wake_at(now);
            }
            return false;
        };
        // Times that are added up fall a hair short.
        let step = ((now + 1e-6 - since) / motion::STEP) as usize;
        if step >= STEPS || began != size {
            self.opening = None;
            tx.instant();
            return true;
        }
        if step != opening.step {
            opening.step = step;
            let home = opening.home.flatten().map(|at| (at, drawn));
            opening.draw(&moment(step, home, size.0, size.1), size);
            // The bars of the system may have come meanwhile.
            read_home(tx);
        }
        tx.wake_at(since + (step + 1) as f64 * motion::STEP);
        false
    }
}

/// Where the logo is on the home, as the last image has it.
fn read_home(tx: &mut Tx) {
    tx.read_layout("logo", |s: &mut State, place, tx| {
        tx.live_only();
        if let Some(opening) = &mut s.opening {
            opening.home = Some(place.filter(|place| place[2] > 0.0));
        }
    });
}

#[cfg(test)]
mod tests;
