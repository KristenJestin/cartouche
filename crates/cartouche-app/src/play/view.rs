//! What the play screen draws.

use cartouche_core::layout::{Button, Console, Part, Rect};
use rune::tok::TextStyle;
use rune::{
    BackGestureEvent, Color, Cx, Drag, El, Icon, ImageFilter, Phase, PhysicalInput, SurfaceFit,
    TouchEvent, TouchPhase, Tx, col, el, icon, row, text,
};

use super::measure::{Case, Figures};
use super::{Mode, Offer, Play};
use crate::controls::CHANGE_KEYS_IN_GAME;
use crate::home::State;
use crate::saves::SAVES_IN_GAME;
use crate::saves::list::moment;
use crate::strings;
use crate::theme::{colour, icon as icons, motion, size, type_};

pub(crate) const PLAY: &str = "play";
pub(crate) const RESUME: &str = "resume-game";
pub(crate) const RESET: &str = "reset-game";
pub(crate) const CANCEL_RESET: &str = "cancel-reset";
pub(crate) const TAKE: &str = "play-from-it";
pub(crate) const STAY: &str = "stay-here";
pub(crate) const WITHOUT: &str = "start-without";
pub(crate) const BACK_TO_GAMES: &str = "back-to-games";

pub(crate) fn play(play: &Play, cx: &Cx<State>) -> El {
    let window = cx.window_size();
    let safe = cx.safe_area();
    let scale = cx.env().scale;
    let mut screen = el()
        .key(PLAY)
        .absolute(0.0, 0.0)
        .size(window.0, window.1)
        .fill(colour::game())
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

    if let Some(console) = play.console {
        let fitted = play.place(console, window, safe);
        let unit = fitted
            .place(Part::Dpad)
            .map_or(1.0, |pad| pad.width / icons::DPAD.view);
        for (part, place) in &fitted.parts {
            screen = screen.child(match part {
                Part::Main | Part::Second => {
                    let at = play.shown_at(*part);
                    let place = on_pixels(*place, scale);
                    put(["top-screen", "bottom-screen"][at], place)
                        .fill(Color::BLACK)
                        .native_surface(&play.screens.0[at], SurfaceFit::Stretch)
                        .image_filter(ImageFilter::Nearest)
                }
                Part::Dpad => dpad(play, *place),
                Part::Button(button) => touch_button(play, *button, *place, unit),
                Part::Menu => {
                    drawing("menu", strings::MENU, &icons::MENU, *place).fill(colour::touch_menu())
                }
                Part::Swap => drawing("swap", strings::SWAP_SCREENS, &icons::SWAP, *place)
                    .fill(colour::touch_menu()),
            });
        }
    }

    if play.gamepad && play.console == Some(Console::Ds) {
        screen = screen.child(pointer(play));
    }

    if let Some(error) = play.failure() {
        let card = over_for_good(window.0, strings::GAME_FAILED, error.to_owned());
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
    match &play.mode {
        Mode::Playing => screen,
        Mode::Paused => screen.child(sheet(play, window, safe)),
        Mode::AskingReset => screen
            .child(veil(window))
            .child(over(window, ask_reset(play, window.0))),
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
fn on_pixels(place: Rect, scale: f32) -> Rect {
    let snap = |at: f32| (at * scale).round() / scale;
    let (x, y) = (snap(place.x), snap(place.y));
    Rect::new(x, y, snap(place.right()) - x, snap(place.bottom()) - y)
}

fn put(key: &'static str, place: Rect) -> El {
    el().key(key)
        .absolute(place.x, place.y)
        .size(place.width, place.height)
}

fn drawing(key: &'static str, name: &'static str, drawing: &'static Icon, place: Rect) -> El {
    let side = place.width.min(place.height);
    put(key, place)
        .role("button")
        .label(name)
        .radius(if place.width > place.height * 1.2 {
            side / 3.0
        } else {
            side / 2.0
        })
        .center()
        .child(icon(drawing, side * 0.46).color(colour::accent()))
}

/// What lights up over a button under a finger.
fn light(play: &Play, button: Button, place: Rect, radius: f32) -> El {
    el().absolute(0.0, 0.0)
        .size(place.width, place.height)
        .radius(radius)
        .fill(colour::touched())
        .live_opacity(play.lights.get(button))
}

fn touch_button(play: &Play, button: Button, place: Rect, unit: f32) -> El {
    let side = place.width.min(place.height);
    let is_face = matches!(button, Button::A | Button::B | Button::X | Button::Y);
    let of_name = if is_face { side / size::FACE } else { unit };
    let scaled = |style: TextStyle| TextStyle {
        size: style.size * of_name,
        line_height: style.line_height * of_name,
        ..style
    };
    let (key, name, style, radius) = match button {
        Button::A => ("a", "A", type_::TOUCH_FACE, side / 2.0),
        Button::B => ("b", "B", type_::TOUCH_FACE, side / 2.0),
        Button::X => ("x", "X", type_::TOUCH_FACE, side / 2.0),
        Button::Y => ("y", "Y", type_::TOUCH_FACE, side / 2.0),
        Button::L => (
            "l",
            "L",
            type_::TOUCH_SHOULDER,
            size::SHOULDER_RADIUS * unit,
        ),
        Button::R => (
            "r",
            "R",
            type_::TOUCH_SHOULDER,
            size::SHOULDER_RADIUS * unit,
        ),
        Button::Start => (
            "start",
            strings::START_BUTTON,
            type_::TOUCH_PILL,
            side / 2.0,
        ),
        // The directions are the d-pad's: a layout never holds them.
        _ => (
            "select",
            strings::SELECT_BUTTON,
            type_::TOUCH_PILL,
            side / 2.0,
        ),
    };
    put(key, place)
        .role("button")
        .label(name)
        .radius(radius)
        .fill(colour::touch())
        .center()
        .child(light(play, button, place, radius))
        .child(text(name).font(scaled(style)).color(colour::touch_name()))
}

fn dpad(play: &Play, place: Rect) -> El {
    let whole = |drawing: &'static Icon| icon(drawing, place.width).absolute(0.0, 0.0);
    let arrow = |drawing: &'static Icon, button| {
        // Dim at rest, and whole under a finger.
        [
            whole(drawing).color(colour::text().alpha(0.55)),
            whole(drawing)
                .color(colour::text())
                .live_opacity(play.lights.get(button)),
        ]
    };
    put("dpad", place)
        .child(whole(&icons::DPAD).color(colour::touch()))
        .children(arrow(&icons::UP, Button::Up))
        .children(arrow(&icons::DOWN, Button::Down))
        .children(arrow(&icons::LEFT, Button::Left))
        .children(arrow(&icons::RIGHT, Button::Right))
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

fn title_line(play: &Play) -> El {
    let (width, height) = size::MENU_PICTURE;
    // Of a DS game, the screen that is on top.
    let picture = el()
        .key("paused-on")
        .size(width, height)
        .radius(size::BADGE_EDGE)
        .fill(Color::BLACK)
        .native_surface(&play.screens.0[0], SurfaceFit::Stretch)
        .image_filter(ImageFilter::Nearest);
    row()
        .key("game-title")
        .items_center()
        .min_w(0.0)
        .px(size::BUTTON_GAP / 2.0)
        .gap(size::COVER_GAP)
        .on_press(|s: &mut State, tx: &mut Tx| {
            let now = tx.clock();
            s.playing(tx, |play| play.title_pressed(now));
        })
        .child(picture)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(strings::PAUSED)
                        .font(type_::SHELF)
                        .color(colour::text()),
                )
                .child(
                    text(play.title.clone())
                        .font(type_::DETAIL)
                        .color(colour::dim())
                        .truncate(),
                ),
        )
}

/// A drawing over a word.
fn cell(key: &'static str, word: &'static str, drawing: &'static Icon) -> El {
    col()
        .key(key)
        .role("button")
        .label(word)
        .focusable(true)
        .grow(1.0)
        .flex_basis(0.0)
        .h(size::MENU_CELL)
        .gap(size::BADGE_EDGE)
        .radius(size::MENU_RADIUS)
        .center()
        .fill(colour::raised())
        .press_fill(colour::raised_pressed())
        .press_scale(motion::PRESSED)
        .child(icon(drawing, size::ICON).color(colour::text()))
        .child(text(word).font(type_::COUNT).color(colour::text()))
}

/// A drawing, a word, and what it does to the game.
fn line(
    key: &'static str,
    word: &'static str,
    detail: &'static str,
    drawing: &'static Icon,
    ink: Color,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(format!("{word}, {detail}"))
        .focusable(true)
        .h(size::MENU_LINE)
        .px(size::CARD_PADDING_TOP)
        .gap(size::CARD_PADDING_TOP)
        .radius(size::MENU_RADIUS)
        .items_center()
        .hover_fill(colour::raised())
        .press_fill(colour::raised())
        .child(icon(drawing, size::ICON).color(ink))
        .child(text(word).grow(1.0).font(type_::MENU_LINE).color(ink))
        .child(text(detail).font(type_::BODY).color(colour::dim()))
}

/// The menu of the game, over its last picture. On a phone on its side it goes in width: it never
/// scrolls.
fn sheet(play: &Play, window: (f32, f32), [top, right, bottom, left]: [f32; 4]) -> El {
    let is_low = window.1 - top - bottom < size::MENU_TALL;
    let resume = row()
        .key(RESUME)
        .role("button")
        .label(strings::RESUME_GAME)
        .focusable(true)
        .h(size::MENU_LINE)
        .gap(size::BUTTON_GAP)
        .radius(size::MENU_RADIUS)
        .center()
        .fill(colour::accent())
        .press_fill(colour::accent_pressed())
        .press_scale(motion::PRESSED)
        .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::resume))
        .child(icon(&icons::PLAY, size::PLAY_ICON).color(colour::on_accent()))
        .child(
            text(strings::RESUME_GAME)
                .font(type_::MENU_LINE)
                .color(colour::on_accent()),
        );
    let cells = row()
        .key("menu-cells")
        .w_full()
        .gap(size::MENU_GAP)
        .child(
            cell("snapshot", strings::SNAPSHOT, &icons::CAMERA)
                .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::snapshot)),
        )
        .child(
            cell(SAVES_IN_GAME, strings::SAVES, &icons::CLOCK)
                .on_press(|s: &mut State, tx: &mut Tx| s.open_saves_in_game(tx)),
        )
        .child(
            cell(CHANGE_KEYS_IN_GAME, strings::KEYS_CELL, &icons::KEYS)
                .label(strings::CHANGE_KEYS)
                .on_press(|s: &mut State, tx: &mut Tx| s.open_keys(tx)),
        );
    let reset = line(
        RESET,
        strings::RESET,
        strings::RESET_ASKS,
        &icons::RESET,
        colour::text(),
    )
    .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::ask_reset));
    let leave = line(
        "leave-game",
        strings::LEAVE_GAME,
        strings::LEAVE_KEEPS,
        &icons::POWER,
        colour::quit(),
    )
    .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::leave));
    let title = title_line(play);
    // The same lines in both shapes: the focus stays where it is when the phone is turned.
    let half = |el: El| el.grow(1.0).flex_basis(0.0).min_w(0.0);
    let lines = if is_low {
        [
            row().children([half(title), half(resume)]),
            cells,
            row().children([half(reset), half(leave)]),
        ]
    } else {
        [
            col().children([title.w_full(), resume.w_full()]),
            cells,
            col().children([reset.w_full(), leave.w_full()]),
        ]
    };
    let [first, cells, last] = lines;
    let widest = if is_low { size::MENU_WIDE } else { size::SHEET };
    let handle = el()
        .size(size::HANDLE.0, size::HANDLE.1)
        .radius(size::HANDLE.1 / 2.0)
        .fill(colour::handle());
    let content = col()
        .key("sheet")
        .w((window.0 - left - right).min(widest))
        .px(size::SHEET_PADDING)
        .pt(size::BUTTON_GAP)
        .pb(bottom + size::SHEET_BOTTOM)
        .gap(size::MENU_GAP)
        .items_center()
        .corners([size::SHEET_RADIUS, size::SHEET_RADIUS, 0.0, 0.0])
        .fill(colour::card())
        .transition(motion::rise())
        .child(handle)
        .child(first.key("menu-first").w_full().gap(size::COVER_GAP))
        .child(cells)
        .child(last.key("menu-last").w_full());
    col()
        .key("pause")
        .absolute(0.0, 0.0)
        .size(window.0, window.1)
        .fill(colour::veil())
        .transition(motion::fade())
        .justify_end()
        .items_center()
        .child(content)
}

/// Before the game starts again from its beginning.
fn ask_reset(play: &Play, width: f32) -> El {
    let goes = play.asked().is_some();
    question(
        width,
        "ask-reset",
        strings::RESET_TITLE,
        strings::RESET_TEXT,
    )
    .child(
        wide_button(
            "do-reset",
            if goes {
                strings::RESETTING
            } else {
                strings::RESET
            },
            true,
        )
        .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::reset)),
    )
    .child(
        wide_button(CANCEL_RESET, strings::CANCEL, false)
            .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::back)),
    )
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
