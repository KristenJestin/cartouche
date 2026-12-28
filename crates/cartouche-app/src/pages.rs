//! The home and its grid, drawn in pixels: one game at a time in its own colours, or the last one
//! above the others.

use std::rc::Rc;
use std::time::SystemTime;

use cartouche_core::layout::Button;
use cartouche_input::{Action, Of};
use cartouche_library::{Error, Key};
use rune::{
    Align, Color, El, FocusGroupAxis, Icon, ImageFilter, OverscrollBehavior, PixelsWrap, ScrollPos,
    ScrollSnapAlign, ScrollSnapStop, ScrollSnapType, ScrollSpec, TextDecoration, Tx, col, el, icon,
    row, text, text_input,
};

use crate::controls::CHANGE_KEYS;
use crate::games::Server;
use crate::home::{CLOSE_ALL, HOME, PAGES, RESULTS, SEARCH_FIELD, State, page_key};
use crate::layout::{Layout, Shape};
use crate::library::{Game, Library, Place};
use crate::looks::{Look, Looks, Subject, Wanted};
use crate::palette::Palette;
use crate::passage::{HomeSeen, Passage};
use crate::pixel::Frame;
use crate::saves;
use crate::strings;
use crate::theme::{colour, icon as icons, motion, size, type_};
use crate::update::{Check, Step, Updates, Version, Way};

/// What is said at the top of the home, and the button of its last line.
pub(crate) const BAND: &str = "band-lines";
pub(crate) const INSTALL: &str = "update-install";

/// What the parts of the screen need to know of the window.
#[derive(Clone, Copy)]
pub(crate) struct Window {
    pub layout: Layout,
    /// What the system covers.
    pub safe: [f32; 4],
    /// Free under the end of a list.
    pub bottom: f32,
}

impl Window {
    /// A whole number of the screen's pixels.
    pub(crate) fn whole(&self, points: f32) -> f32 {
        (points * self.layout.scale).round() / self.layout.scale
    }

    pub(crate) fn is_wide(&self) -> bool {
        self.layout.shape == Shape::Wide
    }

    /// Whether this is what `other` was but for the system's bars, which come and go around a game:
    /// Android may keep the window out of the camera's strip while they are there. A phone that is
    /// turned, or a window that is resized, is another one.
    pub(crate) fn is_same_screen(&self, other: &Window) -> bool {
        let (one, two) = (self.layout.window, other.layout.window);
        let covered = |sides: fn([f32; 4]) -> f32| sides(self.safe).max(sides(other.safe)) + 0.01;
        self.layout.scale == other.layout.scale
            && (one.0 > one.1) == (two.0 > two.1)
            && (one.0 - two.0).abs() <= covered(|[_, right, _, left]| left + right)
            && (one.1 - two.1).abs() <= covered(|[top, _, bottom, _]| top + bottom)
    }

    /// Where the top left of this one is in `other`, on the same screen.
    pub(crate) fn within(&self, other: &Window) -> (f32, f32) {
        // What the window gained on a side, the system now covers there.
        let gained = |before: f32, after: f32, more: f32| {
            (after - before).clamp(more.min(0.0), more.max(0.0))
        };
        let (one, two) = (self.layout.window, other.layout.window);
        (
            gained(self.safe[3], other.safe[3], two.0 - one.0),
            gained(self.safe[0], other.safe[0], two.1 - one.1),
        )
    }

    /// From the left of the window to the words.
    pub(crate) fn left(&self) -> f32 {
        self.safe[3]
            + match self.layout.shape {
                Shape::Portrait => 22.0,
                Shape::Landscape => 36.0,
                Shape::Wide => 72.0,
            }
    }

    /// From the buttons to the bottom of the window.
    pub(crate) fn under(&self) -> f32 {
        let least = match self.layout.shape {
            Shape::Portrait => 28.0,
            Shape::Landscape => 26.0,
            Shape::Wide => 64.0,
        };
        f32::max(least, self.safe[2] + 4.0)
    }
}

pub(crate) fn home(s: &State, window: &Window, now: SystemTime) -> El {
    let (width, height) = window.layout.window;
    let screen = el()
        .key("home-screen")
        .absolute(0.0, 0.0)
        .size(width, height)
        .fill(colour::rgb(Palette::house().ground));
    if let Some(why) = s.unreadable() {
        return screen.child(alone(s, window, &unreadable(&why)));
    }
    let Some(library) = &s.library else {
        // The time to read a list from the disk: nothing to say yet.
        return screen;
    };
    if library.games().is_empty() {
        let palette = Palette::house();
        return screen
            .child(alone(s, window, &EMPTY))
            .children(band(s, window, &palette, width));
    }
    let shown = s.page();
    let games = library.games();
    let subject = Subject::of(&games[shown]);
    let (frame, _) = head_or_page(s, &window.layout, games.len());
    // Its image and its ground are under all this while the game comes or goes.
    let screen = if is_bare(s, shown) {
        // Under the last game, the others keep theirs.
        let under = s.has_grid().then(|| {
            el().key("others-ground")
                .absolute(0.0, window.layout.head)
                .size(width, height - window.layout.head)
                .fill(colour::rgb(Palette::house().ground))
        });
        screen.fill(Color::TRANSPARENT).children(under)
    } else {
        screen
    };
    let look = look(s, subject.clone(), next(games, shown, s), frame);
    let palette = look.map_or_else(|| subject.first_palette(), |look| look.palette);
    let (list, over) = if s.has_grid() {
        (grid_home(s, library, window, now), width)
    } else {
        let peek = if shown + 1 < games.len() {
            window.layout.peek()
        } else {
            0.0
        };
        (pages(s, library, window, now), width - peek)
    };
    screen.child(list).children(band(s, window, &palette, over))
}

fn next(games: &[Game], rank: usize, s: &State) -> Option<Subject> {
    if s.has_grid() {
        return None;
    }
    games.get(rank + 1).map(Subject::of)
}

fn head_or_page(s: &State, layout: &Layout, count: usize) -> (Frame, f32) {
    if s.has_grid() {
        layout.head()
    } else {
        (layout.page(s.page() + 1 < count), layout.cell())
    }
}

/// How the game that is shown large is asked for.
pub(crate) fn shown_look(s: &State, layout: &Layout) -> Option<Wanted> {
    let games = s.library.as_ref()?.games();
    let game = games.get(s.page())?;
    Some(Wanted {
        game: Subject::of(game),
        next: next(games, s.page(), s),
        frame: head_or_page(s, layout, games.len()).0,
    })
}

