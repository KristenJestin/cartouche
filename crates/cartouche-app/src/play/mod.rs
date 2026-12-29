//! The game being played: its screens, its sound, and the hands on it.
//!
//! While it runs nothing builds the view again: a picture goes straight to its texture, and a
//! button that lights up is a [`Live`] value.

mod buttons;
mod game;
mod measure;
pub(crate) mod menu;
mod output;
mod placements;
mod pointer;
pub mod sound;
pub(crate) mod view;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use cartouche_core::layout::{
    Button, Console, Fingers, Fitted, Held, Hold, Layout, Part, Placement, Rect, Tap,
};
use cartouche_core::{EntryId, Timeline};
use cartouche_emu::Buttons;
use cartouche_input::{Action, PadId};
use cartouche_sync::Newer;
use rune::{BackGestureEvent, TouchEvent, TouchPhase, Waker};

use buttons::Lights;
use game::Game;
pub use game::Lent;
pub use game::{Answer, Asked, Folders, Start, Step};
pub(crate) use game::{left, lend, open_folder, open_saves};
use measure::{Do, Figures, Measure};
use output::{Computed, Screens};
use placements::Placements;
use pointer::Pointer;
use sound::{Keeper, Speakers};

use crate::brush::{Grid, Sheet};
use crate::logo::{Drawing, Logo};
use crate::measure::Recorder;
use crate::palette::{Palette, Rgb};
use crate::platform;
use crate::saves::list::moment;
use crate::saves::pictures::Pictures;
use crate::sharing::Share;

/// What a game needs of the program and of the system.
#[derive(Clone)]
pub struct Machine {
    pub folders: Folders,
    /// `None`: no sound at all.
    pub speakers: Option<Arc<dyn Speakers>>,
    /// Whether the player holds the screen in their hands: touch buttons are drawn. A gamepad
    /// turns them off.
    pub touch_buttons: bool,
}

/// The points to a square of what is drawn around a game.
pub(crate) fn square(window: (f32, f32), scale: f32) -> f32 {
    Grid::new(window, scale).unit
}

/// The mouse, among the fingers.
const MOUSE: u64 = u64::MAX;

/// Which device a key is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum From {
    Keyboard,
    Pad(PadId),
}

/// A key held since the game runs. Two keys may do the same: each is held on its own.
struct Key {
    from: From,
    name: String,
    action: Action,
}

pub(crate) enum Mode {
    Playing,
    Paused,
    /// The game starts again from its beginning if the player says yes.
    AskingReset,
    /// The player chooses where the buttons are.
    Placing,
    Measuring(Measure),
    Measured(Vec<Figures>),
    /// The game has no save of its own here: the one of the server is looked for.
    Looking,
    Offered(Offer),
    /// The save is being written.
    Leaving,
}

/// A save of the server that is newer than what this device has: the player says where the game goes
/// on.
pub(crate) struct Offer {
    pub(crate) newer: Newer,
    /// There is nothing else to play from.
    pub(crate) is_first: bool,
    /// When it came. It may come under a finger that plays: what was pressed for the game is no
    /// answer.
    since: f64,
}

impl Offer {
    /// How long until it hears an answer, in seconds.
    const DEAF: f64 = 0.5;
}

/// All that the places depend on. The last one: whether the screens are swapped.
type Holding = ((f32, f32), [f32; 4], Hold, Console, Placement, bool);

/// Where the screens and the buttons are now. The view, which knows the window, puts them there.
#[derive(Default)]
struct Placed {
    window: Option<Holding>,
    fitted: Rc<Fitted>,
}

pub(crate) struct Play {
    title: String,
    game: Game,
    console: Option<Console>,
    /// Why it did not start.
    failure: Option<String>,
    /// Why it stopped while it was played.
    stopped: Option<String>,
    /// What the game was asked and has not answered yet: nothing else is asked meanwhile.
    asked: Option<Asked>,
    share: Option<Share>,
    /// The last save of the server the player stayed away from: the game's thread hears it later.
    stayed: Option<Newer>,
    /// The player would not wait for the server.
    goes_without: bool,
    screens: Screens,
    sound: Option<Keeper>,
    computed: Computed,
    recorder: Rc<RefCell<Recorder>>,

