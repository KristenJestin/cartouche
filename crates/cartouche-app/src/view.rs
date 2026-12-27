//! What the home screen draws from its state.

use std::rc::Rc;
use std::time::SystemTime;

use rune::{
    Cx, El, FocusGroupAxis, GridSection, GridSectionItem, Icon, ImageFilter, ScrollPos, ScrollSpec,
    SurfaceFit, Tx, col, el, icon, row, text, text_input,
};

use crate::covers::Covers;
use crate::home::{HOME, MEASURED, Measure, RESULTS, SEARCH_FIELD, Screen, State};
use crate::layout::{self, Grid, Layout, SHELF_HEAD, Shape};
use crate::library::{Console, Game, Library};
use crate::measure::Pass;
use crate::theme::{colour, icon as icons, motion, size, type_};
use crate::update::{Step, Updates};
use crate::{invented, play, strings};

pub(crate) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let accent = colour::accent();
    // On every system, not only where it is the custom.
    cx.press_on_return();
    cx.focus_ring(size::RING, size::RING_OFFSET, accent);
    let safe @ [top, right, bottom, left] = cx.safe_area();
    let (width, height) = cx.window_size();
    let window = (width - left - right, height - top - bottom);
    let has_card = s
        .library
        .as_ref()
        .is_some_and(|l| l.last_played().is_some());
    let layout = Layout::new(window, has_card);
    let whole_grid = layout.whole_grid(window.0);
    s.layout.set(Some((layout, whole_grid)));
    let update = s.updates.as_ref().and_then(update_line);
    let mut bottom_room = bottom.max(cx.keyboard_inset()) + size::MARGIN;
    if update.is_some() {
        bottom_room += size::BUTTON + size::MARGIN;
    }
    let frame = Frame {
        layout,
        whole_grid,
        window,
        scale: cx.env().scale,
        // A list goes under the system's bar and the update's line at the bottom, and ends above.
        bottom: bottom_room,
    };

    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(colour::background())
        .pt(top)
        .pr(right)
        .pl(left)
        .motion(motion::MOVE);
    root = root.child(home(s, &frame, cx.wall_time()).hidden(!matches!(s.screen, Screen::Home)));
    match &s.screen {
        Screen::Home => {}
        Screen::Search => root = root.child(search(s, &frame)),
        Screen::Measure(measure) => root = root.child(measured(s, measure, &frame)),
        Screen::Play(play) => root = root.child(play::view::play(play, cx)),
    }
    if let Some(words) = s.notice {
        root = root.child(notice(words, safe, height));
    } else if let (Screen::Home, Some(line)) = (&s.screen, update) {
        root = root.child(
            // Over the shelves: beside them, the buttons of the card must stay free.
            at_the_bottom("update-place", size::BUTTON, safe, height)
                .pl(left + window.0 - frame.layout.shelves)
                .pr(right)
                .child(line),
        );
    }
    root
}

/// What the parts of the screen need to know of the window.
struct Frame {
    layout: Layout,
    whole_grid: Grid,
    window: (f32, f32),
    scale: f32,
    bottom: f32,
}

fn home(s: &State, frame: &Frame, now: SystemTime) -> El {
    let screen = col().key("home-screen").w_full().grow(1.0).min_h(0.0);
    let Some(library) = &s.library else {
        // The time to read a list from the disk: nothing to say yet.
        return screen.child(top_bar());
    };
    if library.games().is_empty() {
        return screen
            .child(top_bar())
            .child(empty())
            .children(s.updates.as_ref().map(|u| betas(u).mb(frame.bottom)));
    }
    let layout = frame.layout;
    let card = library.last_played().map(|game| card(s, game, frame, now));
    let list = |above: Option<El>| {
        let mut content = col().key("content").w_full().pb(frame.bottom);
        content = if layout.shape == Shape::Wide {
            content.child(shelves_as_grid(s, library, frame))
        } else {
            content.children(above).children(shelves(s, library, frame))
        };
        content = content.children(s.updates.as_ref().map(betas));
        col()
            .key(HOME)
            .w(layout.shelves)
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .on_scroll_offset_state(|s: &mut State, at: ScrollPos, tx: &mut Tx| {
                s.home_scrolled(at, tx);
            })
            .child(content)
    };
    // The same nesting in every shape: a list that keeps its place in the tree keeps its scroll.
    let beside = |card: Option<El>, column: El| {
        let mut line = row().key("body").w_full().grow(1.0).min_h(0.0);
        if let Some(card) = card {
            line = line.child(col().key("beside").pl(size::CARD_MARGIN).child(card));
        }
        line.child(column.key("column").w(layout.shelves).h_full())
    };
    match layout.shape {
        Shape::Portrait => {
            let above = card.map(|card| el().key("above").px(size::CARD_MARGIN).child(card));
            screen.child(beside(None, col().child(top_bar()).child(list(above))))
        }
        Shape::Landscape => screen.child(beside(
            card.map(|card| card.mt(size::BAR_TOP)),
            col().child(top_bar()).child(list(None)),
        )),
        Shape::Wide => screen
            .child(top_bar())
            .child(beside(card, col().child(list(None)))),
    }
}