/// Whether this is the game that comes or goes, without its image nor its ground.
fn is_bare(s: &State, rank: usize) -> bool {
    let seen = s.passage.as_ref().map(Passage::home_seen);
    rank == s.page() && seen == Some(HomeSeen::Words)
}

fn look(s: &State, game: Subject, next: Option<Subject>, frame: Frame) -> Option<Look> {
    s.looks.as_ref()?.get(&Wanted { game, next, frame })
}

/// The image of a game over what holds it, `unit` points to a unit: its pixels are whole ones of
/// the screen.
fn image(look: &Look, frame: Frame, unit: f32) -> El {
    let (width, height) = (
        f32::from(frame.width) * unit,
        f32::from(frame.height) * unit,
    );
    el().key("look")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .pixels_wrap(
            look.image.pixels(),
            [0.0, 0.0, width, height],
            PixelsWrap::Extend,
        )
        .image_filter(ImageFilter::Nearest)
        .transition(motion::fade())
}

/// One page per game, side by side.
fn pages(s: &State, library: &Rc<Library>, window: &Window, now: SystemTime) -> El {
    let (width, height) = window.layout.window;
    let games = library.games();
    let page = |(rank, game): (usize, &Game)| {
        let frame = window.layout.page(rank + 1 < games.len());
        let look = look(s, Subject::of(game), next(games, rank, s), frame);
        page(
            s,
            (rank, game),
            games.get(rank + 1),
            look,
            frame,
            window,
            now,
        )
        .scroll_snap_align(ScrollSnapAlign::Start)
        // One swipe, one game.
        .scroll_snap_stop(ScrollSnapStop::Always)
    };
    row()
        .key(PAGES)
        .absolute(0.0, 0.0)
        .size(width, height)
        .scroll_x()
        .scroll_snap_type(ScrollSnapType::x_mandatory())
        .overscroll_behavior_x(OverscrollBehavior::None)
        .on_scroll_snap(|s: &mut State, key| s.page_stopped(key))
        .child(row().h(height).children(games.iter().enumerate().map(page)))
}

fn page(
    s: &State,
    (rank, game): (usize, &Game),
    next: Option<&Game>,
    look: Option<Look>,
    frame: Frame,
    window: &Window,
    now: SystemTime,
) -> El {
    let (width, height) = window.layout.window;
    let palette = look
        .as_ref()
        .map_or_else(|| Subject::of(game).first_palette(), |look| look.palette);
    let peek = if next.is_some() {
        window.layout.peek()
    } else {
        0.0
    };
    let is_bare = is_bare(s, rank);
    let cell = window.layout.cell();
    let mut page = el().key(page_key(rank)).size(width, height).children(
        look.as_ref()
            .map(|look| image(look, frame, cell).hidden(is_bare)),
    );
    if !is_bare {
        page = page.fill(colour::rgb(palette.ground));
    } else if let (Some(look), true) = (&look, peek > 0.0) {
        // What shows of the next game goes with the words.
        let whole = [f32::from(frame.width), f32::from(frame.height)].map(|units| units * cell);
        page = page.child(
            el().key("next-look")
                .absolute(width - peek, 0.0)
                .size(peek, height)
                .pixels_wrap(
                    look.image.pixels(),
                    [peek - width, 0.0, whole[0], whole[1]],
                    PixelsWrap::Extend,
                )
                .image_filter(ImageFilter::Nearest),
        );
    }
    if let Some(next) = next {
        // A finger needs more than what shows of it.
        let zone = peek.max(44.0);
        let mut beside = el()
            .key("beside")
            .absolute(width - zone, 0.0)
            .size(zone, height)
            .role("button")
            .label(format!("{}, {}", strings::NEXT_GAME, next.title))
            .on_press(|s: &mut State, tx: &mut Tx| s.turn_page(1, tx));
        if window.is_wide() {
            let place = match next.place {
                Place::Elsewhere { .. } => Some(strings::ON_YOUR_SERVER),
                Place::OnDevice(_) => None,
            };
            let inside = peek - window.layout.cell() - 2.0 * 24.0;
            beside = beside.child(
                col()
                    .pin(None, None, Some(24.0), Some(84.0))
                    .w(inside)
                    .items_end()
                    .child(
                        name(&next.title, inside, &[(31.0, 3), (25.0, 4)], window)
                            .align(Align::End),
                    )
                    .children(place.map(|place| {
                        text(place)
                            .mt(8.0)
                            .font(type_::LINE_SMALL)
                            .color(colour::words_dim())
                    })),
            );
        }
        page = page.child(beside);
    }
    let words = words(s, Some(rank), game, &palette, peek, window, now);
    page.child(words)
}

