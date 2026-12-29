//! All games: every one on a card of the same size, the last played first, with what narrows them
//! down over them and, after the last, the next one to add and the updates.

use std::rc::Rc;
use std::time::SystemTime;

use cartouche_core::layout::Rect;
use rune::{El, FocusGroupAxis, ScrollPos, ScrollSpec, Tx, col, el, row, text, text_input};

use crate::brush::{Brush, Button};
use crate::home::{CLOSE_ALL, RESULTS, SEARCH_FIELD, State};
use crate::library::{Console, Library};
use crate::mosaic::{self, Card};
use crate::pages::{self, Window};
use crate::palette::{Palette, SlabColours, TEXT};
use crate::sprites::{BASE, Mark};
use crate::strings;
use crate::theme::{colour, motion, size, type_};

/// The dashed card after the last game.
const ADD: &str = "add-card";

const FILTERS: [(&str, &str, Option<Console>); 3] = [
    ("filter-all", strings::EVERY_CONSOLE, None),
    ("filter-ds", strings::DS, Some(Console::Ds)),
    ("filter-gba", strings::GBA_SHORT, Some(Console::Gba)),
];

/// Between two filters, and between the parts of the head.
const GAP: f32 = 10.0;
/// Before the icon of the search field and after its words.
const FIELD_PAD: f32 = 14.0;

/// The whole screen.
pub(crate) fn all(s: &State, window: &Window, now: SystemTime) -> El {
    let palette = Palette::house();
    let brush = s.brush(palette);
    let (width, height) = window.layout.window;
    let screen = col()
        .key("search-screen")
        .absolute(0.0, 0.0)
        .size(width, height)
        .fill(colour::rgb(palette.ground))
        .transition(motion::fade())
        // Android's back is Escape too.
        .on_escape(|s: &mut State, tx: &mut Tx| s.close(tx))
        .child(brush.slate((width, height)))
        .child(head(s, &brush, window));
    let Some(library) = &s.library else {
        return screen;
    };
    let [_, right, _, left] = window.safe;
    let margin = window.layout.margin();
    let room = width - left - right - 2.0 * margin;
    let query = s.query.text.trim();
    let has_add = query.is_empty() && s.filter.is_none();
    let nothing = (s.found.is_empty() && !has_add).then(|| nothing(s, &brush, query, room));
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
                    // The ring of the focus is there.
                    .pt(8.0)
                    .pb(window.bottom)
                    .children(nothing.map(|nothing| nothing.ml(left + margin)))
                    .child(grid(library, s.found.clone(), has_add, window, now))
                    .children(s.updates.as_ref().map(|u| {
                        pages::about_updates(u, &brush, room, true)
                            .ml(left + margin)
                            .mt(14.0)
                    })),
            ),
    )
}