fn top_bar() -> El {
    let name = text(strings::APP_NAME)
        .font(type_::APP)
        .color(colour::text());
    // Pressed five times in a row, the name opens the hidden measure.
    let name = el()
        .key("app-name")
        .h(size::TOUCH)
        .items_center()
        .on_press(|s: &mut State, tx: &mut Tx| s.name_pressed(tx))
        .child(name);
    bar().child(name).child(
        row()
            .child(
                icon_button("search", strings::SEARCH, &icons::SEARCH)
                    .on_press(|s: &mut State, tx: &mut Tx| s.open_search(tx)),
            )
            .child(
                icon_button("add", strings::ADD_GAME, &icons::ADD)
                    .on_press(|s: &mut State, tx: &mut Tx| s.say(strings::NO_ADD_YET, tx)),
            ),
    )
}

fn bar() -> El {
    row()
        .key("bar")
        .w_full()
        .h(size::BAR_TOP + size::BAR + size::BAR_BOTTOM)
        .pt(size::BAR_TOP)
        .pb(size::BAR_BOTTOM)
        .pl(size::MARGIN)
        .pr(size::MARGIN - size::BAR_TOP)
        .items_center()
        .justify_between()
}

fn icon_button(key: &'static str, name: &'static str, drawing: &'static Icon) -> El {
    el().key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .size(size::TOUCH, size::TOUCH)
        .radius(size::TOUCH / 2.0)
        .center()
        .hover_fill(colour::card())
        .press_fill(colour::raised())
        .press_scale(motion::PRESSED)
        .child(icon(drawing, size::ICON).color(colour::text()))
}

/// The last game, with the picture it stopped on.
fn card(s: &State, game: &Game, frame: &Frame, now: SystemTime) -> El {
    let Layout { card, picture, .. } = frame.layout;
    let r = size::CARD_RADIUS;
    let mut screen = el()
        .key("picture")
        .size(card, picture)
        .corners([r, r, 0.0, 0.0])
        .fill(colour::raised());
    if let (Some(file), Some(covers)) = (&game.picture, &s.covers)
        && let Some(image) = covers.get(file, [card, picture], frame.scale)
    {
        screen = screen.child(
            el().key("shown")
                .absolute(0.0, 0.0)
                .size(card, picture)
                .corners([r, r, 0.0, 0.0])
                .pixels_fit(image.pixels(), SurfaceFit::Fill)
                .image_filter(ImageFilter::Nearest)
                .transition(motion::fade()),
        );
    }
    let ago = game
        .last_played
        .and_then(|at| now.duration_since(at).ok())
        .unwrap_or_default();
    let line = strings::stopped(game.console.short_name(), ago.as_secs());
    let play = row()
        .key("resume")
        .role("button")
        .label(strings::RESUME)
        .focusable(true)
        .grow(1.0)
        .h(size::BUTTON)
        .radius(size::BUTTON / 2.0)
        .center()
        .gap(size::BUTTON_GAP - 2.0)
        .fill(colour::accent())
        .press_fill(colour::accent_pressed())
        .press_scale(motion::PRESSED)
        .on_press(|s: &mut State, tx: &mut Tx| s.say(strings::NO_PLAY_YET, tx))
        .child(icon(&icons::PLAY, size::PLAY_ICON).color(colour::on_accent()))
        .child(
            text(strings::RESUME)
                .font(type_::BUTTON)
                .color(colour::on_accent()),
        );
    let saves = icon_button("saves", strings::EARLIER_SAVES, &icons::CLOCK)
        .size(size::BUTTON, size::BUTTON)
        .radius(size::BUTTON / 2.0)
        .fill(colour::raised())
        .hover_fill(colour::raised_pressed())
        .press_fill(colour::raised_pressed())
        .on_press(|s: &mut State, tx: &mut Tx| s.say(strings::NO_SAVES_YET, tx));
    let body = col()
        .w_full()
        .pt(size::CARD_PADDING_TOP)
        .pb(size::CARD_PADDING)
        .px(size::CARD_PADDING)
        .child(
            text(&game.title)
                .key("resume-title")
                .font(type_::TITLE)
                .color(colour::text())
                .truncate(),
        )
        .child(
            text(line)
                .mt(4.0)
                .font(type_::BODY)
                .color(colour::dim())
                .truncate(),
        )
        .child(
            row()
                .w_full()
                .mt(14.0)
                .gap(size::BUTTON_GAP)
                .child(play)
                .child(saves),
        );
    col()
        .key("card")
        .w(card)
        .h(frame.layout.card_height())
        .radius(size::CARD_RADIUS)
        .fill(colour::card())
        .transition(motion::rise())
        .child(screen)
        .child(body)
}