/// The name of a game, when it was played, and what can be done. `rank`: of its page, if it is not
/// above a grid.
fn words(
    s: &State,
    rank: Option<usize>,
    game: &Game,
    palette: &Palette,
    peek: f32,
    window: &Window,
    now: SystemTime,
) -> El {
    let (width, height) = window.layout.window;
    let left = window.left();
    let right = if peek > 0.0 { peek } else { window.safe[1] };
    let room = width - left - right - 22.0;
    let is_shown = rank.is_none_or(|rank| rank == s.page());
    // Each page has the same buttons: the names are those of the one that is shown.
    let key = |name: &str| match rank {
        Some(rank) if !is_shown => format!("{name}-{rank}"),
        _ => name.to_owned(),
    };
    let is_head = rank.is_none();
    // How large a computer's window is, next to the one of the mock-up.
    let large = (width / 1900.0).min(height / 1030.0).clamp(0.6, 1.4);
    let of = |size: f32| (size * large).round();
    let (title, line, gaps) = match (window.layout.shape, is_head) {
        (Shape::Portrait, false) => (
            name(
                &game.title,
                room,
                &[(62.0, 2), (56.0, 2), (50.0, 3), (44.0, 3), (37.0, 4)],
                window,
            ),
            type_::LINE,
            (10.0, 18.0),
        ),
        (Shape::Landscape, false) => (
            name(
                &game.title,
                (width * 0.35).min(room),
                &[(56.0, 2), (50.0, 2), (44.0, 2), (37.0, 3), (31.0, 4)],
                window,
            ),
            type_::LINE,
            (8.0, 14.0),
        ),
        (Shape::Wide, false) => (
            name(
                &game.title,
                (width * 0.33).min(room),
                &[
                    (of(150.0), 2),
                    (of(131.0), 2),
                    (of(112.0), 2),
                    (of(93.0), 3),
                    (of(75.0), 4),
                ],
                window,
            ),
            type_::LINE_WIDE,
            (of(26.0), of(30.0)),
        ),
        (Shape::Wide, true) => (
            name(
                &game.title,
                (width * 0.24).min(room),
                &[(of(93.0), 2), (of(75.0), 2), (of(56.0), 3)],
                window,
            ),
            type_::LINE,
            (of(16.0), of(20.0)),
        ),
        (_, true) => (
            name(
                &game.title,
                room,
                &[(37.0, 1), (31.0, 1), (25.0, 2)],
                window,
            ),
            type_::LINE_SMALL,
            (0.0, 14.0),
        ),
    };
    let title = title
        .key(key("title"))
        // Pressed five times in a row, it opens the hidden measure.
        .on_press(|s: &mut State, tx: &mut Tx| s.name_pressed(tx));
    let mut state = state_of(game, now);
    let passage = s.passage.as_ref();
    let is_starting = is_shown && passage.is_some_and(|p| matches!(p.starting(), Some((true, _))));
    if is_starting {
        state.line = strings::STARTING.into();
    }
    // On a phone the line of a game above a grid says how many are under it, unless there is
    // something to say of this one.
    let others = s.library.as_ref().map_or(0, |all| all.games().len()) - 1;
    let says_others = is_head && window.layout.shape == Shape::Portrait;
    let mut block = col().key(key("words")).items_start().child(title);
    if !says_others || is_starting || !matches!(game.place, Place::OnDevice(_)) {
        block = block.child(
            text(&state.line)
                .key(key("line"))
                .mt(gaps.0)
                .max_w(room)
                .font(line)
                .color(colour::words_dim())
                .wrap(),
        );
    }
    if let Some(percent) = state.percent {
        let room = room.min(320.0);
        block = block.child(steps(percent, room, palette, window).mt(10.0));
    }
    block = block.child(
        buttons(
            s, &key, game, &state, palette, is_shown, is_head, room, window,
        )
        .mt(gaps.1),
    );
    if window.layout.shape == Shape::Portrait {
        block = block.child(if is_head {
            row()
                .w(room)
                .h(44.0)
                .items_center()
                .justify_between()
                .child(
                    text(strings::others(others))
                        .key("others")
                        .font(type_::LINE_SMALL)
                        .color(colour::words_dim()),
                )
                .child(
                    row()
                        .mr(-11.0)
                        .child(
                            flat(palette, CHANGE_KEYS, strings::CHANGE_KEYS, &icons::KEYS)
                                .on_press(|s: &mut State, tx: &mut Tx| s.open_keys(tx)),
                        )
                        .child(
                            flat(palette, "add", strings::ADD_GAME, &icons::ADD)
                                .on_press(|s: &mut State, tx: &mut Tx| s.open_add(tx)),
                        ),
                )
        } else {
            let link = |name: &str, label, words, drawing| {
                link(&key(name), label, words, drawing).focusable(is_shown)
            };
            row()
                .h(48.0)
                .mt(8.0)
                .gap(24.0)
                .child(
                    link(
                        "all-games",
                        strings::ALL_GAMES,
                        strings::ALL_GAMES,
                        &icons::GRID,
                    )
                    .on_press(|s: &mut State, tx: &mut Tx| s.open_all(tx)),
                )
                .child(
                    link("add", strings::ADD_GAME, strings::ADD, &icons::ADD)
                        .on_press(|s: &mut State, tx: &mut Tx| s.open_add(tx)),
                )
                .child(
                    link(
                        CHANGE_KEYS,
                        strings::CHANGE_KEYS,
                        strings::KEYS_CELL,
                        &icons::KEYS,
                    )
                    .on_press(|s: &mut State, tx: &mut Tx| s.open_keys(tx)),
                )
        });
    }
    let under = match (is_head, window.layout.shape) {
        (false, _) => window.under(),
        (true, Shape::Portrait) => 4.0,
        (true, Shape::Landscape) => 18.0,
        (true, Shape::Wide) => 36.0,
    };
    block.pin(Some(left), None, None, Some(under))
}

/// The buttons of a game. The keys are written beside them on a computer.
#[allow(clippy::too_many_arguments)]
fn buttons(
    s: &State,
    key: &dyn Fn(&str) -> String,
    game: &Game,
    state: &Said,
    palette: &Palette,
    is_shown: bool,
    is_head: bool,
    room: f32,
    window: &Window,
) -> El {
    let (height, font, drawing) = match (window.layout.shape, is_head) {
        (Shape::Portrait, false) => (60.0, type_::MAIN, 24.0),
        (Shape::Wide, false) if window.layout.window.0 >= 1400.0 => (76.0, type_::MAIN_WIDE, 30.0),
        (Shape::Wide, _) => (60.0, type_::MAIN, 24.0),
        _ => (54.0, type_::MAIN_SMALL, 22.0),
    };
    let ink = colour::rgb(palette.ground);
    let pressed = game.clone();
    let is_pressed = is_shown && s.passage.as_ref().is_some_and(Passage::is_pressed);
    let (fill, down) = if is_pressed {
        (colour::words(), window.whole(2.0))
    } else {
        (colour::rgb(palette.ink), 0.0)
    };
    let mut main = edged(window, fill, colour::words())
        .key(key("resume"))
        .mt(down)
        .mb(-down)
        .role("button")
        .label(format!("{}, {}", state.action, game.title))
        .focusable(is_shown)
        .h(height)
        .px(22.0)
        .gap(12.0)
        .items_center()
        .on_press(move |s: &mut State, tx: &mut Tx| s.press_game(&pressed, tx))
        .child(icon(state.drawing, drawing).color(ink))
        .child(text(state.action).font(font).color(ink));
    main = match window.layout.shape {
        Shape::Portrait => main.grow(1.0),
        Shape::Landscape => main.min_w(196.0),
        Shape::Wide => main.px(if height > 60.0 { 34.0 } else { 26.0 }),
    };
    let square = |name: &str, label: &'static str, drawing: &'static Icon| {
        edged(
            window,
            colour::rgb(palette.mid),
            colour::rgb(palette.ink).alpha(0.3),
        )
        .key(key(name))
        .role("button")
        .label(label)
        .focusable(is_shown)
        .size(height, height)
        .center()
        .child(icon(drawing, 26.0).color(colour::words()))
    };
    let of = game.clone();
    let open_saves = move |s: &mut State, tx: &mut Tx| s.open_saves_of(&of, tx);
    if window.is_wide() {
        return hints(s, key, palette, is_shown, main, Box::new(open_saves), room);
    }
    let mut line =
        row().key(key("buttons")).gap(10.0).child(main).child(
            square(saves::SAVES, strings::EARLIER_SAVES, &icons::CLOCK).on_press(open_saves),
        );
    if is_head {
        line = line.child(
            square("search", strings::SEARCH, &icons::SEARCH)
                .on_press(|s: &mut State, tx: &mut Tx| s.open_search(tx)),
        );
    }
    if window.layout.shape == Shape::Portrait {
        return line.w(room);
    }
    if !is_head {
        line = line.child(
            square("all-games", strings::ALL_GAMES, &icons::GRID)
                .on_press(|s: &mut State, tx: &mut Tx| s.open_all(tx)),
        );
    }
    line.child(
        square("add", strings::ADD_GAME, &icons::ADD)
            .on_press(|s: &mut State, tx: &mut Tx| s.open_add(tx)),
    )
    .child(
        square(CHANGE_KEYS, strings::CHANGE_KEYS, &icons::KEYS)
            .on_press(|s: &mut State, tx: &mut Tx| s.open_keys(tx)),
    )
}