/// The way back, the title, the search and the filters: on one line when the window is wide enough.
fn head(s: &State, brush: &Brush, window: &Window) -> El {
    let [top, right, _, left] = window.safe;
    let margin = window.layout.margin();
    let room = window.layout.window.0 - left - right - 2.0 * margin;
    let side = brush.grid.dots(size::TOUCH);
    let back = Button::new(CLOSE_ALL, Mark::Back, strings::BACK, State::close);
    let back = brush.button(back.alone(), (side, side), (0.0, 0.0));
    let scale = window.layout.scale;
    let font = if window.is_upright() || window.is_wide() {
        type_::title(scale)
    } else {
        brush.words()
    };
    let wide_of = |words: &str, font| rune::text::measure(words, &[], font, None).0;
    // What the words of the field have when everything is on one line.
    let beside = side + 12.0 + wide_of(strings::ALL_GAMES, font) + filters_width(s, brush);
    let field_takes = 2.0 * FIELD_PAD + brush.icon_side() + GAP + 1.0;
    let words = room - beside - 2.0 * GAP - field_takes;
    // The hint is shortened before the line is given up.
    let hint = [strings::SEARCH_HINT, strings::SEARCH]
        .into_iter()
        .find(|hint| wide_of(hint, brush.words()) <= words);
    let is_stacked = window.is_upright() || hint.is_none();
    let hint = match hint {
        Some(hint) if !is_stacked => hint,
        _ => strings::SEARCH_HINT,
    };
    let title = text(strings::ALL_GAMES)
        .key("all-title")
        .font(font)
        .color(colour::words());
    let line = brush.words().line_height;
    let field = pages::edged(window, colour::rgb(SlabColours::neutral().base))
        .h(size::TOUCH)
        .px(FIELD_PAD)
        .gap(GAP)
        .items_center()
        .child(brush.icon(Mark::Search, TEXT))
        .child(
            text_input(&s.query, brush.words())
                .key(SEARCH_FIELD)
                .label(strings::SEARCH)
                .grow(1.0)
                .min_w(0.0)
                // As high as a finger, its line in the middle.
                .h(size::TOUCH)
                .py((size::TOUCH - line).max(0.0) / 2.0)
                .color(colour::words())
                .placeholder(hint, colour::words_dim())
                .on_edit(|s: &mut State| &mut s.query)
                // The results are already there: Return only puts the keyboard away.
                .on_submit(|_: &mut State, tx: &mut Tx| tx.blur()),
        );
    let top_row = row().gap(12.0).items_center().child(back).child(title);
    let head = col()
        .key("bar")
        .w_full()
        .pt(top + 10.0)
        .pl(left + margin)
        .pr(right + margin)
        .pb(4.0);
    if is_stacked {
        let wide = brush.grid.dots((room - 2.0 * GAP) / 3.0);
        head.child(top_row)
            .child(field.w(room).mt(14.0))
            .child(filters(s, brush, Some(wide)).mt(12.0))
    } else {
        head.child(
            row()
                .w(room)
                .gap(GAP)
                .items_center()
                .child(top_row)
                .child(field.grow(1.0).min_w(0.0))
                .child(filters(s, brush, None)),
        )
    }
}

/// Each filter, as it is now.
fn buttons(s: &State) -> [(Button, bool); 3] {
    let games = s.library.as_ref().map(|library| library.games());
    let games = games.unwrap_or_default();
    FILTERS.map(|(key, name, console)| {
        let is_it = |each: &Console| console.is_none_or(|console| console == *each);
        let count = games.iter().filter(|game| is_it(&game.console)).count();
        let is_on = s.filter == console;
        let button = Button {
            mark: None,
            label: Some(strings::filter_said(name, count)),
            colours: is_on.then(SlabColours::chosen),
            ..Button::new(
                key,
                Mark::Grid,
                strings::filter(name, count),
                move |s, tx| s.filter_games(console, tx),
            )
        };
        (button, is_on)
    })
}

/// What the three take, each as wide as its words.
fn filters_width(s: &State, brush: &Brush) -> f32 {
    let all = buttons(s);
    let needed: f32 = all.iter().map(|(button, _)| brush.needs(button)).sum();
    needed + 2.0 * GAP
}

/// All, DS and GBA, each with how many games it has. `wide`: as wide as each is, or as its words.
fn filters(s: &State, brush: &Brush, wide: Option<f32>) -> El {
    let high = brush.grid.dots(size::TOUCH);
    row()
        .key("filters")
        .gap(GAP)
        .children(buttons(s).map(|(button, is_on)| {
            let wide = wide.unwrap_or_else(|| brush.needs(&button));
            let button = brush.button(button, (wide, high), (0.0, 0.0));
            button.checked(is_on)
        }))
}