fn shelf_head(console: Console, count: usize) -> El {
    row()
        .w_full()
        .h(SHELF_HEAD)
        .pt(size::SHELF_TOP)
        .pb(size::SHELF_NAME_BOTTOM)
        .items_baseline()
        .justify_between()
        .child(
            text(console.name())
                .font(type_::SHELF)
                .color(colour::text()),
        )
        .child(
            text(strings::games(count))
                .font(type_::COUNT)
                .color(colour::dim()),
        )
}

/// One line of covers per console, which slides sideways.
fn shelves(s: &State, library: &Rc<Library>, frame: &Frame) -> Vec<El> {
    let cell = layout::cell_height(size::COVER);
    let shelf = |(index, (console, games)): (usize, &(Console, Vec<usize>))| {
        let cells = Cells::new(s, library, size::COVER, frame.scale);
        let on_shelf = library.clone();
        let line = row()
            .h(cell)
            .gap(size::COVER_GAP)
            .px(size::MARGIN)
            .focus_group()
            .focus_group_axis(FocusGroupAxis::Horizontal)
            .virtual_cols(
                games.len(),
                size::COVER,
                |_: &State, i| i.to_string().into(),
                move |_: &State, i| cells.cell(on_shelf.shelves()[index].1[i]),
            );
        col()
            .key(console.short_name())
            .w_full()
            .transition(motion::rise())
            .child(
                el().w_full()
                    .px(size::MARGIN)
                    .child(shelf_head(*console, games.len())),
            )
            .child(row().key("line").w_full().h(cell).scroll_x().child(line))
    };
    library.shelves().iter().enumerate().map(shelf).collect()
}

/// The shelves of a wide window, as many covers per line as it holds.
fn shelves_as_grid(s: &State, library: &Rc<Library>, frame: &Frame) -> El {
    let grid = frame.layout.grid;
    let cells = Cells::new(s, library, grid.width, frame.scale);
    let games = library.clone();
    let sections = library
        .shelves()
        .iter()
        .map(|(_, games)| GridSection::new(games.len()).header_height(SHELF_HEAD));
    col()
        .key("grid")
        .w_full()
        .px(size::MARGIN)
        .gap(size::COVER_GAP)
        .focus_group()
        .virtual_grid_sections(
            sections,
            (grid.width, layout::cell_height(grid.width)),
            |_: &State, item| match item {
                GridSectionItem::Header(shelf) => format!("shelf-{shelf}").into(),
                GridSectionItem::Tile { section, index } => format!("{section}-{index}").into(),
            },
            move |_: &State, item| match item {
                GridSectionItem::Header(shelf) => {
                    let (console, on_it) = &games.shelves()[shelf];
                    shelf_head(*console, on_it.len())
                }
                GridSectionItem::Tile { section, index } => {
                    cells.cell(games.shelves()[section].1[index])
                }
            },
        )
        .virtual_grid_cols(grid.columns)
}

/// Every game of `shown`, line after line.
fn grid(s: &State, library: &Rc<Library>, shown: Rc<Vec<usize>>, frame: &Frame) -> El {
    let grid = frame.whole_grid;
    let cells = Cells::new(s, library, grid.width, frame.scale);
    let games = shown.clone();
    col()
        .key("grid")
        .w_full()
        .px(size::MARGIN)
        .gap(size::COVER_GAP)
        .focus_group()
        .virtual_grid(
            shown.len(),
            (grid.width, layout::cell_height(grid.width)),
            move |_: &State, i| games[i].to_string().into(),
            move |_: &State, i| cells.cell(shown[i]),
        )
        .virtual_grid_cols(grid.columns)
}