type Press = Box<dyn Fn(&mut State, &mut Tx)>;

/// What a computer's window has beside its one button: each thing to do with its key, that of the
/// gamepad when that is what is used. All can be pressed.
fn hints(
    s: &State,
    key: &dyn Fn(&str) -> String,
    palette: &Palette,
    is_shown: bool,
    main: El,
    open_saves: Press,
    room: f32,
) -> El {
    let on_pad = |button: Button| -> Option<String> {
        if !s.controls.by_pad {
            return None;
        }
        let of = Of::pad(s.controls.pads.in_hands()?);
        let action = Action::Button(button);
        let mut all = s.controls.store.keys(&of).all();
        let (_, keys) = all.find(|(each, _)| *each == action)?;
        Some(s.controls.key_name(&of, keys.first()?))
    };
    let cap = |words: String| {
        row()
            .min_w(30.0)
            .h(30.0)
            .px(8.0)
            .center()
            .fill(colour::key())
            .child(text(words).font(type_::KEY).color(colour::words()))
    };
    let hint =
        |name: &str, keyboard: &str, pad: Option<Button>, words: &'static str, press: Press| {
            let shown = match pad.and_then(on_pad) {
                Some(shown) => Some(shown),
                // No button of the gamepad does it: the focus goes there.
                None if s.controls.by_pad => None,
                None => Some(keyboard.to_owned()),
            };
            row()
                .key(key(name))
                .role("button")
                .label(words)
                .focusable(is_shown)
                .min_h(size::TOUCH)
                .gap(9.0)
                .items_center()
                .hover_group()
                .press_offset(0.0, 1.0)
                .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx))
                .children(shown.map(cap))
                .child(
                    text(words)
                        .font(type_::LINK)
                        .color(colour::rgb(palette.ink))
                        .group_color(colour::words()),
                )
        };
    let count = s
        .library
        .as_ref()
        .map_or(0, |library| library.games().len());
    let mut line = row()
        .key(key("buttons"))
        .max_w(room)
        .flex_wrap()
        .items_center()
        .gap(30.0)
        .child(main)
        .child(hint(
            saves::SAVES,
            "S",
            Some(Button::X),
            strings::SAVES,
            open_saves,
        ));
    if s.has_grid() {
        line = line.child(hint(
            "search",
            "/",
            None,
            strings::SEARCH,
            Box::new(|s, tx| s.open_search(tx)),
        ));
    } else {
        if s.page() > 0 {
            line = line.child(hint(
                "previous",
                "←",
                Some(Button::L),
                strings::PREVIOUS_GAME,
                Box::new(|s, tx| s.turn_page(-1, tx)),
            ));
        }
        if s.page() + 1 < count {
            line = line.child(hint(
                "next",
                "→",
                Some(Button::R),
                strings::NEXT_GAME,
                Box::new(|s, tx| s.turn_page(1, tx)),
            ));
        }
        line = line.child(hint(
            "all-games",
            "G",
            Some(Button::Y),
            strings::ALL_GAMES,
            Box::new(|s, tx| s.open_all(tx)),
        ));
    }
    line.child(hint(
        "add",
        "+",
        None,
        strings::ADD,
        Box::new(|s, tx| s.open_add(tx)),
    ))
    .child(hint(
        CHANGE_KEYS,
        "K",
        None,
        strings::KEYS_CELL,
        Box::new(|s, tx| s.open_keys(tx)),
    ))
}

/// What is said of a game, and what its main button does.
struct Said {
    line: String,
    action: &'static str,
    drawing: &'static Icon,
    /// Of it that came to the device.
    percent: Option<u64>,
}

fn state_of(game: &Game, now: SystemTime) -> Said {
    let (line, action, drawing, percent) = match game.place {
        Place::OnDevice(_) => match game.last_played {
            Some(at) => (
                saves::list::when_left(at, now),
                strings::CONTINUE,
                &icons::PLAY,
                None,
            ),
            None => (
                strings::NEVER_PLAYED.into(),
                strings::PLAY,
                &icons::PLAY,
                None,
            ),
        },
        Place::Elsewhere {
            done,
            total,
            downloading,
        } => {
            let percent = percent(done, total);
            if downloading {
                let line = strings::coming_down(percent);
                (line, strings::STOP, &icons::STOP, Some(percent))
            } else if done > 0 {
                let line = strings::partly_here(percent);
                (line, strings::GET_REST, &icons::GET, Some(percent))
            } else {
                let line = strings::not_here_yet(total);
                (line, strings::GET_GAME, &icons::GET, None)
            }
        }
    };
    Said {
        line,
        action,
        drawing,
        percent,
    }
}

fn percent(done: u64, total: u64) -> u64 {
    (done * 100).checked_div(total).unwrap_or_default().min(100)
}

/// How much of a game came, in steps of one pixel of the buttons' edges.
pub(crate) fn steps(percent: u64, width: f32, palette: &Palette, window: &Window) -> El {
    let step = window.whole(size::NOTCH);
    let steps = (width * percent as f32 / 100.0 / step).round();
    el().key("progress")
        .w(width)
        .h(2.0 * step)
        .fill(colour::rgb(palette.mid))
        .child(
            el().w(steps * step)
                .h(2.0 * step)
                .fill(colour::rgb(palette.ink)),
        )
}