/// What is said when the search, or the filter, leaves no game.
fn nothing(s: &State, brush: &Brush, query: &str, room: f32) -> El {
    let console = s.filter.map(Console::short_name);
    let words = match (console, query) {
        (Some(console), "") => strings::none_of(console),
        (Some(console), query) => strings::no_match_of(console, query),
        (None, query) => strings::no_match(query),
    };
    let clear = (!query.is_empty()).then(|| {
        let clear = Button::word("clear-search", strings::CLEAR_SEARCH, State::clear_search);
        let size = (brush.needs(&clear), brush.grid.dots(size::TOUCH));
        brush.button(clear, size, (0.0, 0.0))
    });
    col()
        .key("nothing")
        .w(room)
        .gap(10.0)
        .pb(14.0)
        .items_start()
        .child(
            text(words)
                .key("no-match")
                .w_full()
                .font(brush.words())
                .color(colour::words_dim())
                .wrap(),
        )
        .children(clear)
}

/// The cards of `shown`, line after line, and the dashed one after them. Only those near the screen
/// are built.
pub(crate) fn grid(
    library: &Rc<Library>,
    shown: Rc<Vec<usize>>,
    has_add: bool,
    window: &Window,
    now: SystemTime,
) -> El {
    let grid = window.layout.grid;
    let margin = window.layout.margin();
    let count = shown.len() + usize::from(has_add);
    let (named, games) = (library.clone(), shown.clone());
    let library = library.clone();
    let key = move |i: usize| match games.get(i) {
        Some(&game) => named.games()[game].name_in_list(game),
        None => ADD.to_owned(),
    };
    let keys = key.clone();
    col()
        .key("grid")
        .w_full()
        .pl(window.safe[3] + margin)
        .pr(window.safe[1] + margin)
        .gap(grid.gap)
        // Left and right go from card to card; up and down, which the group leaves to the root of
        // the view, to what is on that side.
        .focus_group()
        .focus_group_axis(FocusGroupAxis::Horizontal)
        .focus_group_wrap(false)
        .virtual_grid(
            count,
            (grid.width, grid.height),
            move |_: &State, i| keys(i).into(),
            move |s: &State, i| {
                let brush = s.brush(Palette::house());
                let card = Card::named(brush.grid, grid.width, grid.height);
                let what = match shown.get(i) {
                    Some(&game) => {
                        mosaic::pressed_card(s, key(i), &library.games()[game], &card, now)
                    }
                    None => {
                        // As high as the face of the others.
                        let high = grid.height - BASE as f32 * brush.grid.dot;
                        let place = Rect::new(0.0, 0.0, grid.width, high);
                        let free = mosaic::free(&brush, place, false);
                        return el()
                            .size(grid.width, grid.height)
                            .child(free.size(place.width, place.height));
                    }
                };
                what.size(grid.width, grid.height)
            },
        )
        .virtual_grid_cols(grid.columns)
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime};

    use crate::home::{Screen, State};
    use crate::library::{Console, Game, Library, Place};
    use crate::{Source, app};

    fn wait(screen: &mut Runtime<State>) {
        for _ in 0..40 {
            screen.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn coming_back_from_another_screen_shows_the_same_place_of_the_grid() {
        let game = |i: usize| Game {
            key: None,
            title: format!("Game {}", i + 1),
            console: Console::Gba,
            cover: None,
            logo: None,
            last_played: None,
            picture: None,
            place: Place::OnDevice(None),
        };
        let library = Library::new((0..60).map(game).collect());
        let mut screen =
            app(Source::Library(library)).headless_runtime((360.0, 800.0), Env::default());
        wait(&mut screen);
        screen.click("all-games");
        wait(&mut screen);
        screen.wheel(200.0, 600.0, -900.0);
        wait(&mut screen);
        let card = "results/grid/16";
        let before = screen.presented(card).expect("a card").0;
        // As the page of a game does: it takes the whole screen, then gives it back.
        screen.update(|state, _| state.screen = Screen::Home);
        wait(&mut screen);
        assert!(screen.find(card).is_none());
        screen.update(|state, _| state.screen = Screen::Search);
        wait(&mut screen);
        assert_eq!(screen.presented(card).expect("the same card").0, before);
    }
}
