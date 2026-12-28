//! The home screen's state: what is open, where the lists are, and what goes on by itself.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cartouche_core::layout::Button;
use cartouche_input::Store;
use cartouche_library::Error;
use rune::{
    Key, KeyEvent, LiveRegion, NetworkStatus, PhysicalInput, ScrollPos, TextEdit, Tx, Waker,
};

use crate::add::{ADDRESS_FIELD, Add};
use crate::brush::{Brush, Grid, Sheet};
use crate::controls::Controls;
use crate::curtain::{Curtain, Door};
use crate::games::Games;
use crate::invented;
use crate::layout::{GRID_FROM, Layout, Place};
use crate::library::{Game, Library, Place as Kept};
use crate::looks::{Looks, Subject};
use crate::measure::{self, Pass, Recorder};
use crate::pages::{self, Window};
use crate::palette::Palette;
use crate::passage::Passage;
use crate::play::{self, Machine, Mode, Play, Start, Then};
use crate::press::Presses;
use crate::saves::Saves;
use crate::sharing::Share;
use crate::strings;
use crate::theme::motion;
use crate::update::{Step, Updates};

/// The scrolling lists, by their name on the screen.
pub(crate) const HOME: &str = "home";
pub(crate) const PAGES: &str = "pages";
pub(crate) const RESULTS: &str = "results";
pub(crate) const MEASURED: &str = "measured";
pub(crate) const CLOSE_ALL: &str = "close-search";
pub(crate) const SEARCH_FIELD: &str = "search-field";

/// What names a page: see [`State::page_stopped`].
pub(crate) fn page_key(page: usize) -> String {
    format!("page-{page}")
}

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
    pub(crate) looks: Option<Rc<Looks>>,
    pub(crate) screen: Screen,
    /// From the home to a game, or back: only what is drawn of it.
    pub(crate) passage: Option<Passage>,
    /// From one screen to another: likewise.
    pub(crate) curtain: Option<Curtain>,
    /// Whether there may be one: the graphics card can draw it, and the system does not ask for
    /// less motion. As the view last heard it.
    pub(crate) has_curtains: Cell<bool>,
    /// The window of the home when a game was last started from it, with the system's bars.
    pub(crate) left_home: Option<Window>,
    /// The button in pixels the keyboard or the gamepad is on, by its key.
    pub(crate) focused: Option<String>,
    pub(crate) presses: Presses,
    /// What is drawn on every screen but a game.
    pub(crate) sheet: Sheet,
    /// The system asks for less motion. As the view last heard it.
    pub(crate) is_still: Cell<bool>,

    /// The window the view last used, for what is built after it.
    pub(crate) window: Cell<Option<Window>>,
    /// The layout the view last used. The view only has `&State`.
    pub(crate) layout: Cell<Option<Layout>>,
    /// The game shown, by its rank, while there are few of them.
    page: usize,
    /// How wide the pages were the last time one was shown.
    pages: f32,
    placed: Placed,
    placed_results: Placed,

    pub(crate) query: TextEdit,
    pub(crate) found: Rc<Vec<usize>>,
    searched: String,

    /// Of the player's server, as they type it.
    pub(crate) address: TextEdit,
    /// Files are held over the window.
    pub(crate) is_dropping: bool,

    pub(crate) notice: Option<Cow<'static, str>>,
    notice_until: f64,
    /// None where nothing is said of a newer version: in a local build.
    pub(crate) updates: Option<Updates>,

    /// How many times in a row the name of a game was pressed, and when it last was.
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
struct Placed {
    place: Place,
    layout: Option<Layout>,
    /// The list is being put at `place`: what it says next is not the player's scroll, and may
    /// be short of it when the list ends before.
    putting: bool,
}

