//! The page of a game: its last picture, its logo, one button, and its latest saves.
//!
//! Nothing here loads a save: a press on one opens the screen of the saves on it, which asks and
//! keeps where the player is before anything moves. The page only looks at them, on a thread that
//! lets them go at once: the saves of a game are open in one place at a time.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::SystemTime;

use cartouche_core::layout::Rect;
use cartouche_core::{Entry, EntryId, Listed};
use cartouche_emu::Picture;
use cartouche_library::Key;
use rune::{
    El, Key as Typed, KeyEvent, Pixels, ScrollPos, ScrollSpec, Tx, Waker, col, el, row, text,
};

use crate::brush::{Brush, Button, lit, pressable};
use crate::card::{Cut, FRAME, FRAME_UNDER, Kind};
use crate::curtain::Door;
use crate::games::Games;
use crate::home::{RESULTS, Screen, State};
use crate::layout::Shape;
use crate::library::{Game, Place};
use crate::logo::{self, Drawing, Logo};
use crate::looks::{Subject, Wanted};
use crate::mosaic::{self, Said};
use crate::pages::Window;
use crate::palette::Palette;
use crate::passage::{HomeSeen, Passage};
use crate::play::open_folder;
use crate::press::Pose;
use crate::saves::list::{Rows, moment};
use crate::sprites::{BASE, Mark};
use crate::stage::{Stage, Subjects};
use crate::strings;
use crate::theme::{colour, size};

/// What scrolls, by its name on the screen, and the buttons of the page.
pub(crate) const PAGE: &str = "game-page";
pub(crate) const MAIN: &str = "game-main";
pub(crate) const BACK: &str = "game-back";
pub(crate) const ALL_SAVES: &str = "game-all-saves";

pub(crate) fn save_key(id: &EntryId) -> String {
    format!("game-save-{id}")
}

/// The most saves that are shown, each with its picture: the others are behind "All saves".
const MOST: usize = 5;

pub(crate) struct GamePage {
    /// As the library last had it.
    pub game: Game,
    /// It was opened from all the games, and not from the home.
    is_from_all: bool,
    saves: Option<Latest>,
    reader: Option<Receiver<Told>>,
    /// What the saves were last read for: when it changes there may be others.
    read_for: Option<Version>,
    /// What opened the screen of the saves.
    opener: String,
    /// How far it is scrolled.
    y: f32,
    /// In front of its line.
    pub logo: Logo,
}

/// Where the game is, when it was left, and how many times its saves were shared since the launch.
type Version = (Option<PathBuf>, Option<SystemTime>, u64);

#[derive(Default)]
struct Latest {
    /// The newest first.
    entries: Vec<Entry>,
    /// Of all there are. `None`: they could not be read, and their own screen says why.
    count: Option<usize>,
    pictures: HashMap<EntryId, Pixels>,
}

enum Told {
    List(Vec<Entry>, Option<usize>),
    Picture(EntryId, Picture),
}

impl GamePage {
    fn new(game: Game, is_from_all: bool) -> GamePage {
        GamePage {
            game,
            is_from_all,
            saves: None,
            reader: None,
            read_for: None,
            opener: ALL_SAVES.into(),
            y: 0.0,
            logo: Logo::new(Drawing::Small),
        }
    }

    pub(crate) fn is_from_all(&self) -> bool {
        self.is_from_all
    }

    pub(crate) fn is_at_top(&self) -> bool {
        self.y <= 0.0
    }

    pub(crate) fn is_settled(&self) -> bool {
        self.reader.is_none()
    }

    /// Something else needs the saves: they are read again after it.
    pub(crate) fn lets_go(&mut self) {
        (self.reader, self.read_for) = (None, None);
    }

    /// Returns what the keyboard goes back to.
    pub(crate) fn back_from_saves(&mut self) -> String {
        // Some may have been imported.
        self.lets_go();
        self.opener.clone()
    }