    pub(crate) mode: Mode,
    /// The app is not on the screen.
    away: bool,
    /// What the game was last asked: to run, or not.
    runs: bool,
    touch_buttons: bool,
    /// One is connected: it takes the place of the touch buttons.
    gamepad: bool,
    /// The DS's two screens took each other's place.
    swapped: Cell<bool>,
    placed: RefCell<Placed>,
    fingers: RefCell<Fingers>,
    keys: Vec<Key>,
    pointer: Pointer,
    lights: Lights,
    /// Of what is offered, or was just kept, once it is.
    pictures: Option<Pictures>,
    pub(crate) sheet: Sheet,
    /// The game's own colours.
    pub(crate) palette: Palette,
    placements: RefCell<Placements>,
    /// The row the keyboard goes to when the menu opens: the one that opened what is closed.
    pub(crate) back_on: &'static str,
    /// When the snapshot was taken, while the menu it was asked from is open.
    kept: Option<String>,
    /// Beside that: a flash, then its picture.
    pub(crate) kept_logo: Logo,
    title_presses: (u32, f64),
    is_retired: bool,
}

/// What the screen the game is on must do after an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// Nothing the view reads changed.
    Nothing,
    Redraw,
    /// The game is over.
    Close,
}

impl Play {
    pub(crate) fn new(
        start: Start,
        machine: &Machine,
        waker: Waker,
        recorder: Rc<RefCell<Recorder>>,
    ) -> Play {
        let screens = Screens::default();
        screens.set_waker(&waker);
        let computed = Computed::default();
        let sound = machine.speakers.clone().map(Keeper::new);
        let pipe = sound.as_ref().map(|s| s.pipe().clone()).unwrap_or_default();
        let title = start.file.file_stem().unwrap_or_default().to_string_lossy();
        let share = start.share.clone();
        let placements = Placements::open(machine.folders.data.join("placements.json"));
        let play = Play {
            palette: Palette::named(&title),
            placements: RefCell::new(placements),
            pictures: None,
            sheet: Sheet::default(),
            back_on: menu::RESUME,
            kept: None,
            kept_logo: Logo::new(Drawing::Small),
            title: title.into_owned(),
            game: Game::start(
                start,
                machine.folders.clone(),
                screens.clone(),
                pipe,
                computed.clone(),
                waker,
            ),
            console: None,
            failure: None,
            stopped: None,
            asked: None,
            share,
            stayed: None,
            goes_without: false,
            screens,
            sound,
            computed,
            recorder,
            mode: Mode::Playing,
            away: false,
            runs: true,
            touch_buttons: machine.touch_buttons,
            gamepad: false,
            swapped: Cell::new(false),
            placed: RefCell::default(),
            fingers: RefCell::default(),
            keys: Vec::new(),
            pointer: Pointer::default(),
            lights: Lights::new(),
            title_presses: (0, 0.0),
            is_retired: false,
        };
        if let Some(sound) = &play.sound {
            sound.play(true);
        }
        platform::playing(true);
        play
    }

    /// The name the library gives it, instead of its file's.
    pub(crate) fn set_title(&mut self, title: &str) {
        self.title = title.to_owned();
    }

    /// The colours its cover gives it.
    pub(crate) fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// Whether time passes in the game.
    pub(crate) fn runs(&self) -> bool {
        !self.away && matches!(self.mode, Mode::Playing | Mode::Measuring(_))
    }

    /// Makes the game and its sound follow [`Play::runs`]. Returns what it is now, when it
    /// changed.
    fn follow(&mut self) -> Option<bool> {
        let runs = self.runs();
        if runs == self.runs {
            return None;
        }
        self.runs = runs;
        // The sound first: it stops at once, and the game a frame later.
        if let Some(sound) = &self.sound {
            sound.play(runs);
        }
        if runs {
            self.game.resume();
        } else {
            self.let_go();
            if !matches!(self.mode, Mode::Leaving) {
                self.game.pause();
            }
        }
        Some(runs)
    }

    fn turn_to(&mut self, mode: Mode) -> Then {
        if matches!(self.mode, Mode::Measuring(_)) {
            self.recorder.borrow_mut().stop();
            self.computed.stop();
        }
        if matches!(mode, Mode::Playing) {
            self.kept = None;
        }
        self.back_on = match self.mode {
            Mode::Placing => menu::PLACEMENT,
            Mode::AskingReset => menu::RESET,
            _ => menu::RESUME,
        };
        self.mode = mode;
        self.follow();
        Then::Redraw
    }

