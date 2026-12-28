//! What the play screen draws.

use cartouche_core::layout::{Console, Fitted, Hold, Part, Rect};
use rune::{
    BackGestureEvent, Color, Cx, Drag, El, ImageFilter, Phase, PhysicalInput, SurfaceFit,
    TouchEvent, TouchPhase, Tx, col, el, row, text,
};

use super::buttons::Grid;
use super::measure::{Case, Figures};
use super::menu::{self, Room};
use super::{Mode, Offer, Play};
use crate::home::State;
use crate::passage::Passage;
use crate::saves::list::moment;
use crate::strings;
use crate::theme::{colour, motion, size, type_};

pub(crate) const PLAY: &str = "play";
pub(crate) const TAKE: &str = "play-from-it";
pub(crate) const STAY: &str = "stay-here";
pub(crate) const WITHOUT: &str = "start-without";
pub(crate) const BACK_TO_GAMES: &str = "back-to-games";

/// `passage`: the game comes, or goes.
pub(crate) fn play(play: &Play, cx: &Cx<State>, passage: Option<&Passage>) -> El {
    let window = cx.window_size();
    let safe = cx.safe_area();
    let scale = cx.env().scale;
    let mut screen = el()
        .key(PLAY)
        .absolute(0.0, 0.0)
        .size(window.0, window.1)
        .focusable(true)
        .no_focus_ring()
        .on_touch(|s: &mut State, event: TouchEvent, tx: &mut Tx| {
            // The first word decides whose finger it is, to its end.
            let ours = event.phase != TouchPhase::Started || s.plays();
            if ours {
                s.controls.by_pad = false;
                s.playing(tx, |play| play.touch(&event));
            }
            ours
        })
        .on_drag(|s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            let phase = match drag.phase {
                Phase::Down => TouchPhase::Started,
                Phase::Move => TouchPhase::Moved,
                Phase::Up if drag.cancelled() => TouchPhase::Cancelled,
                Phase::Up => TouchPhase::Ended,
            };
            // The element is the window: its points are the window's.
            let at = (drag.x, drag.y);
            s.playing(tx, |play| play.mouse(phase, at));
        })
        .on_physical_input(|s: &mut State, input: &PhysicalInput, tx: &mut Tx| {
            tx.live_only();
            s.play_key(input)
        })
        .on_back_gesture(|s: &mut State, event: BackGestureEvent, tx: &mut Tx| {
            s.playing(tx, |play| play.back_gesture(event));
            true
        })
        .on_escape(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::back));

    let has_picture = passage.is_some_and(Passage::has_picture);
    let is_seen = passage.is_none_or(Passage::sees_game);
    if is_seen && !has_picture {
        screen = screen.fill(colour::rgb(play.palette.ground));
    }
    let room = Room {
        window,
        covered: safe,
        grid: Grid::new(window, scale),
    };
    let mut placed = None;
    // With the menu open there is nothing else to press. A game that is left goes with it.
    let has_menu = match play.mode {
        Mode::Paused | Mode::AskingReset => play.stopped().is_none(),
        Mode::Leaving => has_picture,
        _ => false,
    };
    if let Some(console) = play.console {
        let (fitted, hold) = play.place(console, window, safe);
        if !is_seen {
            // Its buttons are where they will be seen: a finger finds them.
            return screen;
        }
        let is_covered = has_menu && menu::covers_second(&fitted, window);
        if !has_menu {
            screen = screen.children(seams(play, &room, hold, &fitted));
        }
        for (part, place) in &fitted.parts {
            if part.is_screen() {
                if *part == Part::Second && is_covered {
                    continue;
                }
                let at = play.shown_at(*part);
                if at == 0 && has_picture {
                    // It is on its way, under this.
                    continue;
                }
                let place = on_pixels(*place, scale);
                screen = screen.child(
                    put(["top-screen", "bottom-screen"][at], place)
                        .fill(Color::BLACK)
                        .native_surface(&play.screens.0[at], SurfaceFit::Stretch)
                        .image_filter(ImageFilter::Nearest),
                );
            } else if !has_menu {
                screen = screen.child(play.touched(room.grid, *part, *place));
            }
        }
        placed = Some((fitted, hold));
    }

    if play.gamepad && play.console == Some(Console::Ds) && !has_menu {
        screen = screen.child(pointer(play));
    }

    if let Some(error) = play.failure() {
        let card = over_for_good(window.0, strings::GAME_FAILED, error.to_owned());
        if !is_seen {
            screen = screen.child(veil(window));
        }
        return screen.child(over(window, card));
    }
    if let Some(why) = play.stopped() {
        let card = over_for_good(
            window.0,
            strings::GAME_STOPPED,
            strings::stopped_by_itself(why),
        );
        return screen.child(veil(window)).child(over(window, card));
    }
    if let (Some(passage), true) = (passage, is_seen) {
        if let (true, Some((fitted, hold))) = (has_menu, &placed) {
            screen = screen.child(play.menu(&room, *hold, fitted));
        }
        return passage.over_game(screen, room.grid.unit);
    }
    match (&play.mode, &placed) {
        (Mode::Paused | Mode::AskingReset, Some((fitted, hold))) => {
            return screen.child(play.menu(&room, *hold, fitted));
        }
        (Mode::Placing, Some((_, hold))) => return screen.child(play.placements(&room, *hold)),
        _ => {}
    }
    match &play.mode {
        // Without a game yet there is no menu.
        Mode::Playing | Mode::Paused | Mode::AskingReset | Mode::Placing => screen,
        Mode::Looking => screen.child(over(window, looking(window.0))),
        Mode::Offered(offer) => screen
            .child(veil(window))
            .child(over(window, offered(play, offer, window.0))),
        Mode::Leaving => screen.child(veil(window)),
        Mode::Measuring(measure) => match (measure.says(), measure.case) {
            (Some(case), _) => screen.child(over(window, instruction(case)).inert()),
            // What this case is about: a card over the game, the whole time.
            (None, Case::DrawnOver) => {
                screen.child(over(window, instruction(Case::DrawnOver)).inert())
            }
            _ => screen,
        },
        Mode::Measured(done) => screen.child(over(window, figures(done, window.0))),
    }
}