/// The name of a game, as large as `sizes` allow in so many lines, which are made of about the same
/// length. The last size is taken whatever the name.
fn name(title: &str, width: f32, sizes: &[(f32, usize)], window: &Window) -> El {
    let scale = window.layout.scale;
    let lines = |size: f32, width: f32| {
        let font = type_::name(size, scale);
        let (_, height) = rune::text::measure(title, &[], font, Some(width));
        (height / font.line_height).round() as usize
    };
    let longest =
        |size: f32| rune::text::measure(title, &[], type_::name(size, scale), Some(0.0)).0;
    let suits =
        |(size, most): &&(f32, usize)| longest(*size) <= width && lines(*size, width) <= *most;
    let (size, most) = *sizes.iter().find(suits).unwrap_or(&sizes[sizes.len() - 1]);
    let count = lines(size, width);
    // As narrow as it goes without one more line.
    let (mut narrow, mut wide) = (longest(size).min(width), width);
    while count > 1 && wide - narrow > 2.0 {
        let middle = (narrow + wide) / 2.0;
        if lines(size, middle) > count {
            narrow = middle;
        } else {
            wide = middle;
        }
    }
    text(title)
        .w(wide.ceil())
        .font(type_::name(size, scale))
        .color(colour::words())
        .max_lines(most)
}

/// A box whose corners lack a pixel, larger than those of the screen.
pub(crate) fn edged(window: &Window, fill: Color, lit: Color) -> El {
    let notch = window.whole(size::NOTCH);
    let part = |key: &'static str, x: f32, y: f32| {
        el().key(key)
            .pin(Some(x), Some(y), Some(x), Some(y))
            .fill(fill)
            .group_fill(lit)
            .motion(motion::MOVE)
    };
    row()
        .hover_group()
        .press_offset(0.0, window.whole(2.0))
        .child(part("across", 0.0, notch))
        .child(part("down", notch, 0.0))
}

/// A drawing and a word that can be pressed, on the ground.
fn link(key: &str, label: &'static str, words: &'static str, drawing: &'static Icon) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label)
        .focusable(true)
        .h(48.0)
        .gap(9.0)
        .items_center()
        .press_offset(0.0, 1.0)
        .child(icon(drawing, 22.0).color(colour::words()))
        .child(text(words).font(type_::LINK).color(colour::words()))
}

/// A drawing alone, likewise.
fn flat(palette: &Palette, key: &'static str, name: &'static str, drawing: &'static Icon) -> El {
    el().key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .size(44.0, 44.0)
        .center()
        .hover_fill(colour::rgb(palette.mid))
        .press_offset(0.0, 1.0)
        .child(icon(drawing, 22.0).color(colour::words()))
}

/// The last game, and the others under it.
fn grid_home(s: &State, library: &Rc<Library>, window: &Window, now: SystemTime) -> El {
    let (width, height) = window.layout.window;
    let game = &library.games()[0];
    let subject = Subject::of(game);
    let (frame, unit) = window.layout.head();
    let look = look(s, subject.clone(), None, frame);
    let palette = look
        .as_ref()
        .map_or_else(|| subject.first_palette(), |look| look.palette);
    let is_bare = is_bare(s, 0);
    let head = el()
        .key("head")
        .size(width, window.layout.head)
        // Back from the grid by keys, the game is seen with its buttons.
        .on_focus_within_change(|_: &mut State, inside, tx: &mut Tx| {
            if inside && tx.focus_visible() {
                tx.scroll_to_y(HOME, 0.0);
            }
        })
        .fill(if is_bare {
            Color::TRANSPARENT
        } else {
            colour::rgb(palette.ground)
        })
        .children(
            look.as_ref()
                .map(|look| image(look, frame, unit).hidden(is_bare)),
        )
        .child(words(s, None, game, &palette, 0.0, window, now));
    let others = Rc::new((1..library.games().len()).collect());
    let content = col()
        .key("content")
        .w_full()
        .pb(window.bottom)
        .child(head)
        .child(grid(s, library, others, window))
        .children(s.updates.as_ref().map(|u| betas(u, window)));
    col()
        .key(HOME)
        .absolute(0.0, 0.0)
        .size(width, height)
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(|s: &mut State, at: ScrollPos, tx: &mut Tx| {
            s.home_scrolled(at, tx);
        })
        .child(content)
}

/// Every game of `shown`, line after line.
pub(crate) fn grid(s: &State, library: &Rc<Library>, shown: Rc<Vec<usize>>, window: &Window) -> El {
    let grid = window.layout.grid;
    let tiles = Tiles {
        library: library.clone(),
        looks: s.looks.clone(),
        layout: window.layout,
        starting: match s.passage.as_ref().and_then(Passage::starting) {
            Some((false, key)) => key,
            _ => None,
        },
    };
    let (named, games) = (library.clone(), shown.clone());
    col()
        .key("grid")
        .w_full()
        .pl(window.safe[3])
        .pr(window.safe[1])
        .gap(size::TILE_GAP)
        // Left and right go from game to game; up and down, which the group leaves to the root of
        // the view, to what is on that side.
        .focus_group()
        .focus_group_axis(FocusGroupAxis::Horizontal)
        .focus_group_wrap(false)
        .virtual_grid(
            shown.len(),
            (grid.width, grid.height),
            move |_: &State, i| named.games()[games[i]].name_in_list(games[i]).into(),
            move |_: &State, i| tiles.tile(shown[i]),
        )
        .virtual_grid_cols(grid.columns)
}

/// What draws a game of a grid, wherever it is.
struct Tiles {
    library: Rc<Library>,
    looks: Option<Rc<Looks>>,
    layout: Layout,
    /// The one that takes its time to start.
    starting: Option<Key>,
}

/// In a corner of a tile.
fn said(palette: &Palette, drawing: Option<&'static Icon>, words: String) -> El {
    row()
        .key("badge")
        .pin(None, Some(0.0), Some(0.0), None)
        .h(24.0)
        .px(7.0)
        .gap(5.0)
        .items_center()
        .fill(colour::rgb(palette.ground))
        .children(drawing.map(|drawing| icon(drawing, 14.0).color(colour::rgb(palette.ink))))
        .child(text(words).font(type_::SAID).color(colour::words()))
}