    pub(crate) fn pause(&mut self) -> Then {
        match self.mode {
            Mode::Playing | Mode::Measuring(_) => self.turn_to(Mode::Paused),
            _ => Then::Nothing,
        }
    }

    pub(crate) fn resume(&mut self) -> Then {
        if self.is_moving() {
            return Then::Nothing;
        }
        self.turn_to(Mode::Playing)
    }

    /// The game is on its way to another moment: until it is there, or cannot be, it stays paused.
    fn is_moving(&self) -> bool {
        matches!(self.asked, Some(Asked::Reset | Asked::GoBack))
    }

    pub(crate) fn asked(&self) -> Option<Asked> {
        self.asked
    }

    /// Returns whether it was asked: one thing at a time, however often a button is pressed.
    fn ask(&mut self, what: Asked, ask: impl FnOnce(&Game)) -> bool {
        if self.asked.is_some() || self.is_over() || matches!(self.mode, Mode::Leaving) {
            return false;
        }
        self.asked = Some(what);
        ask(&self.game);
        true
    }

    pub(crate) fn snapshot(&mut self) -> Then {
        self.ask(Asked::Snapshot, Game::snapshot);
        // The answer is what is said.
        Then::Nothing
    }

    pub(crate) fn ask_reset(&mut self) -> Then {
        self.turn_to(Mode::AskingReset)
    }

    pub(crate) fn reset(&mut self) -> Then {
        self.ask(Asked::Reset, Game::reset);
        Then::Redraw
    }

    pub(crate) fn go_back(&mut self, to: EntryId) -> bool {
        self.ask(Asked::GoBack, |game| game.go_back(to))
    }

    /// The game waits for the player, before it runs, to say from where.
    pub(crate) fn is_asking(&self) -> bool {
        !self.has_started() && matches!(self.mode, Mode::Looking | Mode::Offered(_))
    }

    /// What the server has that is newer, unless the player already answered.
    fn offered(&self) -> Option<Newer> {
        let offer = self.share.as_ref()?.offer()?;
        (self.stayed.as_ref() != Some(&offer)).then_some(offer)
    }

    fn offer(&mut self, newer: Newer, is_first: bool, since: f64) -> Then {
        self.turn_to(Mode::Offered(Offer {
            newer,
            is_first,
            since,
        }))
    }

    /// A page is over the game, with a picture of its own.
    pub(crate) fn shows_a_page(&self) -> bool {
        let asks = matches!(self.mode, Mode::Looking | Mode::Offered(_));
        asks || self.failure.is_some() || self.stopped.is_some()
    }

    /// Reads the picture of the moment on offer, or of the one just kept. Returns whether it came.
    pub(crate) fn look_at_moment(&mut self, waker: &Waker) -> bool {
        if !matches!(self.mode, Mode::Offered(_)) && self.kept.is_none() {
            self.pictures = None;
            return false;
        }
        if self.pictures.is_none()
            && let Some(timeline) = self.timeline()
        {
            self.pictures = Some(Pictures::new(timeline, waker.clone()));
            return true;
        }
        self.pictures.as_ref().is_some_and(Pictures::advance)
    }

    /// What the moment on offer looks like, when it was sent with it.
    pub(crate) fn offered_picture(&self) -> Option<rune::Pixels> {
        let Mode::Offered(offer) = &self.mode else {
            return None;
        };
        let entry = offer.newer.entry.as_ref()?;
        self.pictures.as_ref()?.get(entry)
    }

    /// The picture of the snapshot just taken, once it is read.
    pub(crate) fn kept_picture(&self) -> Option<rune::Pixels> {
        self.kept.as_ref()?;
        self.pictures.as_ref()?.get(&self.game.last_snapshot()?)
    }

    /// The offer, once it can be answered.
    fn heard(&self, now: f64) -> Option<Newer> {
        match &self.mode {
            Mode::Offered(offer) if self.asked.is_none() && now >= offer.since + Offer::DEAF => {
                Some(offer.newer.clone())
            }
            _ => None,
        }
    }