/// What draws a cover and its name, wherever it is.
struct Cells {
    library: Rc<Library>,
    covers: Option<Rc<Covers>>,
    width: f32,
    scale: f32,
}

impl Cells {
    fn new(s: &State, library: &Rc<Library>, width: f32, scale: f32) -> Self {
        Cells {
            library: library.clone(),
            covers: s.covers.clone(),
            width,
            scale,
        }
    }

    fn cell(&self, game: usize) -> El {
        let game = &self.library.games()[game];
        let (width, height) = (self.width, layout::cover_height(self.width));
        let mut cover = el()
            .size(width, height)
            .radius(size::COVER_RADIUS)
            .fill(colour::raised());
        if let (Some(file), Some(covers)) = (&game.cover, &self.covers)
            && let Some(image) = covers.get(file, [width, height], self.scale)
        {
            cover = cover.child(
                el().key("cover")
                    .absolute(0.0, 0.0)
                    .size(width, height)
                    .radius(size::COVER_RADIUS)
                    .pixels_fit(image.pixels(), SurfaceFit::Fill)
                    .transition(motion::fade()),
            );
        }
        col()
            .size(width, layout::cell_height(width))
            .role("button")
            .label(&game.title)
            .focusable(true)
            .press_scale(motion::PRESSED)
            .on_press(|s: &mut State, tx: &mut Tx| s.say(strings::NO_PLAY_YET, tx))
            .child(cover)
            .child(
                text(&game.title)
                    .w(width)
                    .mt(size::COVER_NAME_TOP)
                    .font(type_::COVER)
                    .color(colour::text())
                    .max_lines(2),
            )
    }
}

fn empty() -> El {
    let add = row()
        .key("add-first")
        .role("button")
        .label(strings::ADD_GAME)
        .focusable(true)
        .h(size::BUTTON)
        .px(size::BUTTON / 2.0)
        .mt(size::MARGIN)
        .radius(size::BUTTON / 2.0)
        .center()
        .gap(size::BUTTON_GAP - 2.0)
        .fill(colour::accent())
        .press_fill(colour::accent_pressed())
        .press_scale(motion::PRESSED)
        .on_press(|s: &mut State, tx: &mut Tx| s.say(strings::NO_ADD_YET, tx))
        .child(icon(&icons::ADD, size::PLAY_ICON).color(colour::on_accent()))
        .child(
            text(strings::ADD_GAME)
                .font(type_::BUTTON)
                .color(colour::on_accent()),
        );
    col()
        .key("empty")
        .w_full()
        .grow(1.0)
        .center()
        .px(size::MARGIN)
        // The middle of the window, not of what the bar leaves.
        .pb(size::BAR_TOP + size::BAR + size::BAR_BOTTOM)
        .transition(motion::rise())
        .child(
            text(strings::EMPTY_TITLE)
                .font(type_::TITLE)
                .color(colour::text()),
        )
        .child(
            text(strings::EMPTY_TEXT)
                .mt(4.0)
                .font(type_::BODY)
                .color(colour::dim()),
        )
        .child(add)
}

fn search(s: &State, frame: &Frame) -> El {
    let field = row()
        .grow(1.0)
        .h(size::TOUCH)
        .pl(size::CARD_PADDING)
        .radius(size::TOUCH / 2.0)
        .items_center()
        .fill(colour::raised())
        .child(
            text_input(&s.query, type_::INPUT)
                .key(SEARCH_FIELD)
                .label(strings::SEARCH)
                .grow(1.0)
                .color(colour::text())
                .placeholder(strings::SEARCH_HINT, colour::dim())
                .on_edit(|s: &mut State| &mut s.query)
                // The results are already there: Return only puts the keyboard away.
                .on_submit(|_: &mut State, tx: &mut Tx| tx.blur()),
        )
        .child(
            icon_button("close-search", strings::CLOSE_SEARCH, &icons::CLOSE)
                .hover_fill(colour::raised_pressed())
                .press_fill(colour::raised_pressed())
                .on_press(|s: &mut State| s.close()),
        );
    let screen = col()
        .key("search-screen")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .transition(motion::fade())
        // Android's back is Escape too.
        .on_escape(|s: &mut State, _: &mut Tx| s.close())
        .child(
            bar()
                .pl(size::CARD_MARGIN)
                .pr(size::CARD_MARGIN)
                .child(field),
        );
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
                .w_full()
                .px(size::MARGIN)
                .mt(size::MARGIN)
                .font(type_::BODY)
                .color(colour::dim())
                .wrap()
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
            .child(
                col()
                    .w_full()
                    .pb(frame.bottom)
                    .child(grid(s, library, s.found.clone(), frame)),
            ),
    )
}

