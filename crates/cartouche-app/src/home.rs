//! The home screen's state: what is open, where the lists are, and what goes on by itself.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use cartouche_input::Store;
use cartouche_library::Error;
use rune::{
    Key, KeyEvent, LiveRegion, NetworkStatus, PhysicalInput, ScrollPos, TextEdit, Tx, Waker,
};

use crate::add::Add;
use crate::controls::Controls;
use crate::covers::Covers;
use crate::games::Games;
use crate::invented;
use crate::layout::{Grid, GridPlace, Layout, Place};
use crate::library::{Game, Library, Place as Kept};
use crate::measure::{self, Pass, Recorder};
use crate::play::{self, Machine, Mode, Play, Start, Then};
use crate::saves::Saves;
use crate::sharing::Share;
use crate::strings;
use crate::theme::motion;
use crate::update::Updates;

/// The scrolling lists, by their name on the screen.
pub(crate) const HOME: &str = "home";
pub(crate) const RESULTS: &str = "results";
pub(crate) const MEASURED: &str = "measured";
pub(crate) const SEARCH_FIELD: &str = "search-field";

/// Where the games come from.
#[derive(Clone)]
pub enum Source {
    /// The player's own: on this device, and on their server.
    Games(Games),
    Library(Library),
    /// The invented games, drawn into this folder the first time.
    Invented {
        cache: PathBuf,
    },
    InventedMany {
        cache: PathBuf,
    },
}

impl Source {
    fn cache(&self) -> PathBuf {
        match self {
            Source::Games(_) | Source::Library(_) => std::env::temp_dir(),
            Source::Invented { cache } | Source::InventedMany { cache } => cache.clone(),
        }
    }
}

pub(crate) enum Screen {
    Home,
    Search,
    Add(Add),
    Measure(Measure),
    Play(Box<Play>),
}

pub(crate) enum Measure {
    /// The covers are being drawn; this many are.
    Preparing { ready: usize },
    Running {
        /// `None` until the first image of the pass.
        since: Option<f64>,
        /// The first pass, once the second runs.
        down: Option<Pass>,
    },
    Done {
        down: Option<Pass>,
        up: Option<Pass>,
    },
}

/// What another thread hands over.
type Arriving = Arc<Mutex<Option<std::io::Result<Library>>>>;

pub struct State {
    source: Source,
    pub(crate) waker: Option<Waker>,
    /// `None` until it is read.
    pub(crate) library: Option<Rc<Library>>,
    arriving: Arriving,
    /// `None` when they are invented.
    pub(crate) games: Option<Games>,
    pub(crate) covers: Option<Rc<Covers>>,
    pub(crate) screen: Screen,

    /// The layout the view last used. The view only has `&State`.
    pub(crate) layout: Cell<Option<(Layout, Grid)>>,
    placed: Placed<Place>,
    placed_results: Placed<GridPlace>,

    pub(crate) query: TextEdit,
    pub(crate) found: Rc<Vec<usize>>,
    searched: String,

    /// Of the player's server, as they type it.
    pub(crate) address: TextEdit,
    /// Files are held over the window.
    pub(crate) is_dropping: bool,

    pub(crate) notice: Option<Cow<'static, str>>,
    notice_until: f64,
    /// None where the app does not update itself: on a computer, or in a local build.
    pub(crate) updates: Option<Updates>,

    /// How many times in a row the app's name was pressed, and when it last was.
    name_presses: (u32, f64),
    /// How far the measured list scrolls, once it is laid out.
    pub(crate) measured_end: f32,
    pub(crate) many: Option<Rc<Library>>,
    many_arriving: Arriving,
    pub(crate) many_ready: Arc<AtomicUsize>,
    pub(crate) recorder: Rc<RefCell<Recorder>>,

    pub(crate) controls: Controls,
    /// The saves of a game, over the home or over the game while it is paused.
    pub(crate) saves: Option<Saves>,