    /// Plays from the save of the server. Where the player is is kept first, if they are anywhere.
    pub(crate) fn take(&mut self, now: f64) -> Then {
        let Some(newer) = self.heard(now) else {
            return Then::Nothing;
        };
        if self.has_started() {
            if let Some(entry) = newer.entry {
                self.go_back(entry);
            }
            return Then::Redraw;
        }
        // It is on its way: it is not offered again meanwhile.
        self.stayed = Some(newer);
        self.game.take();
        self.turn_to(Mode::Playing)
    }

    /// Goes on from what is here.
    pub(crate) fn stay(&mut self, now: f64) -> Then {
        let Some(newer) = self.heard(now) else {
            return Then::Nothing;
        };
        self.stayed = Some(newer.clone());
        self.game.stay(newer);
        self.turn_to(Mode::Playing)
    }

    /// Does not wait for the server.
    pub(crate) fn go_without(&mut self) -> Then {
        self.goes_without = true;
        self.game.without();
        self.turn_to(Mode::Playing)
    }

    /// The end of what was asked. The game goes on from the moment it was taken to.
    pub(crate) fn take_answer(&mut self) -> Option<Answer> {
        let answer = self.game.take_answer()?;
        self.asked = None;
        match &answer {
            _ if matches!(self.mode, Mode::Leaving) => {}
            (Asked::Reset | Asked::GoBack, Ok(())) => drop(self.turn_to(Mode::Playing)),
            (Asked::Reset, Err(_)) => drop(self.turn_to(Mode::Paused)),
            (Asked::Snapshot, Ok(())) => {
                self.kept = Some(moment(std::time::SystemTime::now()).1);
                self.kept_logo.forget();
            }
            _ => {}
        }
        Some(answer)
    }

    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    pub(crate) fn timeline(&self) -> Option<Timeline> {
        self.game.timeline()
    }

    pub(crate) fn take_added(&self) -> bool {
        self.game.take_added()
    }

    pub(crate) fn take_elsewhere(&self) -> bool {
        self.game.take_elsewhere()
    }

    /// The game runs, or did.
    pub(crate) fn has_started(&self) -> bool {
        self.console.is_some()
    }

    /// How much of its start is done, from 0 to 1.
    pub(crate) fn started_part(&self) -> f32 {
        self.game.started_part()
    }

    fn is_over(&self) -> bool {
        self.failure.is_some() || self.stopped.is_some()
    }

    pub(crate) fn leave(&mut self) -> Then {
        if matches!(self.game.step(), Step::Failed(_) | Step::Stopped(_)) {
            return Then::Close;
        }
        self.game.leave();
        self.turn_to(Mode::Leaving)
    }

    /// Back, by a gesture, a button or Escape: it never closes the game. It pauses it, and from
    /// the pause goes back to it.
    pub(crate) fn back(&mut self) -> Then {
        match self.mode {
            _ if matches!(self.game.step(), Step::Failed(_) | Step::Stopped(_)) => Then::Close,
            Mode::Playing | Mode::Measuring(_) => self.pause(),
            Mode::Looking | Mode::Offered(_) if !self.has_started() => self.leave(),
            // To the menu, without an answer: it is asked again when the game goes on.
            Mode::Offered(_) if !self.is_moving() => self.turn_to(Mode::Paused),
            Mode::Looking | Mode::Offered(_) => Then::Nothing,
            Mode::Paused | Mode::Measured(_) => self.resume(),
            Mode::AskingReset if self.is_moving() => Then::Nothing,
            Mode::AskingReset | Mode::Placing => self.turn_to(Mode::Paused),
            Mode::Leaving => Then::Nothing,
        }
    }

    pub(crate) fn back_gesture(&mut self, event: BackGestureEvent) -> Then {
        match event {
            BackGestureEvent::Committed => self.back(),
            _ => Then::Nothing,
        }
    }

    /// The app left the screen, or came back to it: the game goes on from where it was, unless
    /// the player had paused it.
    pub(crate) fn seen(&mut self, seen: bool) {
        self.away = !seen;
        if !seen {
            // Even paused: the program may be killed from now on.
            self.game.away();
        }
        if matches!(self.mode, Mode::Measuring(_)) && !seen {
            self.turn_to(Mode::Paused);
        }
        self.follow();
    }

