//! From the home to a game, and back. The picture on the home is the game where the player left it:
//! it moves and shrinks to the place of the game's screen, and nothing else takes its place.
//!
//! Only what is drawn is here: the game starts, plays and ends without waiting for any of it. The
//! view is built again when something comes or goes; between two steps one texture moves on the
//! graphics card, and the dither over it is an image of a few thousand dots.

use std::cell::Cell;
use std::time::SystemTime;

use cartouche_library::Key;
use rune::{
    BlendMode, El, ImageFilter, Live, NativeSurface, Pixels, PixelsWrap, SurfaceFit, Tx, el,
};

use crate::home::{Screen, State};
use crate::layout::Layout;
use crate::library::Game;
use crate::looks::Picture;
use crate::pages::Window;
use crate::palette::Rgb;
use crate::pixel::{Back, Frame, bayer, ground, holed, lines, picture_in};
use crate::play::{Mode, Play};
use crate::theme::{colour, motion};

/// The step at which the game is as it is played. The home is at 0.
const GAME: usize = 11;
/// Between these two the picture moves. The words of the home go before the first are over, and
/// the buttons of the game come from the second on.
const MOVES: (usize, usize) = (1, 8);
/// The first step without anything of the home but the picture.
const HOME_GONE: usize = 4;
/// The last one without anything of the game but the picture.
const GAME_COMES: usize = 6;
/// The steps of a home that goes away whole.
const FADES: usize = 5;

/// How far the picture went at a step: from 0 to 1, slowly at both ends.
fn way(step: usize) -> f32 {
    let t = (step.saturating_sub(MOVES.0) as f32 / (MOVES.1 - MOVES.0) as f32).min(1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much is seen of the words and the buttons of the home at a step.
fn home_seen(step: usize) -> f32 {
    1.0 - (step as f32 / HOME_GONE as f32).min(1.0)
}

/// The same of the other screen and of the buttons of the game.
fn game_seen(step: usize) -> f32 {
    step.saturating_sub(GAME_COMES) as f32 / (GAME - GAME_COMES) as f32
}

/// The way of a picture, from its place on the home to the one it has in the game: its left, its
/// top, its width and its height, in the window of the home.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Road {
    home: [f32; 4],
    game: [f32; 4],
    scale: f32,
}

impl Road {
    /// Its middle goes straight, and it shrinks by the same share at each moment. On whole pixels
    /// of the screen.
    fn at(&self, step: usize) -> [f32; 4] {
        let gone = way(step);
        if gone == 0.0 {
            return self.home;
        } else if gone == 1.0 {
            return self.game;
        }
        let snap = |at: f32| (at * self.scale).round() / self.scale;
        let side = |start: usize| {
            let (from, to) = (self.home[start + 2], self.game[start + 2]);
            let long = from * (to / from).powf(gone);
            let middle = |place: &[f32; 4]| place[start] + place[start + 2] / 2.0;
            let middle = middle(&self.home) + (middle(&self.game) - middle(&self.home)) * gone;
            let first = snap(middle - long / 2.0);
            (first, snap(middle + long / 2.0) - first)
        };
        let ((x, width), (y, height)) = (side(0), side(1));
        [x, y, width, height]
    }
}

/// The image of a game on the home: its frame, and the points to one of its units.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Framed {
    frame: Frame,
    unit: f32,
}

impl Framed {
    /// Of the game that is shown large.
    fn of(layout: &Layout, has_grid: bool, has_next: bool) -> Framed {
        let (frame, unit) = if has_grid {
            layout.head()
        } else {
            (layout.page(has_next), layout.cell())
        };
        Framed { frame, unit }
    }

    fn picture(&self, size: (usize, usize)) -> [f32; 4] {
        picture_in(self.frame, size).map(|side| side * self.unit)
    }