/// On whole pixels of the device, or the edge of a game's picture would be blurred.
pub(super) fn on_pixels(place: Rect, scale: f32) -> Rect {
    let snap = |at: f32| (at * scale).round() / scale;
    let (x, y) = (snap(place.x), snap(place.y));
    Rect::new(x, y, snap(place.right()) - x, snap(place.bottom()) - y)
}

fn put(key: &'static str, place: Rect) -> El {
    el().key(key)
        .absolute(place.x, place.y)
        .size(place.width, place.height)
}

/// Where a game stops above the buttons, or beside them, its second colour goes away in squares.
fn seams(play: &Play, room: &Room, hold: Hold, fitted: &Fitted) -> Vec<El> {
    let grid = room.grid;
    let (window, unit) = (room.window, grid.unit);
    let Some(main) = fitted.place(Part::Main) else {
        return Vec::new();
    };
    let second = fitted.place(Part::Second);
    let buttons = || {
        let all = fitted.parts.iter();
        all.filter(|(part, _)| !part.is_screen())
            .map(|(_, place)| *place)
    };
    let down = |place: Rect| (place, (0.95, -0.12));
    let up = |place: Rect| (place, (-0.12, 0.95));
    let mut found = Vec::new();
    match hold {
        Hold::Portrait => {
            // To the first button under the second screen, or to the end of that screen.
            let end = second.map_or(main.bottom(), |second| second.y + second.height * 0.92);
            let after = buttons().map(|place| place.y).filter(|y| *y >= end);
            let end = after.fold(f32::MAX, f32::min).min(window.1);
            let end = if second.is_some() {
                end.min(second.map_or(end, |second| second.y + second.height * 0.92))
            } else {
                end
            };
            let height = end - main.bottom() - 2.0 * unit;
            found.push(down(Rect::new(0.0, main.bottom(), window.0, height)));
        }
        Hold::Landscape => {
            let under = window.1 - main.bottom();
            // Two screens of the same size are one.
            let right = second.filter(|second| second.height == main.height);
            let right = right.map_or(main.right(), |second| second.right());
            let (mut from, mut to) = (main.x, right);
            for place in buttons().filter(|place| place.bottom() > main.bottom()) {
                if place.centre().0 < window.0 / 2.0 {
                    from = from.max(place.right() + 3.0 * unit);
                } else {
                    to = to.min(place.x - 3.0 * unit);
                }
            }
            found.push(down(Rect::new(from, main.bottom(), to - from, under)));
            found.push(up(Rect::new(main.x, 0.0, main.width, main.y)));
        }
        Hold::HandsOff => {
            // Beside a game that takes the whole height, or under two on a phone.
            if let Some(second) = second.filter(|_| main.y <= room.covered[0] + 1.0) {
                let height = (window.1 - second.bottom()).min(14.0 * unit);
                found.push(down(Rect::new(
                    second.x,
                    second.bottom(),
                    second.width,
                    height,
                )));
            }
        }
    }
    found
        .into_iter()
        .filter(|(place, _)| place.height > 4.0 * unit && place.width > 0.0)
        .map(|(place, ends)| play.seam(grid, place, false, ends, play.palette.mid))
        .collect()
}

