//! What the window shows, whatever the screen, and the parts of the screens that still have the
//! "Étagère" look. The home is in `pages.rs`.

use std::path::PathBuf;
use std::rc::Rc;

use rune::{Cx, El, FileHandle, Icon, ScrollPos, ScrollSpec, Tx, col, el, icon, row, text};

use crate::add::{self, EXTENSIONS};
use crate::home::{MEASURED, Measure, Screen, State};
use crate::layout::Layout;
use crate::measure::Pass;
use crate::pages::{self, Window};
use crate::passage::HomeSeen;
use crate::theme::{colour, motion, size, type_};
use crate::{controls, invented, play, saves, strings};

pub(crate) fn view(s: &State, cx: &mut Cx<State>) -> El {
    // On every system, not only where it is the custom.
    cx.press_on_return();
    let safe @ [top, right, bottom, left] = cx.safe_area();
    let (width, height) = cx.window_size();
    let inside = (width - left - right, height - top - bottom);
    let layout = Layout::new((width, height), left + right, cx.env().scale);
    s.layout.set(Some(layout));
    s.is_still.set(cx.is_reduced_motion());
    let window = Window {
        layout,
        safe,
        // A list goes under the system's bar at the bottom, and ends above.
        bottom: bottom.max(cx.keyboard_inset()) + size::MARGIN,
    };
    // The home and its games have their own look; the other screens still have the one before.
    let is_drawn_in_pixels = matches!(s.screen, Screen::Home | Screen::Search) && !s.is_covered();
    let ring = if is_drawn_in_pixels {
        colour::words()
    } else {
        colour::accent()
    };
    cx.focus_ring(size::RING, size::RING_OFFSET, ring);

    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(colour::background())
        // The arrows, which are also a gamepad's directions, go to what is on that side.
        .directional_focus()
        .pt(top)
        .pr(right)
        .pl(left)
        .motion(motion::MOVE);
    let passage = s.passage.as_ref();
    let home_shows = match passage {
        Some(passage) => passage.home_seen() != HomeSeen::Nothing,
        None => matches!(s.screen, Screen::Home),
    } && !s.is_covered();
    let is_played = matches!(s.screen, Screen::Play(_));
    let mut home = pages::home(s, &window, cx.wall_time());
    if let Some(passage) = passage {
        home = passage.over_home(home, play::square((width, height), layout.scale));
    }
    if home_shows && is_played {
        // The game has the keys and the fingers.
        home = home.inert().a11y_hidden();
    }
    root = root
        .children(s.passage_ground())
        .child(home.hidden(!home_shows));
    match &s.screen {
        Screen::Home => {
            let left = passage.and_then(|passage| passage.left());
            root = root.children(left.map(|left| play::view::play(left, cx, passage).inert()));
        }
        Screen::Search => root = root.child(pages::all(s, &window).hidden(s.is_covered())),
        Screen::Add(add) => root = root.child(add::view::add(s, add, window.bottom)),
        Screen::Measure(measure) => root = root.child(measured(s, measure, &window, inside.0)),
        Screen::Play(play) => {
            root = root.child(play::view::play(play, cx, passage).hidden(s.is_covered()))
        }
    }
    if let Some(screen) = &s.controls.screen {
        root = root.child(controls::view::keys(s, screen, inside.0, window.bottom));
    }
    if let Some(saves) = &s.saves {
        root = root.child(saves::view::saves(saves, inside, window.bottom));
    }
    if let Some(words) = &s.notice {
        root = root.child(if is_drawn_in_pixels {
            pages::notice(words, &window)
        } else {
            let in_game = matches!(s.screen, Screen::Play(_));
            notice(words, safe, (width, height), in_game)
        });
    }
    // Not over a game being played.
    let takes_files = matches!(s.screen, Screen::Home | Screen::Search | Screen::Add(_));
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

pub(crate) fn bar() -> El {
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

pub(crate) fn icon_button(key: &'static str, name: &'static str, drawing: &'static Icon) -> El {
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

fn measured(s: &State, measure: &Measure, window: &Window, width: f32) -> El {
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
                .child(pages::grid(
                    s,
                    many,
                    Rc::new((0..invented::MANY).collect()),
                    window,
                )),
        ),
        (Measure::Done { down, up }, _) => screen.child(results(down, up, width, window.bottom)),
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
fn results(down: &Option<Pass>, up: &Option<Pass>, width: f32, bottom: f32) -> El {
    let width = (width - 2.0 * size::CARD_MARGIN).min(560.0);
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
                        .on_press(|s: &mut State, tx: &mut Tx| s.close(tx)),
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
                .pb(bottom)
                .child(sheet),
        )
}

/// A line at the bottom, for a moment. Two on a narrow phone. At the top during a game: its menu is
/// at the bottom.
fn notice(
    words: &str,
    [top, _, bottom, _]: [f32; 4],
    (width, height): (f32, f32),
    in_game: bool,
) -> El {
    let place = if in_game {
        col().pt(top + size::MARGIN)
    } else {
        col().pb(bottom + size::MARGIN).justify_end()
    };
    place
        .key("notice-place")
        .absolute(0.0, 0.0)
        .size(width, height)
        .items_center()
        .transition(motion::rise())
        .inert()
        .child(
            row()
                .key("notice")
                .min_h(size::TOUCH)
                .max_w(width - 2.0 * size::CARD_MARGIN)
                .px(size::MARGIN)
                .py(size::BUTTON_GAP)
                .radius(size::TOUCH / 2.0)
                .items_center()
                .fill(colour::text())
                .child(
                    text(words)
                        .font(type_::COUNT)
                        .color(colour::background())
                        .wrap(),
                ),
        )
}