    fn height(&self) -> f32 {
        f32::from(self.frame.height) * self.unit
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// The game starts. `is_late`: that is said.
    Waiting { is_late: bool },
    /// The picture of the home becomes the game.
    Becoming,
    /// The game does not go on from there: the home goes away.
    Fading,
    /// The game becomes the picture of the home. `closed`: since when it is over.
    Leaving { closed: Option<f64> },
}

/// What is seen of the home.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HomeSeen {
    Nothing,
    /// As it always is.
    Whole,
    /// Without the image of the game and the ground, which are under it.
    Words,
}

pub(crate) struct Passage {
    stage: Stage,
    step: usize,
    /// When the next step is, in seconds.
    next: f64,
    /// How long images may still come late without steps being passed over.
    patience: f64,
    /// The game, and when the player left it: that is kept to the second.
    game: Option<Key>,
    left_at: u64,
    /// Where its picture was then, in the window of then, and its size in pixels.
    left_place: [f32; 4],
    size: (usize, usize),
    /// It is the one the home shows large.
    is_shown: bool,
    /// The one there is now, as the view last saw it.
    window: Cell<Window>,
    /// The one of the home when it was left, which it keeps while the system's bars go.
    home: Option<Window>,
    /// The one in which things started to move.
    began: Window,
    road: Option<Road>,
    framed: Option<Framed>,
    /// The layout of the home `framed` is of.
    laid: Option<Layout>,
    ground: Rgb,
    /// What moves until the game showed something.
    still: Option<Picture>,
    has_come: bool,
    /// What moves when a game is left: its last picture stays in its texture.
    left_on: Option<NativeSurface>,
    /// The game that was left: only drawn.
    left: Option<Box<Play>>,
    place: Live<[f32; 4]>,
    /// The ground over the picture, in dots.
    seam: Pixels,
    /// The dots that are not seen of what comes or goes.
    holes: Pixels,
}

impl Passage {
    fn new(stage: Stage, step: usize, game: Option<Key>, window: Window, now: f64) -> Passage {
        Passage {
            stage,
            step,
            next: now,
            patience: motion::LATE,
            game,
            left_at: 0,
            left_place: [0.0; 4],
            size: (0, 0),
            is_shown: true,
            window: Cell::new(window),
            home: None,
            began: window,
            road: None,
            framed: None,
            laid: None,
            ground: [0; 3],
            still: None,
            has_come: false,
            left_on: None,
            left: None,
            place: Live::new([0.0; 4]),
            seam: Pixels::new(),
            holes: Pixels::new(),
        }
    }

    fn is_waiting(&self) -> bool {
        matches!(self.stage, Stage::Waiting { .. })
    }

    fn is_leaving(&self) -> bool {
        matches!(self.stage, Stage::Leaving { .. })
    }

    /// The view is built for this window. Returns the one the home is drawn for, and where it is.
    pub(crate) fn see(&self, window: Window) -> (Window, (f32, f32)) {
        self.window.set(window);
        self.home()
    }

    fn home(&self) -> (Window, (f32, f32)) {
        let window = self.window.get();
        let home = self.home.filter(|home| home.is_same_screen(&window));
        home.map_or((window, (0.0, 0.0)), |home| (home, home.within(&window)))
    }

    /// Whether the button of the game is drawn pressed: it was, and nothing else says so yet.
    pub(crate) fn is_pressed(&self) -> bool {
        self.is_shown && (self.is_waiting() || self.stage == Stage::Becoming && self.step < 2)
    }

    /// The game takes its time: whether it is the one shown large, or which of the others.
    pub(crate) fn starting(&self) -> Option<(bool, Option<Key>)> {
        let is_late = self.stage == Stage::Waiting { is_late: true };
        is_late.then_some((self.is_shown, self.game))
    }

    pub(crate) fn home_seen(&self) -> HomeSeen {
        match self.stage {
            Stage::Waiting { .. } | Stage::Fading => HomeSeen::Whole,
            Stage::Becoming | Stage::Leaving { .. } if self.step < HOME_GONE => HomeSeen::Words,
            Stage::Becoming | Stage::Leaving { .. } => HomeSeen::Nothing,
        }
    }

    /// Whether the picture is drawn here, and not by the screen of the game.
    pub(crate) fn has_picture(&self) -> bool {
        matches!(self.stage, Stage::Becoming | Stage::Leaving { .. })
    }

