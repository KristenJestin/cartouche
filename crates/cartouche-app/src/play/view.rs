//! What the play screen draws.

use cartouche_core::layout::{Button, Console, Part, Rect};
use rune::tok::TextStyle;
use rune::{
    BackGestureEvent, Color, Cx, Drag, El, Icon, ImageFilter, Phase, PhysicalInput, SurfaceFit,
    TouchEvent, TouchPhase, Tx, col, el, icon, row, text,
};

use super::measure::{Case, Figures};
use super::{Mode, Play};
use crate::controls::CHANGE_KEYS_IN_GAME;
use crate::home::State;
use crate::strings;
use crate::theme::{colour, icon as icons, motion, size, type_};

pub(crate) const PLAY: &str = "play";
pub(crate) const RESUME: &str = "resume-game";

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
        return screen.child(over(window, failed(error)));
    }
    match &play.mode {
        Mode::Playing => screen,
        Mode::Paused => screen.child(sheet(play, window, safe)),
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

/// The pause: a way back to the game and a way out. The game's menu (#8) goes here, between the
/// two.
fn sheet(play: &Play, window: (f32, f32), [_, _, bottom, _]: [f32; 4]) -> El {
    let title = col()
        .key("game-title")
        .w_full()
        .pb(size::CARD_PADDING_TOP)
        .on_press(|s: &mut State, tx: &mut Tx| {
            let now = tx.clock();
            s.playing(tx, |play| play.title_pressed(now));
        })
        .child(
            text(strings::PAUSED)
                .font(type_::SHELF)
                .color(colour::text()),
        )
        .child(
            text(play.title.clone())
                .font(type_::BODY)
                .color(colour::dim())
                .truncate(),
        );
    let content = col()
        .key("sheet")
        .w(window.0.min(size::SHEET))
        .px(size::CARD_PADDING)
        .pt(size::MARGIN)
        .pb(bottom + size::MARGIN)
        .gap(size::BUTTON_GAP)
        .corners([size::SHEET_RADIUS, size::SHEET_RADIUS, 0.0, 0.0])
        .fill(colour::card())
        .transition(motion::rise())
        .child(title)
        .child(
            wide_button(RESUME, strings::RESUME_GAME, true)
                .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::resume)),
        )
        .child(
            wide_button(CHANGE_KEYS_IN_GAME, strings::CHANGE_KEYS, false)
                .on_press(|s: &mut State, tx: &mut Tx| s.open_keys(tx)),
        )
        .child(
            wide_button("leave-game", strings::LEAVE_GAME, false)
                .on_press(|s: &mut State, tx: &mut Tx| s.playing(tx, Play::leave)),
        );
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

fn failed(error: &str) -> El {
    card("failed")
        .w(size::SHEET - 2.0 * size::MARGIN)
        .gap(size::BUTTON_GAP)
        .child(
            text(strings::GAME_FAILED)
                .font(type_::SHELF)
                .color(colour::text()),
        )
        .child(
            text(error.to_owned())
                .font(type_::BODY)
                .color(colour::dim())
                .wrap(),
        )
        .child(
            wide_button("back-to-games", strings::BACK_TO_GAMES, true)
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