impl Placed {
    /// The list moved, or its window changed. The place follows the player's scroll, and the
    /// list goes back to the place after a rotation. `head`: what is above the grid.
    fn scrolled(&mut self, layout: Layout, head: f32, y: f32, put: impl FnOnce(f32)) {
        if self.layout.is_some_and(|before| before != layout) {
            self.layout = Some(layout);
            self.putting = true;
            put(self.place.y(layout.grid, head));
        } else {
            self.layout = Some(layout);
            if !std::mem::take(&mut self.putting) {
                self.place = Place::at(y, layout.grid, head);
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
            looks: None,
            screen: Screen::Home,
            passage: None,
            curtain: None,
            has_curtains: Cell::new(false),
            left_home: None,
            focused: None,
            presses: Presses::default(),
            sheet: Sheet::default(),
            is_still: Cell::new(false),
            window: Cell::new(None),
            layout: Cell::new(None),
            page: 0,
            pages: 0.0,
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

    /// Returns whether it starts.
    pub(crate) fn start_game(&mut self, start: Start, tx: &mut Tx) -> bool {
        if self.machine.is_none() || self.waker.is_none() {
            return false;
        }
        // One game at a time: the one before ends first.
        self.passage = None;
        self.screen = Screen::Home;
        // Before the game looks for its emulator, which an update may just have moved.
        if !self.tell_updates(true) {
            self.say(strings::UPDATE_FIRST, tx);
            return false;
        }
        let moved = self.updates.as_ref().and_then(Updates::emulators);
        if let (Some(machine), Some(cores)) = (&mut self.machine, moved) {
            machine.folders.cores = cores;
        }
        let (Some(machine), Some(waker)) = (&self.machine, &self.waker) else {
            return false;
        };
        let mut play = Play::new(start, machine, waker.clone(), self.recorder.clone());
        play.set_gamepad(self.controls.pads.any());
        self.screen = Screen::Play(Box::new(play));
        tx.set_keep_awake(true);
        tx.focus_when_shown(play::view::PLAY, false);
        true
    }

    /// A new version is never installed over a game being played. Returns whether one may start.
    fn tell_updates(&self, playing: bool) -> bool {
        let updates = self.updates.as_ref();
        updates.is_none_or(|updates| updates.set_playing(playing))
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
        self.start_leaving(tx);
        let runs = self.plays();
        tx.set_keep_awake(runs);
        if self.is_covered() {
            return;
        }
        if let Screen::Play(play) = &self.screen
            && matches!(play.mode, Mode::Placing)
        {
            tx.focus_when_shown(play.chosen_placement(), self.controls.by_pad);
            return;
        }
        // The keyboard goes where it is of use.
        let key = if runs {
            play::view::PLAY
        } else if matches!(&self.screen, Screen::Play(play) if matches!(play.mode, Mode::AskingReset))
        {
            // A second press by mistake changes nothing.
            play::menu::CANCEL_RESET
        } else if matches!(&self.screen, Screen::Play(play) if play.stopped().is_some()) {
            play::view::BACK_TO_GAMES
        } else if matches!(&self.screen, Screen::Play(play) if matches!(play.mode, Mode::Offered(_)))
        {
            play::view::TAKE
        } else if matches!(&self.screen, Screen::Play(play) if matches!(play.mode, Mode::Looking)) {
            play::view::WITHOUT
        } else if let Screen::Play(play) = &self.screen {
            play.back_on
        } else {
            play::menu::RESUME
        };
        tx.focus_when_shown(key, self.controls.by_pad && !runs);
    }

    pub(crate) fn close_game(&mut self, tx: &mut Tx) {
        if let Screen::Play(play) = &self.screen {
            let failed = play.save_failed();
            self.was_played();
            self.saves = None;
            if failed {
                // There is no picture of a moment that was not kept.
                self.passage = None;
            }
            self.keep_left(tx);
            self.end_game(tx);
            // The game just left is the last one played.
            self.page = 0;
            tx.scroll_to_instant(PAGES, 0.0, 0.0);
            tx.scroll_to_y(HOME, 0.0);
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

    /// The program ends: the game's save, and that it was played, must be on the disk before.
    pub(crate) fn quit(&mut self, _: &mut Tx) {
        if matches!(self.screen, Screen::Play(_)) {
            self.was_played();
            self.screen = Screen::Home;
        }
        // A game left just before may still be on its way to the disk.
        if let Some(games) = &self.games {
            games.played_is_written();
        }
    }

    /// The game of the library that is played was, until now: the home resumes the last one.
    fn was_played(&self) {
        if let (Screen::Play(play), Some(games), Some(key)) =
            (&self.screen, &self.games, self.played_key)
            && play.has_started()
        {
            games.was_played(key);
        }
    }

    /// The app left the screen, or came back to it.
    pub(crate) fn seen(&mut self, seen: bool, tx: &mut Tx) {
        if let (true, Some(updates)) = (seen, &self.updates) {
            updates.came_back();
        }
        match &self.games {
            Some(games) if seen => games.is_back(),
            // The program may be killed from now on.
            _ => self.was_played(),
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
        self.looks = Some(Rc::new(Looks::new(waker.clone())));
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
        if matches!(self.screen, Screen::Add(_) | Screen::Play(_)) || self.unreadable().is_some() {
            return true;
        }
        if let Some(saves) = &self.saves {
            return saves.is_settled();
        }
        self.library.is_some() && self.looks.as_ref().is_some_and(|looks| looks.is_settled())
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
        changed |= self.poll_presses(now, tx);
        self.keep_page(tx);
        if self.focused.is_some() && self.focused.as_deref() != tx.focused() {
            // It left the screen with the focus.
            self.focused = None;
            changed = true;
        }
        // What the games become waits for the end of the one being played: nothing builds the view
        // meanwhile.
        if !matches!(self.screen, Screen::Play(_)) {
            changed |= self.poll_games(tx);
            changed |= self.poll_add(tx);
            changed |= self.poll_looks(now, tx);
        } else if self.passage.is_some() || self.saves.is_some() || self.shows_a_page() {
            // The home is still seen, or the game is over which a page is.
            changed |= self.poll_looks(now, tx);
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
        if let (Screen::Play(play), Some(waker)) = (&mut self.screen, &self.waker) {
            changed |= play.look_at_offer(waker);
        }
        changed |= self.poll_passage(now, tx);
        changed |= self.poll_curtain(now, tx);
        changed |= self.poll_saves(tx);
        changed | self.poll_measure(now, tx)
    }

    fn poll_looks(&self, now: f64, tx: &mut Tx) -> bool {
        let Some(looks) = &self.looks else {
            return false;
        };
        let progress = looks.advance(now);
        if progress.hurry {
            tx.wake_after(Duration::ZERO);
        }
        progress.arrived
    }

    fn poll_games(&mut self, tx: &mut Tx) -> bool {
        let Some(games) = self.games.clone() else {
            return false;
        };
        let mut changed = games.take_changed();
        if let Some(library) = games.take_library() {
            self.turn_library(library, tx);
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
                let palette = self.palette_of(game);
                let share = self.share_of(key);
                let is_from_home = matches!(self.screen, Screen::Home) && !self.is_covered();
                let is_shown = self
                    .shown()
                    .is_some_and(|shown| (shown.key, &shown.title) == (key, &game.title));
                self.open_game(file.clone(), share, tx);
                self.played_key = key;
                if let Screen::Play(play) = &mut self.screen {
                    play.set_title(&game.title);
                    play.set_palette(palette);
                }
                if is_from_home {
                    self.wait_for_game(game, is_shown, tx);
                }
            }
            // An invented game.
            _ => self.say(strings::NO_PLAY_YET, tx),
        }
    }

    pub(crate) fn window(&self) -> Option<Window> {
        self.window.get()
    }

    /// What every screen but a game draws with.
    pub(crate) fn brush(&self, palette: Palette) -> Brush<'_> {
        let layout = self.window.get().map(|window| window.layout);
        let (window, scale) = layout.map_or(((1.0, 1.0), 1.0), |all| (all.window, all.scale));
        Brush {
            grid: Grid::new(window, scale),
            palette,
            sheet: &self.sheet,
            focused: self.focused.as_deref(),
            presses: &self.presses,
        }
    }

    fn shows_a_page(&self) -> bool {
        matches!(&self.screen, Screen::Play(play) if play.shows_a_page())
    }

    /// How the game that is played looks.
    pub(crate) fn played_subject(&self, play: &Play) -> Subject {
        let games = self.library.as_ref().map(|library| library.games());
        let mut games = games.unwrap_or_default().iter();
        let is_it = |game: &&Game| self.played_key.is_some() && game.key == self.played_key;
        let known = games.find(is_it).map(Subject::of);
        known.unwrap_or_else(|| Subject::named(play.title()))
    }

    /// The colours a game is shown with.
    pub(crate) fn palette_of(&self, game: &Game) -> Palette {
        let subject = Subject::of(game);
        let known = self
            .looks
            .as_ref()
            .and_then(|looks| looks.palette(&subject));
        known.unwrap_or_else(|| subject.first_palette())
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

    /// A key that nothing on the screen took.
    pub(crate) fn key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if self.is_covered() || !matches!(self.screen, Screen::Home) {
            return false;
        }
        match &key.key {
            Key::Command('f') => self.open_search(tx),
            Key::Enter if tx.focused().is_none() => {
                if let Some(game) = self.shown().cloned() {
                    self.press_game(&game, tx);
                }
            }
            Key::Text(text) => match text.to_lowercase().as_str() {
                "/" => self.open_search(tx),
                "s" => self.open_saves_shown(tx),
                "g" => self.open_all(tx),
                "+" | "=" => self.open_add(tx),
                "k" => self.open_keys(tx),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// Before anything on the screen: the arrows, which are also a gamepad's directions, go from
    /// game to game, and along the buttons of the one that is shown.
    pub(crate) fn key_first(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        // A field keeps the arrows for its words, and a gamepad could not leave it.
        if tx.focused() == Some(ADDRESS_FIELD) {
            match key.key {
                Key::Up => tx.focus("back", true),
                Key::Down => tx.focus_next_in("add-screen", true),
                _ => return false,
            }
            return true;
        }
        // Nor the search field: what is under it could not be reached.
        if tx.focused() == Some(SEARCH_FIELD) {
            match key.key {
                Key::Up => tx.focus(CLOSE_ALL, true),
                Key::Down => tx.focus_next_in("search-screen", true),
                _ => return false,
            }
            return true;
        }
        let shows_pages = matches!(self.screen, Screen::Home) && !self.is_covered();
        if !shows_pages || self.has_grid() || self.shown().is_none() {
            return false;
        }
        let page = page_key(self.page);
        // The line at the top is above the first button of every page.
        let at_top = tx.focus_within(pages::BAND);
        match key.key {
            Key::Left => self.turn_page(-1, tx),
            Key::Right => self.turn_page(1, tx),
            Key::Up if at_top || tx.focused() == Some("resume") => {
                tx.focus_previous_in(pages::BAND, true);
            }
            Key::Up => tx.focus_previous_in(page, true),
            Key::Down if at_top && !self.is_last_of_band(tx) => {
                tx.focus_next_in(pages::BAND, true);
            }
            Key::Down => tx.focus_next_in(page, true),
            _ => return false,
        }
        true
    }

    /// Whether nothing is under the button of the line at the top that has the focus.
    fn is_last_of_band(&self, tx: &Tx) -> bool {
        let step = self.updates.as_ref().map(Updates::step);
        let has_update = matches!(
            step,
            Some(Step::Offered(_) | Step::Ready(_) | Step::Failed(_))
        );
        !has_update || tx.focused() == Some(pages::INSTALL)
    }

    /// A button of a gamepad, by what it is on the console. Returns whether the home took it.
    pub(crate) fn home_button(&mut self, button: Button, tx: &mut Tx) -> bool {
        if self.is_covered() || !matches!(self.screen, Screen::Home) || self.shown().is_none() {
            return false;
        }
        match button {
            Button::X => self.open_saves_shown(tx),
            Button::Y => self.open_all(tx),
            Button::L if !self.has_grid() => self.turn_page(-1, tx),
            Button::R if !self.has_grid() => self.turn_page(1, tx),
            _ => return false,
        }
        true
    }

    /// Enough games for a grid under the last one.
    pub(crate) fn has_grid(&self) -> bool {
        let games = self.library.as_ref().map(|library| library.games().len());
        games.unwrap_or_default() >= GRID_FROM
    }

    /// The rank of the game that is shown large.
    pub(crate) fn page(&self) -> usize {
        if self.has_grid() { 0 } else { self.page }
    }

    /// Nothing of the game shown large is scrolled away.
    pub(crate) fn is_home_at_top(&self) -> bool {
        !self.has_grid() || matches!(self.placed.place, Place::Head(y) if y <= 0.0)
    }

    fn shown(&self) -> Option<&Game> {
        self.library.as_ref()?.games().get(self.page())
    }

    fn open_saves_shown(&mut self, tx: &mut Tx) {
        if let Some(game) = self.shown().cloned() {
            self.open_saves_of(&game, tx);
        }
    }

    /// The game `by` further, if there is one.
    pub(crate) fn turn_page(&mut self, by: isize, tx: &mut Tx) {
        let count = self
            .library
            .as_ref()
            .map_or(0, |library| library.games().len());
        let Some(page) = self
            .page
            .checked_add_signed(by)
            .filter(|page| *page < count)
        else {
            return;
        };
        self.page = page;
        tx.scroll_to(PAGES, page as f32 * self.pages, 0.0);
        if tx.focused().is_some() || self.controls.by_pad {
            tx.focus_when_shown("resume", tx.by_keys() || self.controls.by_pad);
        }
    }

    /// The pages stopped on this one, after a swipe.
    pub(crate) fn page_stopped(&mut self, key: Option<&str>) {
        let page = key.and_then(|key| key.strip_prefix("page-")?.parse().ok());
        if let Some(page) = page {
            self.page = page;
        }
    }

    /// The window changed: the same game stays.
    fn keep_page(&mut self, tx: &mut Tx) {
        let Some(layout) = self.layout.get() else {
            return;
        };
        if self.pages != layout.window.0 {
            self.pages = layout.window.0;
            tx.scroll_to_instant(PAGES, self.page as f32 * self.pages, 0.0);
        }
    }

    /// Other games, or in another order: the one that is shown stays, unless it is the last one
    /// played, whose place is the first.
    fn turn_library(&mut self, library: Library, tx: &mut Tx) {
        let shown = self.shown().map(|game| (game.key, game.title.clone()));
        let page = if self.page == 0 {
            0
        } else {
            let is_it = |game: &Game| Some((game.key, game.title.clone())) == shown;
            library.games().iter().position(is_it).unwrap_or(0)
        };
        self.library = Some(Rc::new(library));
        if page != self.page {
            self.page = page;
            tx.scroll_to_instant(PAGES, page as f32 * self.pages, 0.0);
        }
        if matches!(self.screen, Screen::Search) {
            self.search();
        }
    }

    /// The games, with the keyboard in the field.
    pub(crate) fn open_search(&mut self, tx: &mut Tx) {
        self.show_all(tx);
        tx.focus_when_shown(SEARCH_FIELD, false);
    }

    /// The games, without a phone's keyboard over them.
    pub(crate) fn open_all(&mut self, tx: &mut Tx) {
        self.show_all(tx);
        tx.focus_when_shown(CLOSE_ALL, tx.by_keys() || self.controls.by_pad);
    }

    fn show_all(&mut self, tx: &mut Tx) {
        // One that is still going away comes back as it was.
        if !self.is_leaving(&Screen::Search) {
            self.query = TextEdit::new("");
            self.searched.clear();
            self.placed_results = Placed::default();
            self.search();
        }
        self.notice = None;
        self.open_curtain(Screen::Search, self.door_to_all(), tx);
    }

    /// The button of the home that opens all the games, in the colours of the game beside it.
    fn door_to_all(&self) -> Door {
        let key = if self.has_grid() {
            "search"
        } else {
            "all-games"
        };
        Door {
            key: key.into(),
            palette: self
                .shown()
                .map_or_else(Palette::house, |game| self.palette_of(game)),
        }
    }

    fn search(&mut self) {
        if let Some(library) = &self.library {
            self.found = Rc::new(library.search(&self.searched));
        }
    }

    pub(crate) fn close(&mut self, tx: &mut Tx) {
        self.recorder.borrow_mut().stop();
        if matches!(self.screen, Screen::Search) {
            self.close_curtain(Screen::Home, self.door_to_all(), tx);
        } else {
            self.screen = Screen::Home;
        }
        if self.controls.by_pad {
            // Its next press does something.
            tx.focus_when_shown("resume", true);
        }
    }

    pub(crate) fn home_scrolled(&mut self, at: ScrollPos, tx: &mut Tx) {
        tx.live_only();
        if let Some(layout) = self.layout.get() {
            let put = |y| tx.scroll_to_y(HOME, y);
            self.placed.scrolled(layout, layout.head, at.offset[1], put);
        }
    }

    pub(crate) fn results_scrolled(&mut self, at: ScrollPos, tx: &mut Tx) {
        tx.live_only();
        if let Some(layout) = self.layout.get() {
            let put = |y| tx.scroll_to_y(RESULTS, y);
            self.placed_results.scrolled(layout, 0.0, at.offset[1], put);
        }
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
        if let Some(looks) = &self.looks {
            looks.clear();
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