    /// Whether the buttons and the other screen of the game are seen, if only some of their dots.
    pub(crate) fn sees_game(&self) -> bool {
        match self.stage {
            Stage::Waiting { .. } => false,
            Stage::Fading => true,
            Stage::Becoming | Stage::Leaving { .. } => self.step > GAME_COMES,
        }
    }

    /// The game that is only drawn, its window, and where that one is.
    pub(crate) fn left(&self) -> Option<(&Play, Window, (f32, f32))> {
        let left = self.left.as_deref().filter(|_| self.sees_game())?;
        let at = self.began.within(&self.window.get());
        Some((left, self.began, at))
    }

    fn is_in_place(&self) -> bool {
        self.step >= MOVES.1
    }

    /// How many steps are due, and says when the next one is.
    fn steps_due(&mut self, now: f64) -> usize {
        if now < self.next {
            return 0;
        }
        // The first images are the ones the graphics card prepares for: they would all be skipped.
        let late = now - self.next;
        if late >= motion::STEP {
            let late = late.min(self.patience);
            self.patience -= late;
            self.next += late;
        }
        let due = 1 + ((now - self.next) / motion::STEP) as usize;
        self.next += due as f64 * motion::STEP;
        due
    }

    /// What the view is built from: while it stays the same only textures change.
    fn drawn(&self) -> (HomeSeen, bool, bool, bool, bool, Rgb, Option<Framed>) {
        (
            self.home_seen(),
            self.sees_game(),
            self.is_pressed(),
            self.has_come && self.is_in_place(),
            self.starting().is_some(),
            self.ground,
            self.framed,
        )
    }

    /// Draws the step it is at.
    fn draw(&self) {
        if self.stage == Stage::Fading {
            if let Some(framed) = self.framed {
                let (width, height, dots) = self.circle(framed);
                self.holes.set(width, height, dots);
            }
            return;
        }
        let (Some(road), Some(framed)) = (self.road, self.framed) else {
            return;
        };
        self.place.set(road.at(self.step));
        let gone = way(self.step);
        if gone < 1.0 {
            let back = Back {
                gone,
                bottom: (road.game[1] + road.game[3]) / framed.height(),
                tall: self.window.get().layout.window.1 / framed.height(),
            };
            let (width, height, dots) = ground(framed.frame, self.ground, back);
            self.seam.set(width, height, dots);
        } else {
            self.seam.set(1, 1, vec![0; 4]);
        }
        let seen = home_seen(self.step).max(game_seen(self.step));
        self.holes.set(8, 8, holes(8, 8, |_, _| seen));
    }

    /// What is not seen of a game that comes in a circle, from where the picture is.
    fn circle(&self, Framed { frame, unit }: Framed) -> (u32, u32, Vec<u8>) {
        let dot = unit * f32::from(frame.dot);
        let dots = |points: f32| (points / dot).ceil().max(1.0) as usize;
        let window = self.window.get().layout.window;
        let (columns, lines) = (dots(window.0), dots(window.1));
        let (x, y) = frame.fade.middle();
        let (_, (left, top)) = self.home();
        let x = left / dot + x * f32::from(frame.width) / f32::from(frame.dot);
        let y = top / dot + y * f32::from(frame.height) / f32::from(frame.dot);
        let far = x.max(columns as f32 - x).hypot(y.max(lines as f32 - y));
        let soft = far * 0.3;
        let radius = (far + soft) * self.step as f32 / FADES as f32;
        let dots = holes(columns, lines, |i, j| {
            (radius - (i as f32 + 0.5 - x).hypot(j as f32 + 0.5 - y)) / soft
        });
        (columns as u32, lines as u32, dots)
    }