impl Tiles {
    fn tile(&self, index: usize) -> El {
        let game = &self.library.games()[index];
        let (width, height) = (self.layout.grid.width, self.layout.grid.height);
        let (frame, unit) = self.layout.tile();
        let subject = Subject::of(game);
        let wanted = Wanted {
            game: subject.clone(),
            next: None,
            frame,
        };
        let look = self.looks.as_ref().and_then(|looks| looks.get(&wanted));
        let palette = look
            .as_ref()
            .map_or_else(|| subject.first_palette(), |look| look.palette);
        let mut label = game.title.clone();
        let mut badge = None;
        if let Place::Elsewhere {
            done,
            total,
            downloading,
        } = game.place
        {
            let percent = percent(done, total);
            let state = if done > 0 || downloading {
                strings::percent(percent)
            } else {
                strings::megabytes(total)
            };
            label = if downloading {
                strings::downloading(&game.title, &state)
            } else {
                strings::not_here(&game.title, &state)
            };
            let drawing = if downloading {
                &icons::STOP
            } else {
                &icons::GET
            };
            badge = Some(said(&palette, Some(drawing), state));
        }
        if self.starting.is_some_and(|key| Some(key) == game.key) {
            label = format!("{}, {}", game.title, strings::STARTING);
            badge = Some(said(&palette, None, strings::STARTING.into()));
        }
        let library = self.library.clone();
        el().size(width, height)
            .role("button")
            .label(label)
            .focusable(true)
            // Inside: beside it are the others.
            .focus_ring(4.0, -4.0, colour::words())
            .fill(colour::rgb(palette.ground))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.press_game(&library.games()[index], tx);
            })
            .children(look.as_ref().map(|look| image(look, frame, unit)))
            .children(badge)
            .child(
                text(&game.title)
                    .key("name")
                    .pin(Some(8.0), None, Some(4.0), Some(7.0))
                    .font(type_::name(19.0, self.layout.scale))
                    .color(colour::words())
                    .max_lines(3),
            )
    }
}

/// Every game, and the field that finds one.
pub(crate) fn all(s: &State, window: &Window) -> El {
    let palette = Palette::house();
    let (width, height) = window.layout.window;
    let [top, right, _, left] = window.safe;
    let edge = if window.is_wide() { 28.0 } else { 8.0 };
    let bar = row()
        .key("bar")
        .w_full()
        .pt(top + 6.0)
        .pl(left + edge)
        .pr(right + edge)
        .items_center()
        .child(
            flat(&palette, CLOSE_ALL, strings::BACK, &icons::BACK)
                .on_press(|s: &mut State, tx: &mut Tx| s.close(tx)),
        )
        .child(
            text(strings::ALL_GAMES)
                .key("all-title")
                .ml(8.0)
                .grow(1.0)
                .font(rune::tok::TextStyle {
                    line_height: 44.0,
                    ..type_::name(37.0, window.layout.scale)
                })
                .color(colour::words()),
        )
        .child(
            flat(&palette, CHANGE_KEYS, strings::CHANGE_KEYS, &icons::KEYS)
                .on_press(|s: &mut State, tx: &mut Tx| s.open_keys(tx)),
        )
        .child(
            flat(&palette, "add", strings::ADD_GAME, &icons::ADD)
                .on_press(|s: &mut State, tx: &mut Tx| s.open_add(tx)),
        );
    let mid = colour::rgb(palette.mid);
    let field = edged(window, mid, mid)
        .press_offset(0.0, 0.0)
        .w((width - left - right - 32.0).min(560.0))
        .h(52.0)
        .ml(left + if window.is_wide() { 36.0 } else { 16.0 })
        .mt(8.0)
        .mb(16.0)
        .px(14.0)
        .gap(10.0)
        .items_center()
        .child(icon(&icons::SEARCH, 22.0).color(colour::words()))
        .child(
            text_input(&s.query, type_::LINE)
                .key(SEARCH_FIELD)
                .label(strings::SEARCH)
                .grow(1.0)
                .color(colour::words())
                .placeholder(strings::SEARCH_HINT, colour::words_dim())
                .on_edit(|s: &mut State| &mut s.query)
                // The results are already there: Return only puts the keyboard away.
                .on_submit(|_: &mut State, tx: &mut Tx| tx.blur()),
        );
    let screen = col()
        .key("search-screen")
        .absolute(0.0, 0.0)
        .size(width, height)
        .fill(colour::rgb(palette.ground))
        .transition(motion::fade())
        // Android's back is Escape too.
        .on_escape(|s: &mut State, tx: &mut Tx| s.close(tx))
        .child(bar)
        .child(field)
        // Here, and not at the end of the list, where nobody finds it on a phone.
        .children(s.updates.as_ref().map(|u| {
            let indent = if window.is_wide() { 36.0 } else { 16.0 };
            about_updates(u, width - left - right - 2.0 * indent)
                .ml(left + indent)
                .mb(12.0)
        }));
    let Some(library) = &s.library else {
        return screen;
    };
    if s.found.is_empty() {
        let words = match s.query.text.trim() {
            "" => strings::EMPTY_TITLE.into(),
            query => strings::no_match(query),
        };
        return screen.child(
            text(words)
                .key("no-match")
                .ml(left + if window.is_wide() { 36.0 } else { 16.0 })
                .font(type_::LINE)
                .color(colour::words_dim())
                .transition(motion::fade()),
        );
    }
    screen.child(
        col()
            .key(RESULTS)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .on_scroll_offset_state(|s: &mut State, at: ScrollPos, tx: &mut Tx| {
                s.results_scrolled(at, tx);
            })
            .child(col().w_full().pb(window.bottom).child(grid(
                s,
                library,
                s.found.clone(),
                window,
            ))),
    )
}

