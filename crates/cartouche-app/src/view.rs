//! What the window shows, whatever the screen. The home is in `pages.rs`.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use rune::{Cx, El, FileHandle, ScrollPos, ScrollSpec, Tx, col, el, row, text};

use crate::add::{self, EXTENSIONS};
use crate::all_games;
use crate::brush::{Button, HIGH};
use crate::curtain::{Curtain, WAVE};
use crate::game_page;
use crate::home::{MEASURED, Measure, Screen, State};
use crate::layout::Layout;
use crate::logo::Opening;
use crate::measure::Pass;
use crate::pages::{self, Window};
use crate::palette::Palette;
use crate::passage::HomeSeen;
use crate::sprites::Mark;
use crate::stage::Stage;
use crate::theme::{colour, motion, size};
use crate::{controls, invented, play, saves, strings};

pub(crate) fn view(s: &State, cx: &mut Cx<State>) -> El {
    // On every system, not only where it is the custom.
    cx.press_on_return();
    let safe @ [top, right, bottom, left] = cx.safe_area();
    let (width, height) = cx.window_size();
    s.is_still.set(cx.is_reduced_motion());
    s.has_curtains
        .set(cx.is_shader_ready(&WAVE) && !cx.is_reduced_motion());
    let window = Window {
        layout: Layout::new((width, height), left + right, cx.env().scale),
        safe,
        // A list goes under the system's bar at the bottom, and ends above.
        bottom: bottom.max(cx.keyboard_inset()) + size::MARGIN,
    };
    let passage = s.passage.as_ref();
    // The home stays where it was while the system's bars go, or come back.
    let (home_window, home_at) = passage.map_or((window, (0.0, 0.0)), |p| p.see(window));
    let layout = home_window.layout;
    if s.layout.replace(Some(layout)) != Some(layout) {
        // The sprites of another window have other sizes.
        s.sheet.clear();
    }
    s.window.set(Some(home_window));
    cx.focus_ring(size::RING, size::RING_OFFSET, colour::words());

    let ground = match &s.screen {
        // Beside a home that keeps the window it had.
        Screen::Play(play) if passage.is_some() => play.ground(),
        _ => Palette::house().ground,
    };
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(colour::rgb(ground))
        // The arrows, which are also a gamepad's directions, go to what is on that side.
        .directional_focus()
        .pt(top)
        .pr(right)
        .pl(left)
        .motion(motion::MOVE);
    let curtain = s.curtain();
    let left = curtain.map(Curtain::left);
    let is_leaving_home = matches!(left, Some(Screen::Home));
    let is_played = matches!(s.screen, Screen::Play(_));
    // The game of a page starts from it, and not from the home.
    let page = s.page();
    let is_under = passage.map_or(!is_played, |p| p.home_seen() != HomeSeen::Nothing);
    let is_home = is_under && page.is_none() && matches!(s.screen, Screen::Home | Screen::Play(_));
    let home_shows = (is_home || is_leaving_home) && !s.is_covered();
    let opening = s.opening.as_ref().filter(|_| !cx.is_reduced_motion());
    let mut home = if opening.is_some_and(Opening::hides_home) {
        el()
    } else {
        pages::home(s, &home_window, cx.wall_time()).absolute(home_at.0, home_at.1)
    };
    if let (Some(passage), None) = (passage, page) {
        home = passage.over_home(home, play::square((width, height), layout.scale));
    }
    if home_shows && (is_played || is_leaving_home) {
        // The game, or the screen that arrives, has the keys and the fingers.
        home = home.inert().a11y_hidden();
    }
    root = root
        .children(s.passage_ground())
        .child(home.hidden(!home_shows));
    let left_page = match left {
        Some(Screen::Game(page)) => Some(&**page),
        _ => None,
    };
    // They stay under the page of one of them, where they were.
    let is_all = matches!(s.screen, Screen::Search);
    let is_leaving_all = matches!(left, Some(Screen::Search));
    let has_all = page
        .or(left_page)
        .is_some_and(game_page::GamePage::is_from_all);
    if is_all || is_leaving_all || has_all {
        let is_hidden = s.is_covered() || !(is_all || is_leaving_all);
        let mut all = all_games::all(s, &window, cx.wall_time()).hidden(is_hidden);
        if let Some(curtain) =
            curtain.filter(|_| is_leaving_home || matches!(s.screen, Screen::Home))
        {
            all = curtain.over(all);
        } else if !is_all {
            all = all.inert().a11y_hidden();
        }
        root = root.child(all);
    }
    if let Some(page) = page.or(left_page) {
        let shows = is_under || left_page.is_some();
        let mut page =
            game_page::page(s, page, &home_window, cx.wall_time()).absolute(home_at.0, home_at.1);
        if let Some(passage) = passage {
            page = passage.over_home(page, play::square((width, height), layout.scale));
        }
        if let Some(curtain) = curtain {
            page = curtain.over(page);
        } else if is_played {
            page = page.inert().a11y_hidden();
        }
        root = root.child(page.hidden(!shows || s.is_covered()));
    }
    root = root.children(passage.and_then(|passage| passage.logo(&s.large_logo)));
    match &s.screen {
        Screen::Home | Screen::Game(_) => {
            let left = passage.and_then(|passage| passage.left());
            root = root.children(left.map(|(left, window, at)| {
                let left = play::view::play(s, left, &window, passage).inert();
                left.absolute(at.0, at.1)
            }));
        }
        Screen::Search => {}
        Screen::Add(add) => {
            root = root.child(add::view::add(s, add, &window, s.brush(Palette::house())))
        }
        Screen::Measure(measure) => {
            root = root
                .child(s.brush(Palette::house()).slate((width, height)))
                .child(measured(s, measure, &window, cx.wall_time()));
        }
        Screen::Play(play) => {
            root = root.child(play::view::play(s, play, &window, passage).hidden(s.is_covered()))
        }
    }
    if let Some(screen) = &s.controls.screen {
        let palette = match &s.screen {
            Screen::Play(play) => play.palette,
            _ => Palette::house(),
        };
        root = root.child(controls::view::keys(s, screen, &window, s.brush(palette)));
    }
    if let Some(saves) = &s.saves {
        root = root.child(saves::view::saves(
            s,
            saves,
            &window,
            s.brush(saves.palette),
        ));
    }
    if let Some(words) = &s.notice {
        // Under the way back of the screens that have one at the top.
        let has_head = s.is_covered() || matches!(s.screen, Screen::Add(_) | Screen::Game(_));
        let top = if has_head { 6.0 + Stage::HEAD } else { 14.0 };
        root = root.child(pages::notice(words, &window, top));
    }
    if let Some(opening) = opening {
        root = root
            .child(opening.shown((width, height), window.layout.scale))
            .on_any_press(|s: &mut State, _, _, tx: &mut Tx| s.cut_opening(tx));
    }
    // Not over a game being played.
    let takes_files = matches!(
        s.screen,
        Screen::Home | Screen::Search | Screen::Add(_) | Screen::Game(_)
    );
    if s.games.is_none() || !takes_files || s.saves.is_some() {
        return root;
    }
    if s.is_dropping {
        root = root.child(pages::drop_here(&window));
    }
    root.on_drop_files(|s: &mut State, files: &[PathBuf], _: &mut Tx| {
        s.add_files(files.iter().map(FileHandle::from_path).collect());
    })
    .accepts_extensions(&EXTENSIONS)
    .on_drop_hover(|s: &mut State, over, _: &mut Tx| s.is_dropping = over)
}