    /// Lets only some dots of this be seen. `unit`: the points to a square of the game's buttons.
    fn some_dots(&self, what: El, unit: f32) -> El {
        let (width, height) = self.window.get().layout.window;
        let tile = match (self.stage, self.framed) {
            (Stage::Fading, Some(framed)) => {
                let dot = framed.unit * f32::from(framed.frame.dot);
                let (columns, lines) = self.holes.size();
                [columns, lines].map(|dots| dots as f32 * dot)
            }
            _ => [8.0 * unit; 2],
        };
        // Over an opaque window this is as nothing, but what is inside is drawn apart: the holes
        // are made in it alone.
        what.blend_mode(BlendMode::SrcAtop).child(
            el().key("holes")
                .absolute(0.0, 0.0)
                .size(width, height)
                .pixels_tile(&self.holes, tile)
                .image_filter(ImageFilter::Nearest)
                .blend_mode(BlendMode::DstOut)
                .inert(),
        )
    }

    /// The home as far as it is seen.
    pub(crate) fn over_home(&self, home: El, unit: f32) -> El {
        if self.home_seen() == HomeSeen::Words && self.step > 0 {
            self.some_dots(home, unit)
        } else {
            home
        }
    }

    /// The same of the game.
    pub(crate) fn over_game(&self, game: El, unit: f32) -> El {
        let is_whole = self.has_picture() && self.step >= GAME;
        if self.sees_game() && !is_whole {
            self.some_dots(game, unit)
        } else {
            game
        }
    }
}

/// The dots that `seen` leaves out.
fn holes(columns: usize, lines: usize, seen: impl Fn(usize, usize) -> f32) -> Vec<u8> {
    holed(columns, lines, [0; 3], |x, y| {
        if seen(x, y) > bayer(x % 8, y % 8) {
            0.0
        } else {
            1.0
        }
    })
}