    /// Whether a key plays, rather than moves around what is over the game.
    pub(crate) fn takes_presses(&self) -> bool {
        self.runs() && !self.is_over()
    }

    /// A gamepad came, or the last one left. The view is built again.
    pub(crate) fn set_gamepad(&mut self, gamepad: bool) {
        self.gamepad = gamepad;
        // There are no buttons to place any more.
        if gamepad && matches!(self.mode, Mode::Placing) {
            self.mode = Mode::Paused;
        }
    }

    pub(crate) fn swap(&mut self) -> Then {
        self.swapped.set(!self.swapped.get());
        self.fingers.get_mut().clear();
        self.send();
        Then::Redraw
    }

    /// Whether the game goes on from the moment its last picture shows.
    pub(crate) fn is_from_picture(&self) -> bool {
        self.game.is_from_picture()
    }

    /// Whether the game showed something since it started.
    pub(crate) fn has_come(&self) -> bool {
        self.screens.has_come()
    }

    /// Where the console's top screen is, once the view put it there, on whole pixels.
    pub(crate) fn top_screen(&self, scale: f32) -> Option<[f32; 4]> {
        let placed = self.placed.borrow();
        placed.window?;
        let parts = [Part::Main, Part::Second].into_iter();
        let mut places = parts.filter(|part| self.shown_at(*part) == 0);
        let place = places.find_map(|part| placed.fitted.place(part))?;
        let place = view::on_pixels(place, scale);
        Some([place.x, place.y, place.width, place.height])
    }

    /// The size of the picture of its top screen.
    pub(crate) fn picture_size(&self) -> Option<(usize, usize)> {
        Some(match self.console? {
            Console::Gba => (240, 160),
            Console::Ds => (256, 192),
        })
    }

    pub(crate) fn surface(&self) -> &rune::NativeSurface {
        &self.screens.0[0]
    }

    /// What is around its screens: not the slate, which is the ground outside a game.
    #[expect(clippy::misnamed_getters)]
    pub(crate) fn ground(&self) -> Rgb {
        self.palette.around
    }

    /// The game is over and only drawn, for the time it goes away: all the rest ends as if this
    /// were dropped.
    pub(crate) fn retire(&mut self) {
        platform::playing(false);
        self.is_retired = true;
        self.game.end();
        self.sound = None;
    }

    /// Called at each image. `fingers` and keys do not come here: they reach the game at once.
    pub(crate) fn poll(&mut self, now: f64) -> Then {
        match self.game.step() {
            Step::Over => return Then::Close,
            Step::Looking if matches!(self.mode, Mode::Playing) && !self.goes_without => {
                return self.turn_to(Mode::Looking);
            }
            Step::Offering { newer, is_first }
                if matches!(self.mode, Mode::Playing | Mode::Looking)
                    && self.stayed.as_ref() != Some(&newer) =>
            {
                return self.offer(newer, is_first, now);
            }
            Step::Running(console) if self.console != Some(console) => {
                let was_asking = self.is_asking();
                self.console = Some(console);
                if was_asking {
                    // The server did not answer in time.
                    self.turn_to(Mode::Playing);
                }
                return Then::Redraw;
            }
            Step::Failed(error) if self.failure.is_none() => {
                self.failure = Some(error);
                return Then::Redraw;
            }
            Step::Stopped(error) if self.stopped.is_none() => {
                self.stopped = Some(error);
                self.asked = None;
                // In silence, and with no key held.
                return self.turn_to(Mode::Paused);
            }
            _ => {}
        }
        if matches!(self.mode, Mode::Playing)
            && self.has_started()
            && !self.away
            && self.asked.is_none()
            && let Some(newer) = self.offered()
        {
            return self.offer(newer, false, now);
        }
        // The moment on offer did not open: its save takes its place.
        if let Mode::Offered(offer) = &self.mode
            && offer.newer.is_moment
            && self.has_started()
            && self.asked.is_none()
            && let Some(newer) = self.offered().filter(|newer| !newer.is_moment)
        {
            return self.offer(newer, false, now);
        }
        if let Some((hz, at)) = self.recorder.borrow().refreshed {
            self.game.display(hz, at);
        }
        if platform::called() && self.pause() == Then::Redraw {
            return Then::Redraw;
        }
        let (runs, fitted) = (self.runs(), self.placed.get_mut().fitted.clone());
        let on = self.touch_screen(&fitted);
        if self.pointer.step(now, runs, on) && self.touches() {
            self.send();
        }
        self.poll_measure(now)
    }