fn measured(s: &State, measure: &Measure, frame: &Frame) -> El {
    let screen = col()
        .key("measure-screen")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_escape(|s: &mut State, _: &mut Tx| s.close())
        .transition(motion::fade());
    match (measure, &s.many) {
        (Measure::Running { .. }, Some(many)) => screen.child(
            col()
                .key(MEASURED)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .on_scroll_offset_state(|s: &mut State, at: ScrollPos, tx: &mut Tx| {
                    tx.live_only();
                    s.measured_end = at.max[1];
                })
                .child(grid(s, many, Rc::new((0..invented::MANY).collect()), frame)),
        ),
        (Measure::Done { down, up }, _) => screen.child(results(down, up, frame)),
        (Measure::Preparing { ready }, _) => screen.center().child(
            text(strings::measure_preparing(*ready, invented::MANY))
                .font(type_::BODY)
                .color(colour::dim()),
        ),
        // Never without its games.
        (Measure::Running { .. }, None) => screen,
    }
}

/// The figures, on one screen to capture.
fn results(down: &Option<Pass>, up: &Option<Pass>, frame: &Frame) -> El {
    let width = (frame.window.0 - 2.0 * size::CARD_MARGIN).min(560.0);
    let column = (width - 2.0 * size::CARD_PADDING - size::COVER_GAP) / 2.0;
    let one = |name: &'static str, pass: &Option<Pass>| {
        let column = col()
            .w(column)
            .child(text(name).font(type_::COUNT).color(colour::accent()));
        let Some(pass) = pass else {
            return column.child(
                text(strings::MEASURE_NO_FRAME)
                    .font(type_::BODY)
                    .color(colour::dim()),
            );
        };
        let figures = [
            (
                strings::MEASURE_SHOWN,
                format!("{:.1}", pass.shown_per_second),
            ),
            (
                strings::MEASURE_MISSED,
                strings::percent_of(pass.missed, pass.missed_percent),
            ),
            (strings::MEASURE_WORST, strings::milliseconds(pass.worst)),
            (strings::MEASURE_LONG, pass.long_gaps.to_string()),
            (strings::MEASURE_LAYOUT, strings::milliseconds(pass.layout)),
            (
                strings::MEASURE_DRAWING,
                strings::milliseconds(pass.drawing),
            ),
        ];
        column.children(figures.map(|(name, figure)| {
            col()
                .mt(6.0)
                .child(text(name).font(type_::COVER).color(colour::dim()))
                .child(text(figure).font(type_::FIGURE).color(colour::text()))
        }))
    };
    let button = |key: &'static str, name: &'static str| {
        el().key(key)
            .role("button")
            .label(name)
            .focusable(true)
            .grow(1.0)
            .h(size::BUTTON)
            .radius(size::BUTTON / 2.0)
            .center()
            .fill(colour::raised())
            .press_fill(colour::raised_pressed())
            .press_scale(motion::PRESSED)
            .child(text(name).font(type_::BUTTON).color(colour::text()))
    };
    let conditions = up.as_ref().or(down.as_ref()).map(|pass| {
        text(strings::measure_conditions(
            invented::MANY,
            pass.hz,
            pass.real_times,
        ))
        .w(width - 2.0 * size::CARD_PADDING)
        .mt(size::BUTTON_GAP)
        .font(type_::COVER)
        .color(colour::dim())
        .wrap()
    });
    let sheet = col()
        .key("figures")
        .w(width)
        .px(size::CARD_PADDING)
        .pt(size::CARD_PADDING_TOP)
        .pb(size::CARD_PADDING)
        .radius(size::CARD_RADIUS)
        .fill(colour::card())
        .transition(motion::rise())
        .child(
            text(strings::MEASURE_TITLE)
                .font(type_::TITLE)
                .color(colour::text()),
        )
        .child(
            row()
                .mt(size::BUTTON_GAP)
                .gap(size::COVER_GAP)
                .child(one(strings::MEASURE_LOADING, down))
                .child(one(strings::MEASURE_SEEN, up)),
        )
        .children(conditions)
        .child(
            row()
                .w_full()
                .mt(14.0)
                .gap(size::BUTTON_GAP)
                .child(
                    button("again", strings::MEASURE_AGAIN)
                        .on_press(|s: &mut State, tx: &mut Tx| s.run_measure(tx)),
                )
                .child(
                    button("close-measure", strings::MEASURE_CLOSE)
                        .on_press(|s: &mut State| s.close()),
                ),
        );
    // A phone on its side is not as tall as the sheet.
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .items_center()
                .pt(size::CARD_MARGIN)
                .pb(frame.bottom)
                .child(sheet),
        )
}