    /// `None`: this app cannot play.
    pub(crate) machine: Option<Machine>,
    /// The game being played, when it is one of the library.
    pub(crate) played_key: Option<cartouche_library::Key>,
    /// A game to open as soon as the app is up.
    first: Option<PathBuf>,
}

/// A place in a list, and the layout the list is at that place in.
#[derive(Default)]
struct Placed<P> {
    place: P,
    layout: Option<(Layout, Grid)>,
    /// The list is being put at `place`: what it says next is not the player's scroll, and may
    /// be short of it when the list ends before.
    putting: bool,
}

impl<P: Copy> Placed<P> {
    /// The list moved, or its window changed. The place follows the player's scroll, and the
    /// list goes back to the place after a rotation.
    fn scrolled(&mut self, layout: (Layout, Grid), read: impl FnOnce() -> P, put: impl FnOnce(P)) {
        if self.layout.is_some_and(|before| before != layout) {
            self.layout = Some(layout);
            self.putting = true;
            put(self.place);
        } else {
            self.layout = Some(layout);
            if !std::mem::take(&mut self.putting) {
                self.place = read();
            }
        }
    }
}

impl State {
    pub(crate) fn new(
        source: Source,
        recorder: Rc<RefCell<Recorder>>,
        updates: Option<Updates>,
    ) -> Self {
        let library = match &source {
            Source::Library(library) => Some(Rc::new(library.clone())),
            _ => None,
        };
        let games = match &source {
            Source::Games(games) => Some(games.clone()),
            _ => None,
        };
        State {
            games,
            address: TextEdit::new(""),
            is_dropping: false,
            source,
            waker: None,
            library,
            arriving: Arriving::default(),
            covers: None,
            screen: Screen::Home,
            layout: Cell::new(None),
            placed: Placed::default(),
            placed_results: Placed::default(),
            query: TextEdit::new(""),
            found: Rc::default(),
            searched: String::new(),
            notice: None,
            notice_until: 0.0,
            updates,
            name_presses: (0, 0.0),
            measured_end: 0.0,
            many: None,
            many_arriving: Arriving::default(),
            many_ready: Arc::default(),
            recorder,
            controls: Controls::new(Store::in_memory()),
            saves: None,
            machine: None,
            played_key: None,
            first: None,
        }
    }

    pub(crate) fn with_machine(mut self, machine: Machine, first: Option<PathBuf>) -> Self {
        self.controls = Controls::new(Store::open(machine.folders.data.join("keys.json")));
        if let Some(games) = &self.games {
            games.plays_in(machine.folders.clone());
        }
        (self.machine, self.first) = (Some(machine), first);
        self
    }

    /// Plays the game in this file.
    pub(crate) fn open_game(&mut self, file: PathBuf, share: Option<Share>, tx: &mut Tx) {
        self.start_game(
            Start {
                file,
                saves: None,
                from: None,
                share,
            },
            tx,
        );
    }

    pub(crate) fn start_game(&mut self, start: Start, tx: &mut Tx) {
        let (Some(machine), Some(waker)) = (&self.machine, &self.waker) else {
            return;
        };
        // One game at a time: the one before ends first.
        self.screen = Screen::Home;
        let mut play = Play::new(start, machine, waker.clone(), self.recorder.clone());
        play.set_gamepad(self.controls.pads.any());
        self.screen = Screen::Play(Box::new(play));
        self.tell_updates(true);
        tx.set_keep_awake(true);
        tx.focus_when_shown(play::view::PLAY, false);
    }

    /// A new version is never installed over a game being played.
    fn tell_updates(&self, playing: bool) {
        if let Some(updates) = &self.updates {
            updates.set_playing(playing);
        }
    }

    pub(crate) fn plays(&self) -> bool {
        matches!(&self.screen, Screen::Play(play) if play.runs())
    }