/// What takes the whole home when there is no game to show.
struct Alone {
    key: &'static str,
    title: &'static str,
    words: &'static str,
    action: (&'static str, &'static str, &'static Icon),
    press: fn(&mut State, &mut Tx),
}

const EMPTY: Alone = Alone {
    key: "empty",
    title: strings::EMPTY_TITLE,
    words: strings::EMPTY_TEXT,
    action: ("add-first", strings::ADD_GAME, &icons::ADD),
    press: |s, tx| s.open_add(tx),
};

/// The folder of the games does not open.
fn unreadable(why: &Error) -> Alone {
    Alone {
        key: "unreadable",
        title: strings::UNREADABLE_TITLE,
        words: strings::unreadable(why),
        action: ("open-again", strings::TRY_AGAIN, &icons::RESET),
        press: |s, _| {
            if let Some(games) = &s.games {
                games.start_again();
            }
        },
    }
}

fn alone(s: &State, window: &Window, said: &Alone) -> El {
    let (width, height) = window.layout.window;
    let palette = Palette::house();
    let frame = window.layout.page(false);
    let look = look(s, Subject::default(), None, frame);
    let left = window.left();
    let room =
        (width - left - 22.0 - window.safe[1]).min(if window.is_wide() { 760.0 } else { 560.0 });
    let sizes: &[_] = match window.layout.shape {
        Shape::Portrait => &[(62.0, 2), (50.0, 3)],
        Shape::Landscape => &[(56.0, 1), (44.0, 2)],
        Shape::Wide => &[(112.0, 2), (93.0, 2), (75.0, 3)],
    };
    // As the buttons of a game on the same window.
    let (line, high, side, font, large) = if window.is_wide() && width >= 1400.0 {
        (type_::LINE_WIDE, 76.0, 34.0, type_::MAIN_WIDE, 30.0)
    } else {
        (type_::LINE, 60.0, 26.0, type_::MAIN, 24.0)
    };
    let ink = colour::rgb(palette.ground);
    let (key, action, drawing) = said.action;
    let press = said.press;
    let main = edged(window, colour::rgb(palette.ink), colour::words())
        .key(key)
        .role("button")
        .label(action)
        .focusable(true)
        .h(high)
        .px(side)
        .gap(12.0)
        .items_center()
        .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx))
        .child(icon(drawing, large).color(ink))
        .child(text(action).font(font).color(ink));
    let words = col()
        .key("words")
        .items_start()
        .pin(Some(left), None, None, Some(window.under()))
        .child(name(said.title, room, sizes, window))
        .child(
            text(said.words)
                .mt(10.0)
                .max_w(room)
                .font(line)
                .color(colour::words_dim())
                .wrap(),
        )
        .child(main.mt(18.0))
        .child(
            row()
                .mt(8.0)
                .w(room)
                .gaps(6.0, 24.0)
                .flex_wrap()
                .items_start()
                .child(
                    link(
                        CHANGE_KEYS,
                        strings::CHANGE_KEYS,
                        strings::KEYS_CELL,
                        &icons::KEYS,
                    )
                    .on_press(|s: &mut State, tx: &mut Tx| s.open_keys(tx)),
                )
                .children(s.updates.as_ref().map(|u| about_updates(u, room))),
        );
    el().key(said.key)
        .absolute(0.0, 0.0)
        .size(width, height)
        .children(look.map(|look| image(&look, frame, window.layout.cell())))
        .child(words)
}

/// What is about updates at the end of the grid, until the app has settings.
fn betas(updates: &Updates, window: &Window) -> El {
    let [_, right, _, left] = window.safe;
    let room = window.layout.window.0 - left - right - 2.0 * 22.0;
    row()
        .key("about-updates")
        .w_full()
        .pt(20.0)
        .pb(8.0)
        .pl(left + 22.0)
        // Reached by keys, it is seen whole: what a look answers is under its button.
        .on_focus_within_change(|_: &mut State, inside, tx: &mut Tx| {
            if inside && tx.focus_visible() {
                tx.scroll_to_y(HOME, f32::MAX);
            }
        })
        .child(about_updates(updates, room))
}

/// The switch of the betas, the look the player asks for, and the version that runs.
fn about_updates(updates: &Updates, room: f32) -> El {
    let answer = updates.check().map(|check| match check {
        Check::Looking => strings::CHECK_LOOKING.to_owned(),
        Check::Latest => strings::CHECK_LATEST.to_owned(),
        // The line at the top may be off the screen.
        Check::Found(version) => strings::update_offered(version),
        Check::Unanswered => strings::CHECK_UNANSWERED.to_owned(),
    });
    let of = updates.clone();
    let check = link(
        "check-updates",
        strings::CHECK_FOR_UPDATES,
        strings::CHECK_FOR_UPDATES,
        &icons::RESET,
    )
    .on_press(move |_: &mut State| of.check_now());
    let said = |key: &'static str, words: String, color: Color| {
        text(words).key(key).font(type_::SAID).color(color).wrap()
    };
    let version = strings::version(updates.installed());
    // On one line where there is room: a phone on its side has little height.
    row()
        // Its width is known: what wraps takes its height with it.
        .w(room)
        .gaps(6.0, 24.0)
        .flex_wrap()
        .items_center()
        .child(switch(updates))
        .child(check)
        .child(
            col()
                .child(said("version", version, colour::words_dim()))
                .children(answer.map(|words| said("check-answer", words, colour::words()))),
        )
}

fn switch(updates: &Updates) -> El {
    let on = updates.betas();
    let updates = updates.clone();
    let palette = Palette::house();
    let (track, knob) = if on {
        (palette.ink, palette.ground)
    } else {
        (palette.mid, palette.ink)
    };
    let mut switch = row()
        .size(44.0, 24.0)
        .px(4.0)
        .items_center()
        .fill(colour::rgb(track));
    if on {
        switch = switch.justify_end();
    }
    row()
        .key("betas")
        .role("switch")
        .label(strings::GET_THE_BETAS)
        .checked(on)
        .focusable(true)
        .h(size::TOUCH)
        .gap(12.0)
        .items_center()
        .on_press(move |_: &mut State| updates.set_betas(!on))
        .child(switch.child(el().key("knob").size(16.0, 16.0).fill(colour::rgb(knob))))
        .child(
            text(strings::GET_THE_BETAS)
                .font(type_::LINK)
                .color(colour::words()),
        )
}

/// A line of the band, with how high it is.
struct Line {
    row: El,
    height: f32,
}

/// At the top of the home, when there is something to say of the player's server, of the saves it
/// does not have, or of a newer version. The rest of the screen does not move.
fn band(s: &State, window: &Window, palette: &Palette, width: f32) -> Option<El> {
    let room = width - window.left() - 22.0;
    let lines: Vec<Line> = server_line(s, room)
        .into_iter()
        .chain(s.updates.as_ref().and_then(|u| update_line(u, room)))
        .collect();
    if lines.is_empty() {
        return None;
    }
    let cell = window.layout.cell();
    let high: f32 = lines.iter().map(|line| line.height).sum();
    // Its edge is on the pixels of the image under it.
    let high = ((window.safe[0].max(6.0) + high + 6.0) / cell).ceil() * cell;
    let ground = colour::rgb(palette.ground);
    let looks = s.looks.as_ref()?;
    Some(
        el().key("band")
            .absolute(0.0, 0.0)
            .size(width, high + 8.0 * cell)
            .transition(motion::fade())
            .child(
                el().key("band-ground")
                    .absolute(0.0, 0.0)
                    .size(width, high)
                    .fill(ground),
            )
            .child(
                el().key("band-edge")
                    .absolute(0.0, high)
                    .size(width, 8.0 * cell)
                    .inert()
                    .pixels_tile(looks.edge(), [8.0 * cell, 8.0 * cell])
                    .pixels_tint(ground)
                    .image_filter(ImageFilter::Nearest),
            )
            .child(
                col()
                    .key(BAND)
                    .absolute(window.left(), window.safe[0].max(6.0))
                    .w(room)
                    .children(lines.into_iter().map(|line| line.row)),
            ),
    )
}