/// The stylus of the right stick.
fn pointer(play: &Play) -> El {
    el().key("pointer")
        .absolute(0.0, 0.0)
        .size(size::POINTER, size::POINTER)
        .radius(size::POINTER / 2.0)
        .fill(colour::accent().alpha(0.35))
        .border(2.0, colour::accent())
        .inert()
        .live_offset(&play.pointer.place)
        .live_opacity(&play.pointer.light)
}

fn veil((width, height): (f32, f32)) -> El {
    el().key("veil")
        .absolute(0.0, 0.0)
        .size(width, height)
        .fill(colour::veil())
        .transition(motion::fade())
}

/// In the middle of the window, over the game.
fn over((width, height): (f32, f32), what: El) -> El {
    el().key("over")
        .absolute(0.0, 0.0)
        .size(width, height)
        .center()
        .child(what)
}

fn card(key: &'static str) -> El {
    col()
        .key(key)
        .px(size::CARD_PADDING)
        .pt(size::CARD_PADDING_TOP)
        .pb(size::CARD_PADDING)
        .radius(size::CARD_RADIUS)
        .fill(colour::card())
}

fn wide_button(key: &'static str, name: &'static str, main: bool) -> El {
    let (fill, pressed, ink) = if main {
        (
            colour::accent(),
            colour::accent_pressed(),
            colour::on_accent(),
        )
    } else {
        (colour::raised(), colour::raised_pressed(), colour::text())
    };
    row()
        .key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .w_full()
        .h(size::BUTTON)
        .radius(size::BUTTON / 2.0)
        .gap(size::BUTTON_GAP)
        .center()
        .fill(fill)
        .press_fill(pressed)
        .press_scale(motion::PRESSED)
        .child(text(name).font(type_::BUTTON).color(ink))
}

fn looking(width: f32) -> El {
    question(
        width,
        "looking",
        strings::LOOKING_FOR_SAVE,
        strings::LOOKING_FOR_SAVE_TEXT,
    )
    .transition(motion::fade())
    .child(
        wide_button(WITHOUT, strings::START_WITHOUT, false)
            .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::go_without)),
    )
}

/// The save of the server, or the moment that goes with it, before the game goes on.
fn offered(play: &Play, offer: &Offer, width: f32) -> El {
    let title = match (offer.newer.is_first, offer.newer.is_moment) {
        (true, false) => strings::FIRST_SAVE,
        (true, true) => strings::FIRST_MOMENT,
        (false, false) => strings::NEWER_SAVE,
        (false, true) => strings::NEWER_MOMENT,
    };
    let (opens, how) = if offer.newer.is_moment {
        ("opens-on-moment", strings::OPENS_ON_MOMENT)
    } else {
        ("opens-on-title", strings::OPENS_ON_TITLE)
    };
    let (words, stay) = if offer.is_first {
        (strings::FIRST_SAVE_TEXT, strings::START_WITHOUT)
    } else {
        (strings::NEWER_SAVE_TEXT, strings::STAY_HERE)
    };
    let (day, time) = moment(offer.newer.made);
    let goes = play.asked().is_some();
    let made = strings::made_there(&day, &time, &offer.newer.from);
    let mut card = question(width, "offered", title, made).transition(motion::rise());
    if offer.newer.has_unread {
        let words = text(strings::UNREAD_THERE).key("unread-save");
        card = card.child(words.font(type_::BODY).color(colour::text()).wrap());
    }
    card.child(
        text(how)
            .key(opens)
            .font(type_::BODY)
            .color(colour::text())
            .wrap(),
    )
    .child(text(words).font(type_::BODY).color(colour::dim()).wrap())
    .child(
        wide_button(
            TAKE,
            if goes {
                strings::GOING_BACK
            } else {
                strings::PLAY_FROM_IT
            },
            true,
        )
        .on_press(|s: &mut State, tx: &mut Tx| {
            let now = tx.clock();
            s.playing(tx, |play| play.take(now));
        }),
    )
    .child(
        wide_button(STAY, stay, false).on_press(|s: &mut State, tx: &mut Tx| {
            let now = tx.clock();
            s.playing(tx, |play| play.stay(now));
        }),
    )
}