    /// Something happened to the game being played.
    pub(crate) fn playing(&mut self, tx: &mut Tx, what: impl FnOnce(&mut Play) -> Then) {
        let Screen::Play(play) = &mut self.screen else {
            return;
        };
        let then = what(play);
        if then == Then::Nothing {
            tx.live_only();
        }
        self.after(then, tx);
    }

    pub(crate) fn after(&mut self, then: Then, tx: &mut Tx) {
        match then {
            Then::Nothing => {}
            Then::Redraw => self.played(tx),
            Then::Close => self.close_game(tx),
        }
    }

    /// A key of the keyboard, during a game. Returns whether it is one of the game's.
    pub(crate) fn play_key(&mut self, input: &PhysicalInput) -> bool {
        self.controls.see(input);
        let Screen::Play(play) = &mut self.screen else {
            return false;
        };
        match input {
            PhysicalInput::Key {
                key,
                pressed,
                mods,
                repeat,
                ..
            } => {
                let Some((name, action)) = self.controls.of_key(*key) else {
                    return false;
                };
                // With one of these the key is a shortcut of the app or of the system.
                let shortcut = mods.ctrl || mods.alt || mods.logo;
                if !pressed {
                    play.release(play::From::Keyboard, name);
                } else if !repeat && !shortcut {
                    self.controls.by_pad = false;
                    play.press(play::From::Keyboard, name, action);
                }
                play.runs()
            }
            PhysicalInput::FocusLost => {
                play.release_keyboard();
                false
            }
            PhysicalInput::Modifiers(_) => false,
        }
    }

    /// The game stopped or went on.
    pub(crate) fn played(&mut self, tx: &mut Tx) {
        let runs = self.plays();
        tx.set_keep_awake(runs);
        if self.is_covered() {
            return;
        }
        // The keyboard goes where it is of use.
        let key = if runs {
            play::view::PLAY
        } else if matches!(&self.screen, Screen::Play(play) if matches!(play.mode, Mode::AskingReset))
        {
            // A second press by mistake changes nothing.
            play::view::CANCEL_RESET
        } else if matches!(&self.screen, Screen::Play(play) if play.stopped().is_some()) {
            play::view::BACK_TO_GAMES
        } else if matches!(&self.screen, Screen::Play(play) if matches!(play.mode, Mode::Offered(_)))
        {
            play::view::TAKE
        } else if matches!(&self.screen, Screen::Play(play) if matches!(play.mode, Mode::Looking)) {
            play::view::WITHOUT
        } else {
            play::view::RESUME
        };
        tx.focus_when_shown(key, self.controls.by_pad && !runs);
    }

    pub(crate) fn close_game(&mut self, tx: &mut Tx) {
        if let Screen::Play(play) = &self.screen {
            let failed = play.save_failed();
            self.was_played();
            self.saves = None;
            self.end_game(tx);
            if self.controls.pads.any() {
                tx.focus_when_shown("resume", self.controls.by_pad);
            }
            if failed {
                self.say(strings::SAVE_FAILED, tx);
            }
        }
    }

    pub(crate) fn end_game(&mut self, tx: &mut Tx) {
        self.played_key = None;
        self.screen = Screen::Home;
        // For what the games became meanwhile.
        tx.wake_after(Duration::ZERO);
        self.tell_updates(false);
        tx.set_keep_awake(false);
    }

    /// The program ends: the game's save must be on the disk before.
    pub(crate) fn quit(&mut self, _: &mut Tx) {
        if matches!(self.screen, Screen::Play(_)) {
            let written = self.was_played();
            self.screen = Screen::Home;
            if let Some(written) = written {
                let _ = written.join();
            }
        }
    }

    /// The game of the library that is played was, until now: the home resumes the last one.
    fn was_played(&self) -> Option<JoinHandle<()>> {
        match (&self.screen, &self.games, self.played_key) {
            (Screen::Play(play), Some(games), Some(key)) if play.has_started() => {
                games.was_played(key)
            }
            _ => None,
        }
    }