/// Words, and what can be done about them.
fn line(
    key: &'static str,
    drawing: &'static Icon,
    said: Vec<(&'static str, String, Color)>,
    action: Option<El>,
    room: f32,
    action_width: f32,
) -> Line {
    let room = room
        - 24.0
        - 11.0
        - if action.is_some() {
            action_width + 11.0
        } else {
            0.0
        };
    let high = said
        .iter()
        .map(|(_, words, _)| rune::text::measure(words, &[], type_::SAID, Some(room)).1);
    let height = f32::max(48.0, high.sum::<f32>() + 8.0);
    let row = row()
        .key(key)
        .w_full()
        .h(height)
        .gap(11.0)
        .items_center()
        .child(icon(drawing, 24.0).color(colour::warning()))
        .child(
            col()
                .w(room)
                .children(said.into_iter().map(|(key, words, colour)| {
                    text(words)
                        .key(key)
                        .w_full()
                        .font(type_::SAID)
                        .color(colour)
                        .wrap()
                })),
        )
        .children(action);
    Line { row, height }
}

/// The button of such a line.
fn act(key: &'static str, name: &'static str) -> (El, f32) {
    let (width, _) = rune::text::measure(name, &[], type_::LINK, None);
    let act = el()
        .key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .h(48.0)
        .w(width.ceil())
        .center()
        .press_offset(0.0, 1.0)
        .child(
            text(name)
                .font(type_::LINK)
                .color(colour::words())
                .text_decoration(TextDecoration::underline(0..name.len()).offset(4.0)),
        );
    (act, width.ceil())
}

fn server_line(s: &State, room: f32) -> Option<Line> {
    let look = s.games.as_ref()?.look();
    let of_server = match look.server {
        Server::SignedOut => Some((strings::SIGNED_OUT, strings::SIGN_IN)),
        _ if look.not_kept => Some((strings::NOT_KEPT, strings::OK)),
        Server::Unreachable => Some((strings::OFFLINE, strings::RETRY)),
        Server::Silent | Server::Reached => None,
    };
    if of_server.is_none() && look.saves.is_empty() {
        return None;
    }
    let (server, not_kept) = (look.server, look.not_kept);
    let action = of_server.map(|(_, name)| {
        let (act, width) = act("server-action", name);
        let act = act.on_press(move |s: &mut State, tx: &mut Tx| match (server, &s.games) {
            (Server::SignedOut, _) => s.sign_in_again(tx),
            (_, Some(games)) if not_kept => games.not_kept_is_read(),
            (_, Some(games)) => games.refresh(),
            _ => {}
        });
        (act, width)
    });
    let drawing = match server {
        Server::Unreachable => &icons::AWAY,
        _ if of_server.is_none() => &icons::EXPORT,
        _ => &icons::SERVER,
    };
    let of_server = of_server.map(|(words, _)| ("of-server", words.into(), colour::warning()));
    let of_saves = (!look.saves.is_empty()).then(|| {
        let words = strings::unshared(&look.saves);
        ("unshared-saves", words, colour::words_dim())
    });
    let said = of_server.into_iter().chain(of_saves).collect();
    let (action, width) = action.unzip();
    Some(line(
        "server-line",
        drawing,
        said,
        action,
        room,
        width.unwrap_or_default(),
    ))
}

/// What the player is told of a newer version, if there is one, with what they can do about it.
fn update_line(updates: &Updates, room: f32) -> Option<Line> {
    let step = updates.step();
    let (words, action) = match step {
        Step::UpToDate => return None,
        Step::Offered(version) => (
            strings::update_offered(version),
            Some(match updates.way() {
                Way::System => strings::UPDATE_INSTALL,
                Way::Itself => strings::UPDATE,
                Way::Page => strings::UPDATE_PAGE,
            }),
        ),
        Step::Downloading(_, percent) => (strings::update_downloading(percent), None),
        Step::Installing(version) => (strings::update_installing(version), None),
        Step::Ready(version) => (
            strings::update_ready(version),
            Some(strings::UPDATE_RESTART),
        ),
        Step::Failed(_) => (
            strings::UPDATE_FAILED.to_owned(),
            Some(strings::UPDATE_RETRY),
        ),
    };
    let (action, width) = action
        .map(|name| {
            let updates = updates.clone();
            let (act, width) = act(INSTALL, name);
            let act =
                act.on_press(
                    move |_: &mut State, tx: &mut Tx| match (&step, updates.way()) {
                        (Step::Offered(version), Way::Page) => open_page(*version, tx),
                        (Step::Ready(_), _) => {
                            if updates.restart() {
                                tx.quit();
                            }
                        }
                        _ => updates.install(),
                    },
                );
            (act, width)
        })
        .unzip();
    let said = vec![("update-words", words, colour::words())];
    Some(line(
        "update",
        &icons::GET,
        said,
        action,
        room,
        width.unwrap_or_default(),
    ))
}

fn open_page(version: Version, tx: &mut Tx) {
    let page = Updates::page(version);
    let unopened = strings::no_browser(&page);
    let asked = tx.open_url_then(&page, |s: &mut State, opened, tx| {
        if opened.is_err() {
            s.say(unopened, tx);
        }
    });
    debug_assert!(asked.is_ok(), "the address is ours");
}

/// A line at the top, for a moment, where no button is.
/// `top`: from the top of the window to it.
pub(crate) fn notice(words: &str, window: &Window, top: f32) -> El {
    let palette = Palette::house();
    let ink = colour::rgb(palette.ink);
    let (width, _) = window.layout.window;
    col()
        .key("notice-place")
        .absolute(0.0, window.safe[0] + top)
        .w(width)
        .items_center()
        .transition(motion::rise())
        .inert()
        .child(
            edged(window, ink, ink)
                .key("notice")
                .min_h(48.0)
                .max_w(width - 44.0)
                .px(18.0)
                .py(12.0)
                .items_center()
                .child(
                    text(words)
                        .font(type_::SAID)
                        .color(colour::rgb(palette.ground))
                        .wrap(),
                ),
        )
}

/// Over the whole window, while files are held over it.
pub(crate) fn drop_here(window: &Window) -> El {
    let (width, height) = window.layout.window;
    let palette = Palette::house();
    el().key("drop-here")
        .absolute(0.0, 0.0)
        .size(width, height)
        .inert()
        .center()
        .fill(colour::rgb(palette.ground).alpha(0.9))
        .transition(motion::fade())
        .child(
            text(strings::DROP_HERE)
                .font(type_::name(50.0, window.layout.scale))
                .color(colour::words()),
        )
}