fn question(width: f32, key: &'static str, title: &'static str, words: impl Into<String>) -> El {
    card(key)
        .w(width.min(size::SHEET) - 2.0 * size::MARGIN)
        .gap(size::BUTTON_GAP)
        .child(text(title).font(type_::SHELF).color(colour::text()))
        .child(
            text(words.into())
                .font(type_::BODY)
                .color(colour::dim())
                .wrap(),
        )
}

/// It did not start, or stopped by itself.
fn over_for_good(width: f32, title: &'static str, why: String) -> El {
    question(width, "failed", title, why).child(
        wide_button(BACK_TO_GAMES, strings::BACK_TO_GAMES, true)
            .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::leave)),
    )
}

fn instruction(case: Case) -> El {
    let words = match case {
        Case::FingerDown => strings::PLAY_MEASURE_FINGER,
        Case::NoTouch => strings::PLAY_MEASURE_NO_TOUCH,
        Case::DrawnOver => strings::PLAY_MEASURE_OVER,
    };
    card("instruction").child(text(words).font(type_::SHELF).color(colour::text()))
}

/// The three cases side by side, on one screen to capture.
fn figures(done: &[Figures], width: f32) -> El {
    type Line = (&'static str, fn(&Figures) -> String);
    const LINES: [Line; 9] = [
        (strings::MEASURE_SHOWN, |f| {
            shown(f, |pass| format!("{:.1}", pass.shown_per_second))
        }),
        (strings::MEASURE_MISSED, |f| {
            shown(f, |pass| format!("{:.1} %", pass.missed_percent))
        }),
        (strings::MEASURE_WORST, |f| {
            shown(f, |pass| strings::milliseconds(pass.worst))
        }),
        (strings::MEASURE_REPEATED, |f| {
            shown(f, |pass| pass.repeated.to_string())
        }),
        (strings::MEASURE_CORE, |f| format!("{:.1} ms", f.average)),
        (strings::MEASURE_CORE_MOST, |f| format!("{:.1} ms", f.most)),
        (strings::MEASURE_CORE_WORST, |f| {
            format!("{:.1} ms", f.worst)
        }),
        (strings::MEASURE_SKIPPED, |f| f.skipped.to_string()),
        (strings::MEASURE_CUTS, |f| f.cuts.to_string()),
    ];
    let whole = (width - 2.0 * size::CARD_MARGIN).min(size::SHEET) - 2.0 * size::CARD_PADDING;
    let column = (whole * 0.21).floor();
    let line = |name: &'static str, cells: Vec<String>, ink: Color| {
        row()
            .w_full()
            .py(3.0)
            .child(text(name).grow(1.0).font(type_::COVER).color(colour::dim()))
            .children(cells.into_iter().map(|cell| {
                row()
                    .w(column)
                    .justify_end()
                    .child(text(cell).font(type_::COVER).color(ink))
            }))
    };
    let heads = strings::PLAY_MEASURE_COLUMNS.map(str::to_owned).into();
    let pass = done.iter().find_map(|figures| figures.shown);
    card("figures")
        .w(whole + 2.0 * size::CARD_PADDING)
        .child(line(strings::MEASURE_TITLE, heads, colour::accent()))
        .children(
            LINES.map(|(name, cell)| line(name, done.iter().map(cell).collect(), colour::text())),
        )
        .children(pass.map(|pass| {
            text(strings::play_measure_conditions(pass.hz, pass.real_times))
                .py(size::BUTTON_GAP)
                .font(type_::COVER)
                .color(colour::dim())
                .wrap()
        }))
        .child(
            wide_button("close-figures", strings::MEASURE_CLOSE, false)
                .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::resume)),
        )
}

fn shown(figures: &Figures, say: impl Fn(&crate::measure::Pass) -> String) -> String {
    figures.shown.as_ref().map_or_else(|| "–".into(), say)
}