fn measured(s: &State, measure: &Measure, window: &Window, now: SystemTime) -> El {
    let screen = col()
        .key("measure-screen")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_escape(|s: &mut State, tx: &mut Tx| s.close(tx))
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
                .child(all_games::grid(
                    many,
                    Rc::new((0..invented::MANY).collect()),
                    false,
                    window,
                    now,
                )),
        ),
        (Measure::Done { down, up }, _) => screen.child(results(s, down, up, window)),
        (Measure::Preparing { ready }, _) => screen.center().child(
            text(strings::measure_preparing(*ready, invented::MANY))
                .font(s.brush(Palette::house()).words())
                .color(colour::words_dim()),
        ),
        // Never without its games.
        (Measure::Running { .. }, None) => screen,
    }
}

/// The figures, on one screen to capture.
fn results(s: &State, down: &Option<Pass>, up: &Option<Pass>, window: &Window) -> El {
    let brush = s.brush(Palette::house());
    let stage = Stage { window, brush };
    let [_, right, _, left] = window.safe;
    let width = (window.layout.window.0 - left - right - 44.0).min(528.0);
    let column = (width - 12.0) / 2.0;
    let one = |name: &'static str, pass: &Option<Pass>| {
        let column = col().w(column).child(
            text(name)
                .font(brush.words())
                .color(colour::rgb(brush.palette.ink)),
        );
        let Some(pass) = pass else {
            return column.child(
                text(strings::MEASURE_NO_FRAME)
                    .font(brush.words())
                    .color(colour::words_dim()),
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
                .child(text(name).font(brush.words()).color(colour::words_dim()))
                .child(text(figure).font(brush.words()).color(colour::words()))
        }))
    };
    let wide = brush.grid.dots(column);
    let button = |key: &'static str, mark, name: &'static str, press: fn(&mut State, &mut Tx)| {
        let button = Button::new(key, mark, name, press);
        brush.button(button, (wide, brush.grid.dots(HIGH)), (0.0, 0.0))
    };
    let conditions = up.as_ref().or(down.as_ref()).map(|pass| {
        text(strings::measure_conditions(
            invented::MANY,
            pass.hz,
            pass.real_times,
        ))
        .w(width)
        .mt(10.0)
        .font(brush.words())
        .color(colour::words_dim())
        .wrap()
    });
    let sheet = col()
        .key("figures")
        .w(width)
        .transition(motion::rise())
        .child(stage.title(strings::MEASURE_TITLE))
        .child(
            row()
                .mt(10.0)
                .gap(12.0)
                .child(one(strings::MEASURE_LOADING, down))
                .child(one(strings::MEASURE_SEEN, up)),
        )
        .children(conditions)
        .child(
            row()
                .mt(14.0)
                .gap(12.0)
                .child(button(
                    "again",
                    Mark::Restart,
                    strings::MEASURE_AGAIN,
                    State::run_measure,
                ))
                .child(button(
                    "close-measure",
                    Mark::Done,
                    strings::MEASURE_CLOSE,
                    State::close,
                )),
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
                .pt(16.0)
                .pb(window.bottom)
                .child(sheet),
        )
}