    /// What to say of the save, once: it could not be written.
    pub(crate) fn save_failed(&self) -> bool {
        self.game.take_failure().is_some()
    }

    /// Why the game did not start.
    pub(crate) fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Why the game stopped by itself.
    pub(crate) fn stopped(&self) -> Option<&str> {
        self.stopped.as_deref()
    }

    fn poll_measure(&mut self, now: f64) -> Then {
        let finger = !self.fingers.get_mut().is_empty();
        let Mode::Measuring(measure) = &mut self.mode else {
            return Then::Nothing;
        };
        let cuts = self.sound.as_ref().map_or(0, |s| s.pipe().cuts());
        match measure.step(now, finger) {
            Do::Nothing => Then::Nothing,
            Do::Show => Then::Redraw,
            Do::Start => {
                self.recorder.borrow_mut().start();
                self.computed.start();
                measure.cuts = cuts;
                Then::Nothing
            }
            Do::Forget => {
                self.recorder.borrow_mut().stop();
                self.computed.stop();
                Then::Redraw
            }
            Do::Stop => {
                let figures = Figures {
                    shown: self.recorder.borrow_mut().stop(),
                    cuts: cuts - measure.cuts,
                    ..Figures::default()
                };
                if !measure.record(figures.with_frames(&self.computed.stop())) {
                    let done = std::mem::take(&mut measure.done);
                    self.turn_to(Mode::Measured(done));
                }
                Then::Redraw
            }
        }
    }

    /// Five presses in a row on the title of the pause sheet.
    pub(crate) fn title_pressed(&mut self, now: f64) -> Then {
        let (count, last) = self.title_presses;
        let count = if now - last < 1.0 { count + 1 } else { 1 };
        self.title_presses = (count, now);
        if count < 5 {
            return Then::Nothing;
        }
        self.title_presses = (0, 0.0);
        self.turn_to(Mode::Measuring(Measure::new()))
    }

    /// Where everything is in a window of this size. When that changes, what was held is let go:
    /// the fingers are no longer on what they pressed.
    fn place(&self, console: Console, window: (f32, f32), safe: [f32; 4]) -> (Rc<Fitted>, Hold) {
        let [top, right, bottom, left] = safe;
        let area = (
            (window.0 - left - right).max(1.0),
            (window.1 - top - bottom).max(1.0),
        );
        let hold = match self.touch_buttons && !self.gamepad {
            false => Hold::HandsOff,
            true if area.0 > area.1 => Hold::Landscape,
            true => Hold::Portrait,
        };
        let placement = self.placements.borrow().get(console, hold);
        let now = Some((window, safe, hold, console, placement, self.swapped.get()));
        let mut placed = self.placed.borrow_mut();
        if placed.window != now {
            let layout = Layout::ready(console, hold, placement, area);
            *placed = Placed {
                window: now,
                fitted: Rc::new(layout.fit(layout.area(window, safe))),
            };
            self.sheet.clear();
            drop(placed);
            self.fingers.borrow_mut().clear();
            let on = self.touch_screen(&self.placed.borrow().fitted);
            self.pointer.place(on);
            self.send();
            return (self.placed.borrow().fitted.clone(), hold);
        }
        (placed.fitted.clone(), hold)
    }

    /// How the player holds the game, once it was shown.
    fn hold(&self) -> Option<Hold> {
        self.placed.borrow().window.map(|(_, _, hold, ..)| hold)
    }

    /// Which of the console's screens, from the top, is shown at a place.
    fn shown_at(&self, part: Part) -> usize {
        usize::from((part == Part::Second) != self.swapped.get())
    }

    /// Where the DS's touch screen is shown.
    fn touch_screen(&self, fitted: &Fitted) -> Option<Rect> {
        fitted.place(Part::Second)?;
        [Part::Main, Part::Second]
            .into_iter()
            .find(|part| self.shown_at(*part) == 1)
            .and_then(|part| fitted.place(part))
    }

    pub(crate) fn touch(&mut self, event: &TouchEvent) -> Then {
        self.finger(event.id, event.phase, (event.window_x, event.window_y))
    }