    /// The app left the screen, or came back to it.
    pub(crate) fn seen(&mut self, seen: bool, tx: &mut Tx) {
        match &self.games {
            Some(games) if seen => games.is_back(),
            // The program may be killed from now on.
            _ => drop(self.was_played()),
        }
        if let Screen::Play(play) = &mut self.screen {
            play.seen(seen);
            self.played(tx);
        }
    }

    fn poll_play(&mut self, now: f64, tx: &mut Tx) -> bool {
        if let Some(file) = self.first.take() {
            self.open_game(file, None, tx);
            return true;
        }
        let Screen::Play(play) = &mut self.screen else {
            return false;
        };
        let then = play.poll(now);
        if let Some(answer) = play.take_answer() {
            self.answered(answer, tx);
            return true;
        }
        if play.stopped().is_some() && then == Then::Redraw {
            // What stopped it is said over the game.
            self.saves = None;
        }
        let is_elsewhere = play.has_started() && play.take_elsewhere();
        let has_gone = self.poll_going_back(tx);
        if is_elsewhere {
            self.say(strings::NOT_WHERE_LEFT, tx);
        }
        if has_gone || is_elsewhere {
            return true;
        }
        let Screen::Play(play) = &mut self.screen else {
            return false;
        };
        if play.save_failed() {
            self.say(strings::SAVE_FAILED, tx);
            return true;
        }
        self.after(then, tx);
        then != Then::Nothing
    }

    pub(crate) fn setup(&mut self, waker: Waker) {
        self.covers = Some(Rc::new(Covers::new(waker.clone())));
        self.waker = Some(waker.clone());
        if let Some(updates) = &self.updates {
            updates.set_waker(waker.clone());
        }
        let into = self.arriving.clone();
        match &self.source {
            Source::Library(_) => {}
            Source::Games(games) => games.start(waker),
            Source::Invented { cache } => {
                let cache = cache.clone();
                bring(into, waker, move || invented::few(&cache));
            }
            Source::InventedMany { cache } => {
                let cache = cache.clone();
                bring(into, waker, move || invented::many(&cache, |_| {}));
            }
        }
    }

    /// Nothing is being read any more: what is on the screen will stay as it is.
    pub(crate) fn is_settled(&self) -> bool {
        // These wait for the player, and have no cover.
        if matches!(self.screen, Screen::Add(_)) || self.unreadable().is_some() {
            return true;
        }
        if let Some(saves) = &self.saves {
            return saves.is_settled();
        }
        self.library.is_some()
            && self
                .covers
                .as_ref()
                .is_some_and(|covers| covers.is_settled())
    }

    /// Why the games of the device could not be read.
    pub(crate) fn unreadable(&self) -> Option<Error> {
        self.games.as_ref()?.look().unreadable
    }