fn seconds(time: SystemTime) -> u64 {
    let since = time.duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

impl State {
    /// A game of the home was just started from it.
    pub(crate) fn wait_for_game(&mut self, game: &Game, is_shown: bool, tx: &mut Tx) {
        let Screen::Play(_) = &self.screen else {
            return;
        };
        let Some(window) = self.window.get() else {
            return;
        };
        let now = tx.clock();
        let stage = Stage::Waiting { is_late: false };
        let mut passage = Passage::new(stage, 0, game.key, window, now);
        passage.home = Some(window);
        self.left_home = passage.home;
        passage.is_shown = is_shown;
        passage.next = now + motion::PATIENCE;
        if is_shown {
            passage.still = self.shown_picture();
        }
        if let Some(still) = &passage.still {
            // On its way to the graphics card while the game starts.
            still.image.warm();
        }
        tx.wake_at(passage.next);
        // Nothing comes nor goes by itself: each thing has its steps.
        tx.instant();
        self.passage = Some(passage);
    }

    /// The player leaves the game: what is around its picture goes while its save is written.
    pub(crate) fn start_leaving(&mut self, tx: &mut Tx) {
        let Screen::Play(play) = &self.screen else {
            return;
        };
        let is_seen = play.has_started() && play.has_come() && play.stopped().is_none();
        let is_leaving = matches!(play.mode, Mode::Leaving);
        if self.passage.is_some()
            || self.is_covered()
            || self.is_still.get()
            || self.played_key.is_none()
            || !(is_leaving && is_seen)
        {
            return;
        }
        let Some(window) = self.window.get() else {
            return;
        };
        let now = tx.clock();
        let stage = Stage::Leaving { closed: None };
        let mut passage = Passage::new(stage, GAME, self.played_key, window, now);
        passage.home = self.left_home;
        passage.ground = play.ground();
        passage.left_on = Some(play.surface().clone());
        passage.left_at = seconds(SystemTime::now());
        if let Some(size) = play.picture_size()
            && let Some(place) = play.top_screen(window.layout.scale)
        {
            passage.left_place = place;
            passage.size = size;
            self.aim(&mut passage, place);
            passage.step -= 1;
            passage.next = now + motion::STEP;
            passage.draw();
            tx.wake_at(passage.next);
            tx.instant();
            self.passage = Some(passage);
        }
    }

    /// The game is over: what is left of it goes on being drawn.
    pub(crate) fn keep_left(&mut self, tx: &mut Tx) {
        let is_leaving = self.passage.as_ref().is_some_and(Passage::is_leaving);
        let Some(mut passage) = self.passage.take().filter(|_| is_leaving) else {
            return;
        };
        if let Screen::Play(mut play) = std::mem::replace(&mut self.screen, Screen::Home) {
            play.retire();
            passage.left = Some(play);
        }
        let now = tx.clock();
        passage.stage = Stage::Leaving { closed: Some(now) };
        tx.wake_at(passage.next);
        tx.instant();
        self.passage = Some(passage);
    }

    fn framed(&self, layout: &Layout) -> Framed {
        let count = self.library.as_ref().map_or(0, |all| all.games().len());
        Framed::of(layout, self.has_grid(), self.page() + 1 < count)
    }

    /// Where the picture goes from and to, as the window is now. `game`: its place there. Returns
    /// whether that changed.
    fn aim(&self, passage: &mut Passage, [left, top, width, height]: [f32; 4]) -> bool {
        let (home, (x, y)) = passage.home();
        let mut framed = passage.framed;
        if passage.laid != Some(home.layout) {
            passage.laid = Some(home.layout);
            framed = Some(self.framed(&home.layout));
        }
        let road = framed.map(|framed| Road {
            home: framed.picture(passage.size),
            game: [left - x, top - y, width, height],
            scale: home.layout.scale,
        });
        let is_changed = (passage.framed, passage.road) != (framed, road);
        (passage.framed, passage.road) = (framed, road);
        is_changed
    }

    /// The picture of the game the home shows large, when nothing covers it.
    fn shown_picture(&self) -> Option<Picture> {
        let (looks, layout) = (self.looks.as_ref()?, self.layout.get()?);
        let wanted = crate::pages::shown_look(self, &layout)?;
        let is_there = looks.is_shown(&wanted) && self.is_home_at_top();
        looks.get(&wanted).filter(|_| is_there)?.picture
    }

    /// The ground of the home, once it shows the game that was left as it will stay.
    fn home_as_left(&self, passage: &Passage) -> Option<Rgb> {
        let shown = self.library.as_ref()?.games().get(self.page())?;
        let played = shown.last_played.map_or(0, seconds);
        let (looks, layout) = (self.looks.as_ref()?, self.layout.get()?);
        let wanted = crate::pages::shown_look(self, &layout)?;
        let is_it = shown.key == passage.game && played >= passage.left_at;
        (is_it && looks.is_shown(&wanted))
            .then(|| looks.get(&wanted).map(|look| look.palette.ground))?
    }

    /// Called at each image. Returns whether the view changed.
    pub(crate) fn poll_passage(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(mut passage) = self.passage.take() else {
            return false;
        };
        let before = passage.drawn();
        let goes_on = if passage.is_leaving() {
            self.leaves(&mut passage, now)
        } else {
            self.enters(&mut passage, now)
        };
        if !goes_on {
            // The end of it, at once.
            tx.instant();
            return true;
        }
        let is_changed = passage.drawn() != before;
        if is_changed {
            tx.instant();
        }
        tx.wake_at(passage.next);
        self.passage = Some(passage);
        is_changed
    }

    /// Returns whether it is not over.
    fn enters(&self, passage: &mut Passage, now: f64) -> bool {
        let Screen::Play(play) = &self.screen else {
            return false;
        };
        let window = passage.window.get();
        if play.failure().is_some() {
            passage.stage = Stage::Waiting { is_late: false };
            passage.next = f64::INFINITY;
            return true;
        }
        if passage.is_waiting() {
            if !play.has_started() {
                if now >= passage.next {
                    // What is asked meanwhile says enough.
                    let is_late = !play.is_asking();
                    passage.stage = Stage::Waiting { is_late };
                    passage.next = if is_late { f64::INFINITY } else { now + 0.25 };
                }
                return true;
            }
            if !play.takes_presses() || self.is_still.get() {
                return false;
            }
            let place = play.top_screen(window.layout.scale);
            let (Some(place), Some(size)) = (place, play.picture_size()) else {
                // The view puts it there at the next image.
                passage.next = now;
                return true;
            };
            let is_it = |still: &Picture| play.is_from_picture() && still.size == size;
            if passage.still.as_ref().is_some_and(is_it) {
                passage.stage = Stage::Becoming;
            } else if play.has_come() {
                passage.stage = Stage::Fading;
            } else {
                passage.next = now + motion::STEP;
                return true;
            }
            passage.began = window;
            passage.size = size;
            self.aim(passage, place);
            passage.ground = play.ground();
            passage.step = 1;
            passage.next = now + motion::STEP;
            passage.draw();
            return true;
        }
        let is_turned = !passage.began.is_same_screen(&window);
        if is_turned || !play.takes_presses() || self.is_covered() {
            return false;
        }
        passage.has_come = play.has_come();
        let place = play.top_screen(window.layout.scale);
        let is_moved = place.is_some_and(|place| self.aim(passage, place));
        let steps = passage.steps_due(now);
        if steps == 0 {
            if is_moved {
                passage.draw();
            }
            return true;
        }
        let end = if passage.stage == Stage::Fading {
            FADES
        } else {
            GAME
        };
        let is_over = passage.step + steps >= end;
        if is_over && (passage.stage == Stage::Fading || play.has_come()) {
            return false;
        }
        passage.step = (passage.step + steps).min(end);
        passage.draw();
        true
    }

    /// Likewise.
    fn leaves(&self, passage: &mut Passage, now: f64) -> bool {
        let Stage::Leaving { closed } = passage.stage else {
            return false;
        };
        let is_home = matches!(self.screen, Screen::Home) && !self.is_covered();
        let is_ending = closed.is_some()
            || matches!(&self.screen, Screen::Play(play) if matches!(play.mode, Mode::Leaving));
        let window = passage.window.get();
        let is_turned = !passage.began.is_same_screen(&window);
        if !is_ending || is_turned || closed.is_some() && !is_home {
            return false;
        }
        let ground = closed.and_then(|_| self.home_as_left(passage));
        if closed.is_some_and(|at| now - at > motion::LEFT) || passage.step == 0 {
            return false;
        }
        let [left, top, width, height] = passage.left_place;
        let (x, y) = passage.began.within(&window);
        let is_moved = self.aim(passage, [left + x, top + y, width, height]);
        // It waits for the end of the game, then for the home to be the one of now.
        let least = match (closed, ground) {
            (None, _) => GAME_COMES + 1,
            (Some(_), None) => HOME_GONE,
            (Some(_), Some(_)) => 0,
        };
        let steps = passage.steps_due(now);
        let step = passage
            .step
            .saturating_sub(steps)
            .max(least.min(passage.step));
        if step != passage.step || is_moved {
            passage.step = step;
            if let Some(ground) = ground.filter(|_| !passage.sees_game()) {
                // Its last picture may give the game other colours: only that picture is seen.
                passage.ground = ground;
            }
            passage.draw();
        }
        if !passage.sees_game() {
            passage.left = None;
        }
        true
    }

    /// What is under the home and the game: the ground, the picture, the dither over it.
    pub(crate) fn passage_ground(&self) -> Option<El> {
        let passage = self
            .passage
            .as_ref()
            .filter(|passage| passage.has_picture())?;
        let framed = passage.framed?;
        let (width, height) = passage.window.get().layout.window;
        let (_, (left, top)) = passage.home();
        let whole = |key: &'static str| el().key(key).absolute(0.0, 0.0).size(width, height);
        // Until the game shows something, the still picture is what is known of it.
        let screen = match (&passage.left_on, &self.screen) {
            (Some(surface), _) => Some(surface),
            (None, Screen::Play(play)) if passage.has_come && passage.is_in_place() => {
                Some(play.surface())
            }
            _ => None,
        };
        let moving = match (screen, &passage.still) {
            (Some(surface), _) => Some(
                el().key("passage-screen")
                    .native_surface(surface, SurfaceFit::Stretch),
            ),
            (None, Some(still)) => Some(el().key("passage-picture").pixels(still.image.pixels())),
            (None, None) => None,
        };
        let [x, y, w, h] = passage.place.get();
        let moving = moving.map(|moving| {
            moving
                .absolute(x, y)
                .size(w, h)
                .live_rect(&passage.place)
                .image_filter(ImageFilter::Nearest)
        });
        let columns = f32::from(framed.frame.width.div_ceil(framed.frame.dot.into()));
        let lines = lines(framed.frame, height / framed.height()) as f32;
        let dot = f32::from(framed.frame.dot) * framed.unit;
        let seam = whole("passage-seam")
            .pixels_wrap(
                &passage.seam,
                [left, top, columns * dot, lines * dot],
                PixelsWrap::Extend,
            )
            .image_filter(ImageFilter::Nearest);
        // The road is in the window of the home.
        let home = el().key("passage-home").absolute(left, top);
        let home = home.size(width, height).children(moving);
        Some(
            whole("passage")
                .fill(colour::rgb(passage.ground))
                .inert()
                .a11y_hidden()
                .child(home)
                .child(seam),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Palette;
    use crate::pixel::{Art, Image, compose};

    /// Upright, sideways, in a window, and their scale.
    const WINDOWS: [((f32, f32), f32); 4] = [
        ((360.0, 800.0), 3.0),
        ((411.0, 914.0), 2.625),
        ((800.0, 360.0), 3.0),
        ((1280.0, 800.0), 1.0),
    ];
    const SIZES: [(usize, usize); 2] = [(240, 160), (256, 192)];

    /// Each window and each console, with a game's screen somewhere in it.
    fn each(mut check: impl FnMut(Framed, Road, (usize, usize), f32)) {
        for (window, scale) in WINDOWS {
            let layout = Layout::new(window, 0.0, scale);
            for (has_grid, has_next) in [(false, false), (false, true), (true, false)] {
                for size in SIZES {
                    let framed = Framed::of(&layout, has_grid, has_next);
                    let wide = (window.0 * 0.6 * scale).round() / scale;
                    let tall = (wide * size.1 as f32 / size.0 as f32 * scale).round() / scale;
                    let game = [20.0, 4.0, wide, tall];
                    let home = framed.picture(size);
                    check(framed, Road { home, game, scale }, size, window.1);
                }
            }
        }
    }

    /// Another colour for each pixel, but never that of a ground.
    fn picture((width, height): (usize, usize)) -> Art {
        let mut art = Art::new(width, height, [0; 3]);
        for (at, pixel) in art.pixels.iter_mut().enumerate() {
            *pixel = [255, (at % width) as u8, (at / width) as u8];
        }
        art
    }

    #[test]
    fn the_first_step_is_the_home_exactly() {
        each(|framed, road, size, _| {
            assert_eq!(road.at(0), road.home);
            let art = picture(size);
            let palette = Palette::house();
            let frame = Frame {
                peek: 0,
                ..framed.frame
            };
            let home = compose(frame, (&Image::Picture(art.clone()), &palette), None);
            let (columns, _, seam) = ground(frame, palette.ground, Back::NOT);
            let units = road.home.map(|side| side / framed.unit);
            let dot = usize::from(frame.dot);
            for (at, pixel) in home.pixels.iter().enumerate() {
                let (x, y) = (at % home.width, at / home.width);
                let is_ground = seam[(y / dot * columns as usize + x / dot) * 4 + 3] > 0;
                let of = |at: usize, start: usize, count: usize| {
                    let within = (at as f32 + 0.5 - units[start]) / units[start + 2];
                    (0.0..1.0)
                        .contains(&within)
                        .then_some((within * count as f32) as usize)
                };
                let seen = match (of(x, 0, size.0), of(y, 1, size.1)) {
                    (Some(x), Some(y)) if !is_ground => art.pixels[y * size.0 + x],
                    _ => palette.ground,
                };
                assert_eq!(*pixel, seen, "({x}, {y}) of {frame:?}");
            }
        });
    }

    #[test]
    fn the_last_step_is_the_game_exactly() {
        each(|_, road, _, _| {
            for step in MOVES.1..=GAME {
                assert_eq!(road.at(step), road.game);
            }
        });
        assert_eq!((home_seen(GAME), game_seen(GAME)), (0.0, 1.0));
        assert_eq!((home_seen(0), game_seen(0)), (1.0, 0.0));
    }

    #[test]
    fn the_character_goes_straight_from_one_place_to_the_other() {
        each(|_, road, _, _| {
            let character =
                |place: [f32; 4]| [0, 1].map(|side| place[side] + place[side + 2] / 2.0);
            let (from, to) = (character(road.home), character(road.game));
            let whole = (to[0] - from[0]).hypot(to[1] - from[1]);
            let mut before = 0.0;
            for step in 0..=GAME {
                let at = character(road.at(step));
                let (x, y) = (at[0] - from[0], at[1] - from[1]);
                let along = (x * (to[0] - from[0]) + y * (to[1] - from[1])) / whole;
                let aside = (x * (to[1] - from[1]) - y * (to[0] - from[0])).abs() / whole;
                // Each side is on a whole pixel.
                assert!(aside <= 1.0 / road.scale, "{aside} at {step}");
                assert!(along >= before - 1.0 / road.scale, "never back, at {step}");
                before = along;
                let wide = road.at(step)[2] / road.game[2];
                assert!(step == GAME || wide >= road.at(step + 1)[2] / road.game[2]);
            }
        });
    }

    #[test]
    fn images_that_come_late_do_not_take_the_steps_with_them_but_only_for_a_time() {
        let window = Window {
            layout: Layout::new(WINDOWS[0].0, 0.0, 1.0),
            safe: [0.0; 4],
            bottom: 0.0,
        };
        let steps = |images: &[f64]| {
            let mut passage = Passage::new(Stage::Becoming, 1, None, window, 0.0);
            passage.next = motion::STEP;
            let steps = images.iter().map(|now| passage.steps_due(*now));
            steps.collect::<Vec<_>>()
        };
        // At sixty images a second a step comes with the fourth or the fifth, and none is lost.
        let images: Vec<_> = (0..60).map(|image| f64::from(image) / 59.0).collect();
        assert_eq!(steps(&images).iter().sum::<usize>(), 15);
        // The graphics card prepares what it never drew, twice.
        assert_eq!(steps(&[0.3, 0.6]), [1, 1]);
        // On a slow phone the game is not waited for.
        assert!(steps(&[0.3, 0.6, 2.0])[2] > GAME);
        assert!(steps(&[2.0])[0] > GAME);
    }

    #[test]
    fn the_dither_is_gone_from_the_picture_when_it_arrives() {
        each(|framed, road, _, height| {
            let back = Back {
                gone: 1.0,
                bottom: (road.game[1] + road.game[3]) / framed.height(),
                tall: height / framed.height(),
            };
            let (columns, lines, seam) = ground(framed.frame, [0; 3], back);
            let dot = framed.unit * f32::from(framed.frame.dot);
            for at in 0..(columns * lines) as usize {
                let (x, y) = (at % columns as usize, at / columns as usize);
                let (x, y) = ((x as f32 + 0.5) * dot, (y as f32 + 0.5) * dot);
                let [left, top, width, height] = road.game;
                let is_over = x > left && x < left + width && y > top && y < top + height - dot;
                assert!(
                    !is_over || seam[at * 4 + 3] == 0,
                    "({x}, {y}) of {framed:?}"
                );
            }
        });
    }

    #[test]
    fn each_step_shows_more_dots_of_the_game_and_fewer_of_the_home() {
        let seen = |seen: f32| {
            let holes = holes(8, 8, |_, _| seen);
            holes
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|dot| dot[3] == 0)
                .count()
        };
        let home: Vec<_> = (0..=GAME).map(|step| seen(home_seen(step))).collect();
        let game: Vec<_> = (0..=GAME).map(|step| seen(game_seen(step))).collect();
        assert_eq!(home[..6], [64, 48, 32, 16, 0, 0]);
        assert_eq!(game[5..], [0, 0, 13, 26, 38, 51, 64]);
    }
}