    /// Takes what was read. Returns whether the view changed.
    fn hears(&mut self) -> bool {
        let mut changed = false;
        while let Some(reader) = &self.reader {
            match reader.try_recv() {
                Ok(Told::List(entries, count)) => {
                    let mut pictures = self.saves.take().unwrap_or_default().pictures;
                    pictures.retain(|id, _| entries.iter().any(|entry| entry.id == *id));
                    self.saves = Some(Latest {
                        entries,
                        count,
                        pictures,
                    });
                }
                Ok(Told::Picture(id, picture)) => {
                    let pixels = Pixels::from_rgba(picture.width, picture.height, picture.rgba);
                    if let Some(saves) = &mut self.saves {
                        saves.pictures.insert(id, pixels);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => self.reader = None,
            }
            changed = true;
        }
        changed
    }
}

/// Reads the latest saves of a game, and lets them go. It stops as soon as nobody listens.
fn read(games: &Games, key: &Key, outbox: &Sender<Told>, waker: &Waker) {
    let tell = |told| {
        let is_heard = outbox.send(told).is_ok();
        waker();
        is_heard
    };
    let folder = games.saves_of(key);
    // Looking at a game that was never opened makes no folder for it.
    let Some((system, folder)) = folder.filter(|(_, folder)| folder.is_dir()) else {
        tell(Told::List(Vec::new(), Some(0)));
        return;
    };
    let Ok((_, timeline)) = open_folder(&folder, system) else {
        tell(Told::List(Vec::new(), None));
        return;
    };
    let rows = Rows::read(&timeline, false).all;
    let count = rows.len();
    let entries = rows.into_iter().filter_map(|row| match row.listed {
        Listed::Entry(entry) => Some(entry),
        Listed::Unreadable { .. } => None,
    });
    let entries: Vec<_> = entries.take(MOST).collect();
    let ids: Vec<_> = entries.iter().map(|entry| entry.id.clone()).collect();
    if !tell(Told::List(entries, Some(count))) {
        return;
    }
    for id in ids {
        // Of a DS game, the top screen.
        let screens = timeline.picture(&id).unwrap_or_default();
        if let Some(picture) = screens.into_iter().next()
            && !tell(Told::Picture(id, picture))
        {
            return;
        }
    }
}

impl State {
    /// A press on the card of a game, on the home or among all the games: opens its page.
    pub(crate) fn open_card(&mut self, game: &Game, tx: &mut Tx) {
        let page = GamePage::new(game.clone(), matches!(self.screen, Screen::Search));
        let is_other = |curtain: &crate::curtain::Curtain| match curtain.left() {
            Screen::Game(left) => !left.game.is(game),
            _ => false,
        };
        if self.curtain.as_ref().is_some_and(is_other) {
            // The page that is still going away is not the one that comes.
            self.curtain = None;
        }
        self.notice = None;
        let (door, _) = self.door_of(&page);
        self.open_curtain(Screen::Game(Box::new(page)), door, tx);
        tx.focus_when_shown(MAIN, tx.by_keys() || self.controls.by_pad);
        tx.wake_after(std::time::Duration::ZERO);
    }

    /// Back to where the page was opened from, on the card of the game.
    pub(crate) fn close_page(&mut self, tx: &mut Tx) {
        let Screen::Game(page) = &self.screen else {
            return;
        };
        let is_from_all = page.is_from_all;
        let to = if is_from_all {
            Screen::Search
        } else {
            Screen::Home
        };
        let (door, on) = self.door_of(page);
        self.notice = None;
        self.close_curtain(to, door, tx);
        let is_seen = tx.by_keys() || self.controls.by_pad;
        if is_from_all {
            tx.focus_when_shown_in(RESULTS, on, is_seen);
        } else {
            tx.focus_when_shown(on, is_seen);
        }
    }

    /// The card the page comes out of, and what takes the keyboard there.
    fn door_of(&self, page: &GamePage) -> (Door, String) {
        let (key, on) = if page.is_from_all {
            let games = self.library.as_ref().map(|library| library.games());
            let rank = games.and_then(|games| games.iter().position(|one| one.is(&page.game)));
            let name = page.game.name_in_list(rank.unwrap_or_default());
            (format!("{RESULTS}/grid/{name}"), name)
        } else {
            mosaic::door_to(self, &page.game)
        };
        let palette = self.palette_of(&page.game);
        (Door { key, palette }, on)
    }

    /// All the saves of the game, or one of them, open: that screen asks what to do with it.
    pub(crate) fn open_page_saves(&mut self, at: Option<EntryId>, tx: &mut Tx) {
        let Screen::Game(page) = &mut self.screen else {
            return;
        };
        let game = page.game.clone();
        page.opener = at.as_ref().map_or_else(|| ALL_SAVES.into(), save_key);
        page.lets_go();
        match at {
            Some(id) => self.open_saves_at(&game, id, tx),
            None => self.open_saves_of(&game, tx),
        }
    }

    /// A key that nothing on the page took.
    pub(crate) fn page_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let Screen::Game(page) = &self.screen else {
            return false;
        };
        match &key.key {
            Typed::Enter if tx.focused().is_none() => {
                let game = page.game.clone();
                self.press_game(&game, tx);
            }
            Typed::Text(text) if text.to_lowercase() == "s" => self.open_page_saves(None, tx),
            _ => return false,
        }
        true
    }

    fn page_scrolled(&mut self, at: ScrollPos, tx: &mut Tx) {
        tx.live_only();
        if let Screen::Game(page) = &mut self.screen {
            page.y = at.offset[1];
        }
    }

    /// Called at each image; returns whether the view changed.
    pub(crate) fn poll_page(&mut self, tx: &mut Tx) -> bool {
        let Screen::Game(page) = &self.screen else {
            return false;
        };
        let library = self.library.clone();
        let games = library.as_ref().map(|library| library.games());
        let known = games.and_then(|games| games.iter().find(|one| one.is(&page.game)));
        let Some(known) = known else {
            // The player signed out, or it was taken away.
            self.close_page(tx);
            return true;
        };
        let has_moved =
            known.place != page.game.place || known.last_played != page.game.last_played;
        let file = match &known.place {
            Place::OnDevice(file) => file.clone(),
            Place::Elsewhere { .. } => None,
        };
        let ended = self.share_of(known.key).map_or(0, |share| share.ended());
        let version = (file, known.last_played, ended);
        let start = (self.games.clone().zip(known.key)).zip(self.waker.clone());
        // Their own screen has them open.
        let is_free = self.saves.is_none();
        let Screen::Game(page) = &mut self.screen else {
            return false;
        };
        page.game = known.clone();
        let mut changed = has_moved;
        if is_free && page.read_for.as_ref() != Some(&version) {
            let is_here = version.0.is_some();
            page.read_for = Some(version);
            page.reader = None;
            if let (true, Some(((games, key), waker))) = (is_here, start) {
                let (outbox, inbox) = mpsc::channel();
                page.reader = Some(inbox);
                std::thread::spawn(move || {
                    read(&games, &key, &outbox, &waker);
                    drop(outbox);
                    waker();
                });
            } else {
                changed |= page.saves.take().is_some();
            }
        }
        changed | page.hears()
    }
}

/// Where everything is on the page. In points, from the top of the page.
struct Places {
    /// The picture, its frame and the logo, drawn together, from the top left of both.
    cut: Cut,
    at: (f32, f32),
    back: (f32, f32),
    /// The console, and when it was played.
    line: Rect,
    main: Rect,
    /// Over the saves, where there is room for it.
    title: Option<(f32, f32)>,
    /// Where the saves start, or the words that say there are none.
    saves: (f32, f32),
    /// Of the picture of a save, how many are on a line, and what is between two.
    tile: (f32, f32),
    columns: usize,
    gap: f32,
    /// How many saves there is room for, beside "All saves".
    most: usize,
}

/// As high as a way back is.
const HEAD: f32 = size::TOUCH;

/// From the picture of a save to its words, with what it stands on.
const CAPTION: f32 = 12.0;

impl Places {
    fn new(brush: &Brush, page: &GamePage, window: &Window) -> Places {
        let (width, height) = window.layout.window;
        let [top, right, bottom, left] = window.safe;
        let grid = brush.grid;
        let dot = grid.dot;
        let line = 16.0 * dot;
        let shape = window.layout.shape;
        // Of a game that was never played, no save is expected: it has the room of theirs.
        let is_new = page.game.last_played.is_none();
        let console = page.game.console;
        // The picture, then the logo.
        let (picture, sign, column);
        let (back, main_high, title_gap);
        match shape {
            Shape::Portrait => {
                let margin = 14.0;
                let (x, wide) = (left + margin, width - left - right - 2.0 * margin);
                let part = match height {
                    height if height < 720.0 => 0.5,
                    _ if is_new => 0.75,
                    _ => 0.68,
                };
                let lower = if is_new {
                    (height - 690.0).max(0.0) * 0.5
                } else {
                    0.0
                };
                back = (x, top + 10.0);
                let y = back.1 + HEAD + 10.0 + lower;
                let high = wide * part;
                let sign_high = 106.0;
                picture = Rect::new(x, y, wide, high);
                let sign_y = y + high - sign_high * 0.42;
                sign = Rect::new(x + wide * 0.1, sign_y, wide * 0.8, sign_high);
                column = Rect::new(x, sign_y + sign_high + 8.0, wide, 0.0);
                (main_high, title_gap) = (56.0, 14.0);
            }
            Shape::Landscape => {
                let is_small = width < 700.0;
                let margin = if is_small { 14.0 } else { 28.0 };
                let beside = |covered: f32| (covered + 10.0).max(margin);
                let x = beside(left);
                let whole = width - x - beside(right);
                let y = top + 12.0;
                let high = height - y - bottom.max(10.0) - 10.0;
                let wide = (whole * if is_small { 0.42 } else { 0.47 }).min(high * 4.0 / 3.0);
                picture = Rect::new(x, y, wide, high);
                let cx = x + wide + if is_small { 14.0 } else { 24.0 };
                let cw = x + whole - cx;
                back = (cx, top + 9.0);
                let sign_high = 78.0;
                sign = Rect::new(cx, back.1 + HEAD + 6.0, cw * 0.8, sign_high);
                column = Rect::new(cx, sign.y + sign_high + 4.0, cw, 0.0);
                (main_high, title_gap) = (48.0, 10.0);
            }
            Shape::Wide => {
                let margin = 40.0;
                let (x, whole) = (left + margin, width - left - right - 2.0 * margin);
                back = (x, top + 20.0);
                let y = back.1 + HEAD + 18.0;
                // Under it there is a line of saves.
                let high = (height - y - 256.0).min(width * 0.375).max(160.0);
                let wide = high * 4.0 / 3.0;
                picture = Rect::new(x, y, wide, high);
                let cx = x + wide + 48.0;
                let cw = x + whole - cx;
                (main_high, title_gap) = (64.0, 26.0);
                let under = 14.0 + 17.0 * dot + 18.0 + main_high;
                let sign_high = (height * 0.27).min(high - under).max(48.0);
                let sign_y = y + (high - sign_high - under) / 2.0;
                sign = Rect::new(cx, sign_y, cw.min(520.0), sign_high);
                column = Rect::new(cx, sign_y + sign_high + 14.0, cw, 0.0);
            }
        }
        let is_centred = shape == Shape::Portrait;
        let kind = Kind::Page {
            console,
            is_centred,
        };
        let (cut, at) = cut(brush, kind, picture, sign);
        let line_place = Rect::new(column.x, grid.snap(column.y), column.width, 17.0 * dot);
        let main_wide = if shape == Shape::Wide {
            column.width.min(460.0)
        } else {
            column.width
        };
        let after = if shape == Shape::Landscape { 7.0 } else { 12.0 };
        let main = Rect::new(
            grid.snap(column.x),
            grid.snap(line_place.y + line_place.height + after),
            grid.dots(main_wide),
            grid.dots(main_high),
        );
        let under_main = main.y + main.height + title_gap;
        let is_wide = shape == Shape::Wide;
        let (x, y, wide) = if is_wide {
            let y = picture.y + picture.height + FRAME_UNDER as f32 * dot + 16.0;
            (picture.x, y, width - picture.x - right - 40.0)
        } else {
            (column.x, under_main, column.width)
        };
        let has_title = shape != Shape::Landscape || is_new;
        let title = has_title.then(|| (grid.snap(x), grid.snap(y)));
        let saves_y = grid.snap(if has_title { y + line + 6.0 } else { y });
        // The time and the day of a save, under its picture.
        let caption = 2.0 * line + CAPTION;
        let (columns, gap) = match shape {
            Shape::Portrait => (3, 12.0),
            Shape::Landscape => (3, 10.0),
            Shape::Wide => (6, 14.0),
        };
        let tile = (wide - gap * (columns - 1) as f32) / columns as f32;
        let free = height - saves_y - caption - bottom.max(10.0);
        let (tile, tile_high) = match shape {
            Shape::Portrait => (tile, tile * 0.75),
            Shape::Landscape => (tile, (tile * 0.75).min(free).max(44.0)),
            Shape::Wide => {
                let tile = tile.min(free * 4.0 / 3.0).max(96.0);
                (tile, tile * 0.75)
            }
        };
        Places {
            cut,
            at,
            back: (grid.snap(back.0), grid.snap(back.1)),
            line: line_place,
            main,
            title,
            saves: (grid.snap(x), saves_y),
            tile: (grid.dots(tile), grid.dots(tile_high)),
            columns,
            gap,
            most: match shape {
                Shape::Portrait if height < 720.0 => 2,
                Shape::Portrait | Shape::Wide => MOST,
                Shape::Landscape => 2,
            },
        }
    }