/// Where a line floats, above the system's bar.
fn at_the_bottom(key: &'static str, line: f32, [_, _, bottom, _]: [f32; 4], height: f32) -> El {
    row()
        .key(key)
        .absolute(0.0, height - bottom - size::MARGIN - line)
        .w_full()
        .justify_center()
        .transition(motion::rise())
}

/// A line at the bottom, for a moment.
fn notice(words: &'static str, safe: [f32; 4], height: f32) -> El {
    at_the_bottom("notice-place", size::TOUCH, safe, height)
        .inert()
        .child(
            row()
                .key("notice")
                .h(size::TOUCH)
                .px(size::MARGIN)
                .radius(size::TOUCH / 2.0)
                .items_center()
                .fill(colour::text())
                .child(text(words).font(type_::COUNT).color(colour::background())),
        )
}

/// What the player is told of a newer version, if there is one, with what they can do about it.
fn update_line(updates: &Updates) -> Option<El> {
    let (words, action) = match updates.step() {
        Step::UpToDate => return None,
        Step::Offered(version) => (
            strings::update_offered(version),
            Some(strings::UPDATE_INSTALL),
        ),
        Step::Downloading(_, percent) => (strings::update_downloading(percent), None),
        Step::Installing(version) => (strings::update_installing(version), None),
        Step::Failed(_) => (
            strings::UPDATE_FAILED.to_owned(),
            Some(strings::UPDATE_RETRY),
        ),
    };
    let install = |name: &'static str| {
        let updates = updates.clone();
        el().key("update-install")
            .role("button")
            .label(name)
            .focusable(true)
            .h(size::TOUCH)
            .px(size::CARD_PADDING)
            .mr(size::PILL_EDGE)
            .radius(size::TOUCH / 2.0)
            .center()
            .fill(colour::accent())
            .press_fill(colour::accent_pressed())
            .press_scale(motion::PRESSED)
            .on_press(move |_: &mut State| updates.install())
            .child(text(name).font(type_::COUNT).color(colour::on_accent()))
    };
    let line = row()
        .key("update")
        .h(size::BUTTON)
        .pl(size::MARGIN)
        .gap(size::BUTTON_GAP)
        .radius(size::BUTTON / 2.0)
        .items_center()
        .fill(colour::raised())
        .motion(motion::MOVE)
        .child(text(words).font(type_::COUNT).color(colour::text()));
    Some(match action {
        Some(name) => line.child(install(name)),
        None => line.pr(size::MARGIN),
    })
}

/// The switch at the end of the home, until the app has settings.
fn betas(updates: &Updates) -> El {
    let on = updates.betas();
    let updates = updates.clone();
    let (track, knob) = if on {
        (colour::accent(), colour::on_accent())
    } else {
        (colour::raised(), colour::dim())
    };
    let edge = (size::SWITCH_HEIGHT - size::SWITCH_KNOB) / 2.0;
    let mut switch = row()
        .size(size::SWITCH_WIDTH, size::SWITCH_HEIGHT)
        .radius(size::SWITCH_HEIGHT / 2.0)
        .px(edge)
        .items_center()
        .fill(track)
        .motion(motion::MOVE);
    if on {
        switch = switch.justify_end();
    }
    row()
        .key("betas")
        .role("switch")
        .label(strings::GET_THE_BETAS)
        .checked(on)
        .focusable(true)
        .w_full()
        .h(size::TOUCH)
        .mt(size::SHELF_TOP)
        .px(size::MARGIN)
        .items_center()
        .justify_between()
        .on_press(move |_: &mut State| updates.set_betas(!on))
        .child(
            text(strings::GET_THE_BETAS)
                .font(type_::BODY)
                .color(colour::dim()),
        )
        .child(
            switch.child(
                el().key("knob")
                    .size(size::SWITCH_KNOB, size::SWITCH_KNOB)
                    .radius(size::SWITCH_KNOB / 2.0)
                    .fill(knob),
            ),
        )
}