    pub(crate) fn mouse(&mut self, phase: TouchPhase, at: (f32, f32)) -> Then {
        self.finger(MOUSE, phase, at)
    }

    fn finger(&mut self, id: u64, phase: TouchPhase, at: (f32, f32)) -> Then {
        if !self.runs() {
            return Then::Nothing;
        }
        let fitted = self.placed.get_mut().fitted.clone();
        let touch = self.touch_screen(&fitted);
        let fingers = self.fingers.get_mut();
        let mut tap = None;
        match phase {
            TouchPhase::Started => fingers.down(id, at, &fitted, touch),
            TouchPhase::Moved => fingers.moved(id, at),
            TouchPhase::Ended => tap = fingers.up(id, at, &fitted),
            TouchPhase::Cancelled => fingers.cancel(id),
        }
        self.send();
        match tap {
            Some(Tap::Menu) => self.pause(),
            Some(Tap::Swap) => self.swap(),
            None => Then::Nothing,
        }
    }

    /// A key goes down while the game runs: at once in the game, however short.
    pub(crate) fn press(&mut self, from: From, name: &str, action: Action) -> Then {
        if !self.takes_presses() {
            return Then::Nothing;
        }
        self.keys
            .retain(|key| !(key.from == from && key.name == name));
        self.keys.push(Key {
            from,
            name: name.to_owned(),
            action,
        });
        if action == Action::Touch {
            self.pointer.show();
        }
        self.send();
        // The two together are the menu of a gamepad without a button in the middle.
        let together = |button| {
            let mut keys = self.keys.iter();
            keys.any(|key| key.from == from && key.action == Action::Button(button))
        };
        let on_a_pad = from != From::Keyboard;
        if action == Action::Menu || on_a_pad && together(Button::Select) && together(Button::Start)
        {
            return self.pause();
        }
        Then::Nothing
    }

    /// A key that was not pressed in the game releases nothing.
    pub(crate) fn release(&mut self, from: From, name: &str) {
        let before = self.keys.len();
        self.keys
            .retain(|key| !(key.from == from && key.name == name));
        if self.keys.len() != before {
            self.send();
        }
    }

    pub(crate) fn release_keyboard(&mut self) {
        self.keys.retain(|key| key.from != From::Keyboard);
        self.send();
    }

    pub(crate) fn right_stick(&mut self, stick: (f32, f32)) {
        self.pointer.stick = stick;
    }

    /// A key puts the stylus on the screen.
    fn touches(&self) -> bool {
        self.keys.iter().any(|key| key.action == Action::Touch)
    }

    pub(crate) fn let_go(&mut self) {
        self.keys.clear();
        self.fingers.get_mut().clear();
        self.send();
    }

    /// Tells the game what is held, by all hands together.
    fn send(&self) {
        let placed = self.placed.borrow();
        let touch = self.touch_screen(&placed.fitted);
        let Held {
            mut buttons,
            stylus,
        } = self.fingers.borrow().held(&placed.fitted, touch);
        let keys = self.keys.iter();
        buttons.extend(keys.filter_map(|key| match key.action {
            Action::Button(button) => Some(button),
            Action::Menu | Action::Touch => None,
        }));
        let stylus =
            stylus.or_else(|| (touch.is_some() && self.touches()).then(|| self.pointer.at()));
        self.lights.show(&buttons);
        let buttons = buttons
            .into_iter()
            .fold(Buttons::default(), |all, button| all | wire(button));
        self.game.input(buttons, stylus);
    }
}

impl Drop for Play {
    fn drop(&mut self) {
        // Another game may play by then.
        if !self.is_retired {
            platform::playing(false);
        }
    }
}

fn wire(button: Button) -> Buttons {
    match button {
        Button::A => Buttons::A,
        Button::B => Buttons::B,
        Button::X => Buttons::X,
        Button::Y => Buttons::Y,
        Button::L => Buttons::L,
        Button::R => Buttons::R,
        Button::Start => Buttons::START,
        Button::Select => Buttons::SELECT,
        Button::Up => Buttons::UP,
        Button::Down => Buttons::DOWN,
        Button::Left => Buttons::LEFT,
        Button::Right => Buttons::RIGHT,
    }
}

#[cfg(test)]
mod tests;