    /// Where the picture of a save is, by its rank, and the height of all of one.
    fn tile_at(&self, rank: usize, line: f32) -> ((f32, f32), f32) {
        let (wide, high) = self.tile;
        let (across, down) = (rank % self.columns, rank / self.columns);
        let whole = high + CAPTION + 2.0 * line;
        let at = (
            self.saves.0 + across as f32 * (wide + self.gap),
            self.saves.1 + down as f32 * (whole + 12.0),
        );
        (at, whole)
    }
}

/// The picture with its frame and the logo in one drawing, on whole squares, and where that is.
fn cut(brush: &Brush, kind: Kind, picture: Rect, sign: Rect) -> (Cut, (f32, f32)) {
    let grid = brush.grid;
    let dot = grid.dot;
    let frame = FRAME as f32 * dot;
    let x = grid.snap((picture.x - frame).min(sign.x).max(0.0));
    let y = grid.snap((picture.y - frame).min(sign.y).max(0.0));
    let dots = |points: f32| (points / dot).round().max(0.0) as u16;
    let place = |of: Rect| {
        [
            dots(of.x - x),
            dots(of.y - y),
            dots(of.width).max(24),
            dots(of.height).max(18),
        ]
    };
    let (mut picture, sign) = (place(picture), place(sign));
    let frame = FRAME as u16;
    picture[0] = picture[0].max(frame);
    picture[1] = picture[1].max(frame);
    let cut = Cut {
        kind,
        width: (picture[0] + picture[2] + frame).max(sign[0] + sign[2]),
        height: (picture[1] + picture[3] + FRAME_UNDER as u16).max(sign[1] + sign[3]),
        picture,
        sign,
        foot: 0,
        is_named_below: false,
        dot: (dot * grid.scale).round() as u16,
    };
    (cut, (x, y))
}

fn places(s: &State, page: &GamePage, window: &Window) -> Places {
    Places::new(&s.brush(Palette::house()), page, window)
}

/// How the game is asked for on its page.
pub(crate) fn wanted(s: &State, page: &GamePage, window: &Window) -> Wanted {
    mosaic::wanted(&page.game, places(s, page, window).cut)
}

/// Where a picture of this size is on the page, as long as nothing scrolled.
pub(crate) fn picture_place(
    s: &State,
    page: &GamePage,
    window: &Window,
    size: (usize, usize),
) -> [f32; 4] {
    let places = places(s, page, window);
    let [x, y, width, height] = places
        .cut
        .picture_at(size)
        .map(|side| side as f32 / window.layout.scale);
    [places.at.0 + x, places.at.1 + y, width, height]
}

/// The middle of the picture of the page.
pub(crate) fn middle(s: &State, window: &Window) -> Option<(f32, f32)> {
    let page = s.page()?;
    let places = places(s, page, window);
    let dot = s.brush(Palette::house()).grid.dot;
    let [x, y, width, height] = places.cut.picture.map(|dots| f32::from(dots) * dot);
    Some((
        places.at.0 + x + width / 2.0,
        places.at.1 + y + height / 2.0 - page.y,
    ))
}

pub(crate) fn page(s: &State, page: &GamePage, window: &Window, now: SystemTime) -> El {
    let (width, height) = window.layout.window;
    let game = &page.game;
    let places = places(s, page, window);
    let (look, palette) = mosaic::look(s, game, places.cut);
    let brush = s.brush(palette);
    let dot = brush.grid.dot;
    let is_bare = s.passage.as_ref().map(Passage::home_seen) == Some(HomeSeen::Words);
    let mut said = Said::of(game, now);
    let starting = s.passage.as_ref().and_then(Passage::starting);
    if matches!(starting, Some((true, _))) {
        said.lines = vec![strings::STARTING.into()];
    }
    let art = el()
        .key("game-look")
        .role("img")
        .label(said.whole(game))
        .absolute(places.at.0, places.at.1)
        .size(
            f32::from(places.cut.width) * dot,
            f32::from(places.cut.height) * dot,
        )
        .children(mosaic::drawn(
            &brush,
            game,
            places.cut,
            look.as_ref(),
            is_bare,
        ));
    // Its state, on a line with the console.
    let room = places.line.width - 60.0 * dot;
    let line = said.line(&brush, room);
    let needs = rune::text::measure(line, &[], brush.words(), None).0;
    let mut state = row()
        .key("game-state")
        .absolute(places.line.x, places.line.y)
        .size(places.line.width, places.line.height)
        .gap(6.0 * dot)
        .items_center()
        .inert()
        .child(mosaic::console(&brush, game.console))
        .child(
            row()
                .items_center()
                .children(logo::before_line(&brush, &page.logo, needs, room))
                .child(
                    text(line)
                        .key("game-line")
                        .font(brush.words())
                        .color(colour::words()),
                ),
        );
    if window.is_upright() {
        state = state.justify_center();
    }
    let main = places.main;
    let progress = said.percent.map(|percent| {
        let y = main.y - 4.0 * dot;
        mosaic::bar(&brush, percent, Rect::new(main.x, y, main.width, 0.0))
    });
    let button = brush.button(
        mosaic::main_button(s, MAIN, game, &said),
        (main.width, main.height),
        (main.x, main.y),
    );
    let back = Button {
        label: Some(strings::BACK_TO_GAMES.into()),
        ..Button::new(BACK, Mark::Back, strings::GAMES, State::close_page)
    };
    let size = (brush.needs(&back), brush.grid.dots(HEAD));
    let back = brush.button(back, size, places.back);
    let (saves, end) = saves(s, page, &places, &Stage { window, brush });
    let art_end = places.at.1 + f32::from(places.cut.height) * dot;
    let end = end.max(main.y + main.height).max(art_end);
    let long = height.max(end + window.safe[2].max(8.0) + 2.0);
    let content = el()
        .key("game-content")
        .w_full()
        .h(long)
        .child(back.absolute(places.back.0, places.back.1))
        .child(art)
        .child(state)
        .children(progress)
        .child(button.absolute(main.x, main.y))
        .children(saves);
    el().key("game-screen")
        .absolute(0.0, 0.0)
        .size(width, height)
        .fill(colour::rgb(Palette::house().ground))
        // Android's back is Escape too.
        .on_escape(|s: &mut State, tx: &mut Tx| s.close_page(tx))
        .child(brush.slate((width, height)))
        .child(
            col()
                .key(PAGE)
                .absolute(0.0, 0.0)
                .size(width, height)
                .scroll(ScrollSpec::default())
                .on_scroll_offset_state(|s: &mut State, at: ScrollPos, tx: &mut Tx| {
                    s.page_scrolled(at, tx);
                })
                .child(content),
        )
}

/// The latest saves and the way to all of them, or why there is none, and where that ends.
fn saves(s: &State, page: &GamePage, places: &Places, stage: &Stage) -> (Vec<El>, f32) {
    let brush = &stage.brush;
    let line = brush.words().line_height;
    let (x, y) = places.saves;
    let words = |key: &'static str, words: &'static str, ink, (x, y): (f32, f32)| {
        text(words)
            .key(key)
            .absolute(x, y)
            .font(brush.words())
            .color(ink)
    };
    let none = match &page.saves {
        // What the server has of one that is not here is not known.
        _ if matches!(page.game.place, Place::Elsewhere { .. }) => return (Vec::new(), 0.0),
        Some(saves) => saves.count == Some(0),
        None => page.game.last_played.is_none(),
    };
    if none {
        let (width, _) = stage.window.layout.window;
        let wide = (width - x - stage.window.safe[1] - 14.0).min(560.0);
        // On a phone on its side the saves have no title.
        let title = places.title.unwrap_or((x, y));
        let y = title.1 + line + 4.0;
        let why = strings::SAVES_WILL_BE_HERE;
        let high = rune::text::measure(why, &[], brush.words(), Some(wide)).1;
        let why = words("game-no-save-why", why, colour::words_dim(), (x, y))
            .w(wide)
            .wrap();
        let title = words(
            "game-no-save",
            strings::NO_SAVES_TITLE,
            colour::words(),
            title,
        );
        return (vec![title, why], y + high);
    }
    let title = places
        .title
        .map(|at| words("game-saves", strings::SAVES, colour::words(), at));
    let mut all: Vec<El> = title.into_iter().collect();
    let Some(saves) = &page.saves else {
        // The time to read them.
        return (all, y);
    };
    let shown = saves.entries.iter().take(places.most);
    let count = shown.len();
    for (rank, entry) in shown.enumerate() {
        let (at, high) = places.tile_at(rank, line);
        let tile = save(s, page, saves, entry, places.tile, stage);
        all.push(tile.absolute(at.0, at.1).size(places.tile.0, high));
    }
    let ((x, y), high) = places.tile_at(count, line);
    let button = Button {
        label: Some(strings::all_saves(saves.count)),
        colours: Some(brush.palette.card.second),
        ..Button::new(
            ALL_SAVES,
            Mark::Saves,
            saves
                .count
                .map_or_else(String::new, |count| count.to_string()),
            |s, tx| s.open_page_saves(None, tx),
        )
    };
    let size = (places.tile.0, places.tile.1 + BASE as f32 * brush.grid.dot);
    all.push(brush.button(button, size, (x, y)).absolute(x, y));
    let under = y + places.tile.1 + CAPTION;
    all.push(
        words(
            "game-all-name",
            strings::ALL_SAVES,
            colour::words(),
            (x, under),
        )
        .inert()
        .a11y_hidden(),
    );
    (all, y + high)
}

/// The picture of a save, and when it was made.
fn save(
    s: &State,
    page: &GamePage,
    saves: &Latest,
    entry: &Entry,
    (width, height): (f32, f32),
    stage: &Stage,
) -> El {
    let brush = &stage.brush;
    let dot = brush.grid.dot;
    let key = save_key(&entry.id);
    let pose = brush.pose_of(&key);
    let lower = pose.lower() as f32 * dot;
    let (day, time) = moment(entry.time);
    let kind = strings::entry_kind(entry);
    let label = strings::entry_line(&time, &day, kind);
    // As in the list of the saves: without a picture, the game says at least which one it is.
    let of = match saves.pictures.get(&entry.id) {
        Some(pixels) => Subjects::Moment(pixels.clone()),
        None => Subjects::Game(Subject::of(&page.game).without_picture()),
    };
    let count = |side: f32| (side / dot).round() as usize;
    let stand = (count(width), count(height) + BASE);
    let words = |words: String, ink| text(words).font(brush.words()).color(ink).truncate();
    let inside = Rect::new(0.0, 0.0, width, height);
    let face = el()
        .absolute(0.0, lower)
        .size(width, height)
        .inert()
        .fill(colour::rgb(brush.palette.card.tones[1]))
        .child(stage.picture(s, &of, inside, &[]))
        .child(
            el().absolute(0.0, 0.0)
                .size(width, height)
                .border(2.0 * dot, colour::rgb(brush.palette.card.line)),
        );
    let under = height + CAPTION;
    let what = lit(el().key(key.clone()), key.clone())
        .role("button")
        .label(label)
        .child(brush.stand(stand, brush.palette.card.base, pose))
        .child(face)
        .child(
            col()
                .absolute(0.0, under)
                .w(width)
                .inert()
                .child(words(time, colour::words()))
                .child(words(strings::short_day(&day), colour::words_dim())),
        );
    // Over the ones around it: its ring needs the room.
    let what = if pose == Pose::Focus {
        what.paint_order(1)
    } else {
        what
    };
    let id = entry.id.clone();
    let press = move |s: &mut State, tx: &mut Tx| s.open_page_saves(Some(id.clone()), tx);
    pressable(what, key, std::rc::Rc::new(press))
}

#[cfg(test)]
mod tests;