    /// Called at each image; returns whether the view changed.
    pub(crate) fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = self.updates.as_ref().is_some_and(Updates::take_changed);
        if let Some(library) = take(&self.arriving) {
            self.library = Some(Rc::new(library));
            self.search();
            changed = true;
        }
        // What the games become waits for the end of the one being played: nothing builds the view
        // meanwhile.
        if !matches!(self.screen, Screen::Play(_)) {
            changed |= self.poll_games(tx);
            changed |= self.poll_add(tx);
        }
        if let Some(covers) = &self.covers {
            let progress = covers.advance(now);
            changed |= progress.arrived;
            if progress.hurry {
                tx.wake_after(Duration::ZERO);
            }
        }
        if self.notice.is_some() && now >= self.notice_until {
            self.notice = None;
            changed = true;
        }
        if matches!(self.screen, Screen::Search) && self.query.text != self.searched {
            self.searched = self.query.text.to_owned();
            self.search();
            tx.scroll_to_y(RESULTS, 0.0);
            changed = true;
        }
        changed |= self.poll_controls(now, tx);
        changed |= self.poll_play(now, tx);
        changed |= self.poll_saves(tx);
        changed | self.poll_measure(now, tx)
    }

    fn poll_games(&mut self, tx: &mut Tx) -> bool {
        let Some(games) = self.games.clone() else {
            return false;
        };
        let mut changed = games.take_changed();
        if let Some(library) = games.take_library() {
            self.library = Some(Rc::new(library));
            if matches!(self.screen, Screen::Search) {
                self.search();
            }
            changed = true;
        }
        if let Some(why) = games.take_failed().last() {
            self.say(strings::not_downloaded(why), tx);
        }
        changed
    }

    /// A press on a game: plays it, brings it to the device, or stops bringing it.
    pub(crate) fn press_game(&mut self, game: &Game, tx: &mut Tx) {
        match (&game.place, game.key, &self.games) {
            (Kept::Elsewhere { downloading, .. }, Some(key), Some(games)) => {
                if *downloading {
                    games.stop(&key);
                } else if !games.download(key) {
                    self.say(strings::SIGN_IN_FIRST, tx);
                }
            }
            (Kept::OnDevice(Some(file)), key, _) if self.machine.is_some() => {
                let share = self.share_of(key);
                self.open_game(file.clone(), share, tx);
                self.played_key = key;
                if let Screen::Play(play) = &mut self.screen {
                    play.set_title(&game.title);
                }
            }
            // An invented game.
            _ => self.say(strings::NO_PLAY_YET, tx),
        }
    }

    /// How the saves of a game of the library are shared.
    pub(crate) fn share_of(&self, key: Option<cartouche_library::Key>) -> Option<Share> {
        Some(self.games.as_ref()?.share_of(key?))
    }

    pub(crate) fn network_changed(&mut self, network: NetworkStatus, _: &mut Tx) {
        if let (true, Some(games)) = (network.is_online(), &self.games) {
            games.is_back();
        }
    }

    pub(crate) fn say(&mut self, notice: impl Into<Cow<'static, str>>, tx: &mut Tx) {
        let notice = notice.into();
        // It leaves by itself, out of the way of a screen reader too.
        tx.announce(&*notice, LiveRegion::Polite);
        self.notice = Some(notice);
        let notice = self.notice.as_ref().map_or(0, |notice| notice.len());
        self.notice_until = tx.clock() + motion::notice(notice);
        tx.wake_at(self.notice_until);
    }

    pub(crate) fn key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if self.is_covered() {
            return false;
        }
        match (&key.key, &self.screen) {
            (Key::Text(text), Screen::Home) if text == "/" => {
                self.open_search(tx);
                true
            }
            (Key::Command('f'), Screen::Home) => {
                self.open_search(tx);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn open_search(&mut self, tx: &mut Tx) {
        self.query = TextEdit::new("");
        self.searched.clear();
        self.placed_results = Placed::default();
        self.search();
        self.screen = Screen::Search;
        tx.focus_when_shown(SEARCH_FIELD, false);
    }

    fn search(&mut self) {
        if let Some(library) = &self.library {
            self.found = Rc::new(library.search(&self.searched));
        }
    }

    pub(crate) fn close(&mut self) {
        self.recorder.borrow_mut().stop();
        self.screen = Screen::Home;
    }

    pub(crate) fn home_scrolled(&mut self, at: ScrollPos, tx: &mut Tx) {
        tx.live_only();
        let (Some((layout, grid)), Some(library)) = (self.layout.get(), &self.library) else {
            return;
        };
        let shelves: Vec<usize> = library.shelves().iter().map(|(_, on)| on.len()).collect();
        let has_card = library.last_played().is_some();
        self.placed.scrolled(
            (layout, grid),
            || Place::at(at.offset[1], &layout, has_card, &shelves),
            |place| tx.scroll_to_y(HOME, place.y(&layout, has_card, &shelves)),
        );
    }

    pub(crate) fn results_scrolled(&mut self, at: ScrollPos, tx: &mut Tx) {
        tx.live_only();
        let Some((layout, grid)) = self.layout.get() else {
            return;
        };
        self.placed_results.scrolled(
            (layout, grid),
            || GridPlace::at(at.offset[1], grid),
            |place| tx.scroll_to_y(RESULTS, place.y(grid)),
        );
    }

    /// Five presses in a row, and not a long one: in a real window Rune did not report those.
    pub(crate) fn name_pressed(&mut self, tx: &mut Tx) {
        let (count, last) = self.name_presses;
        let now = tx.clock();
        let count = if now - last < 1.0 { count + 1 } else { 1 };
        self.name_presses = (count, now);
        if count == 5 {
            self.open_measure(tx);
        }
    }

    fn open_measure(&mut self, tx: &mut Tx) {
        self.notice = None;
        if self.many.is_some() {
            self.run_measure(tx);
            return;
        }
        self.screen = Screen::Measure(Measure::Preparing { ready: 0 });
        let already = self.many_ready.fetch_max(1, Ordering::Relaxed) > 0;
        if let (false, Some(waker)) = (already, self.waker.clone()) {
            let (cache, ready) = (self.source.cache(), self.many_ready.clone());
            bring(self.many_arriving.clone(), waker, move || {
                invented::many(&cache, |n| ready.store(n, Ordering::Relaxed))
            });
        }
        tx.wake_after(Duration::ZERO);
    }

    pub(crate) fn run_measure(&mut self, tx: &mut Tx) {
        if let Some(covers) = &self.covers {
            covers.clear();
        }
        self.measured_end = 0.0;
        self.screen = Screen::Measure(Measure::Running {
            since: None,
            down: None,
        });
        tx.scroll_to_y(MEASURED, 0.0);
        tx.wake_after(Duration::ZERO);
    }

    fn poll_measure(&mut self, now: f64, tx: &mut Tx) -> bool {
        if let Some(many) = take(&self.many_arriving) {
            self.many = Some(Rc::new(many));
        }
        let Screen::Measure(measure) = &mut self.screen else {
            return false;
        };
        match measure {
            Measure::Preparing { .. } if self.many.is_some() => {
                self.run_measure(tx);
                true
            }
            Measure::Preparing { ready } => {
                // How far it is, four times a second.
                tx.wake_after(Duration::from_millis(250));
                let before = std::mem::replace(ready, self.many_ready.load(Ordering::Relaxed));
                *ready != before
            }
            Measure::Running { since, down } => {
                tx.wake_after(Duration::ZERO);
                let distance = self.measured_end;
                if distance == 0.0 {
                    return false;
                }
                let Some(start) = *since else {
                    *since = Some(now);
                    self.recorder.borrow_mut().start();
                    return false;
                };
                let gone = (now - start) as f32 * measure::SPEED;
                if gone < distance {
                    let y = if down.is_none() {
                        gone
                    } else {
                        distance - gone
                    };
                    tx.scroll_to_y(MEASURED, y);
                    return false;
                }
                let pass = self.recorder.borrow_mut().stop();
                if down.is_none() && pass.is_some() {
                    (*since, *down) = (None, pass);
                    return false;
                }
                *measure = Measure::Done {
                    down: *down,
                    up: pass,
                };
                true
            }
            Measure::Done { .. } => false,
        }
    }
}

fn take(from: &Arriving) -> Option<Library> {
    let arrived = from.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    // Without its drawings (a full disk) the invented library is empty, and says so.
    Some(arrived.unwrap_or_else(|error| {
        eprintln!("the invented games were not drawn: {error}");
        Library::default()
    }))
}

fn bring(
    into: Arriving,
    waker: Waker,
    work: impl FnOnce() -> std::io::Result<Library> + Send + 'static,
) {
    std::thread::spawn(move || {
        let library = work();
        *into.lock().unwrap_or_else(|e| e.into_inner()) = Some(library);
        waker();
    });
}
