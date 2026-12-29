//! What the play screen draws.

use cartouche_core::layout::{Console, Fitted, Hold, Part, Rect};
use rune::{
    BackGestureEvent, Color, Drag, El, ImageFilter, Phase, PhysicalInput, SurfaceFit, TouchEvent,
    TouchPhase, Tx, col, el, row, text,
};

use super::measure::{Case, Figures};
use super::menu::{self, Room};
use super::{Asked, Mode, Offer, Play};
use crate::brush::{Brush, Button, Grid, HIGH};
use crate::home::{Screen, State};
use crate::pages::Window;
use crate::passage::Passage;
use crate::saves::list::moment;
use crate::sprites::Mark;
use crate::stage::{Scene, Stage, Subjects};
use crate::strings;
use crate::theme::{colour, motion, size, type_};

pub(crate) const PLAY: &str = "play";
/// The page over a game whose save is looked for.
const LOOKING: &str = "looking";
pub(crate) const TAKE: &str = "play-from-it";
pub(crate) const STAY: &str = "stay-here";
pub(crate) const WITHOUT: &str = "start-without";
pub(crate) const BACK_TO_GAMES: &str = "back-to-games";

/// `passage`: the game comes, or goes.
pub(crate) fn play(s: &State, play: &Play, whole: &Window, passage: Option<&Passage>) -> El {
    let (window, scale) = (whole.layout.window, whole.layout.scale);
    let safe = whole.safe;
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
        screen = screen.fill(colour::rgb(play.palette.around));
    }
    let room = Room {
        window,
        covered: safe,
        brush: Brush {
            grid: Grid::new(window, scale),
            palette: play.palette,
            sheet: &play.sheet,
            focused: s.focused.as_deref(),
            presses: &s.presses,
        },
    };
    let stage = Stage {
        window: whole,
        brush: room.brush,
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
                screen = screen.child(play.touched(room.brush, *part, *place));
            }
        }
        placed = Some((fitted, hold));
    }

    if play.gamepad && play.console == Some(Console::Ds) && !has_menu {
        screen = screen.child(pointer(play));
    }

    if let Some(error) = play.failure() {
        let page = over_for_good(s, play, &stage, strings::GAME_FAILED, error.to_owned());
        return screen.child(page);
    }
    if let Some(why) = play.stopped() {
        let why = strings::stopped_by_itself(why);
        let page = over_for_good(s, play, &stage, strings::GAME_STOPPED, why);
        return screen.child(page);
    }
    if let (Some(passage), true) = (passage, is_seen) {
        if let (true, Some((fitted, hold))) = (has_menu, &placed) {
            screen = screen.child(play.menu(&room, *hold, fitted));
        }
        return passage.over_game(screen, room.brush.grid.unit);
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
        Mode::Looking => screen.child(looking(s, play, &stage)),
        Mode::Offered(offer) => screen.child(offered(s, play, offer, &stage)),
        Mode::Leaving => screen.child(veil(window)),
        Mode::Measuring(measure) => match (measure.says(), measure.case) {
            (Some(case), _) => {
                screen.child(over(window, instruction(play, case, stage.brush)).inert())
            }
            // What this case is about: a card over the game, the whole time.
            (None, Case::DrawnOver) => {
                screen.child(over(window, instruction(play, Case::DrawnOver, stage.brush)).inert())
            }
            _ => screen,
        },
        Mode::Measured(done) => screen.child(over(window, figures(play, &stage, done))),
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
    let grid = room.brush.grid;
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
        .map(|(place, ends)| room.brush.seam(place, false, ends, play.palette.mid))
        .collect()
}

/// The stylus of the right stick.
fn pointer(play: &Play) -> El {
    let ink = colour::rgb(play.palette.ink);
    el().key("pointer")
        .absolute(0.0, 0.0)
        .size(size::POINTER, size::POINTER)
        .radius(size::POINTER / 2.0)
        .fill(ink.alpha(0.35))
        .border(2.0, ink)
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

/// A plate over the game, for the hidden measures.
fn plate(play: &Play, key: &'static str) -> El {
    col()
        .key(key)
        .px(16.0)
        .py(14.0)
        .fill(colour::rgb(play.palette.around))
}

/// The game itself, where nothing better shows what is said.
fn game(s: &State, play: &Play) -> Subjects {
    Subjects::Game(s.played_subject(play))
}

/// A page that takes the place of the game until it is answered.
fn asks(
    s: &State,
    stage: &Stage,
    key: &'static str,
    of: Subjects,
    title: &str,
    words: Vec<(&'static str, String, Color)>,
    buttons: Vec<Button>,
) -> El {
    let wide = stage.words();
    let high = |words: &str, font| rune::text::measure(words, &[], font, Some(wide)).1;
    let title_font = type_::title(stage.window.layout.scale);
    let lines = words
        .iter()
        .map(|(_, words, _)| high(words, stage.brush.words()) + 8.0);
    let needs =
        high(title, title_font) + lines.sum::<f32>() + 18.0 + buttons.len() as f32 * (HIGH + 12.0);
    // While it waits, and not while the player is asked.
    let goes_back = |play: &Play| play.asked() == Some(Asked::GoBack);
    let waits = key == LOOKING || matches!(&s.screen, Screen::Play(play) if goes_back(play));
    let words = col()
        .key("words")
        .child(stage.title(title))
        .children(
            words
                .into_iter()
                .map(|(key, words, ink)| stage.line(words, ink).key(key).mt(8.0)),
        )
        .child(stage.buttons(buttons, stage.words()).mt(18.0));
    stage.scene(
        s,
        Scene {
            key,
            head: None,
            upright: Some(of.clone()),
            beside: of,
            needs,
            words,
            logo: waits.then_some(&s.large_logo),
        },
    )
}

fn looking(s: &State, play: &Play, stage: &Stage) -> El {
    let without = Button::new(WITHOUT, Mark::Play, strings::START_WITHOUT, |s, tx| {
        s.playing(tx, Play::go_without);
    });
    let words = (
        "why",
        strings::LOOKING_FOR_SAVE_TEXT.into(),
        colour::words_dim(),
    );
    let of = game(s, play);
    let title = strings::LOOKING_FOR_SAVE;
    asks(s, stage, LOOKING, of, title, vec![words], vec![without])
}

/// The save of the server, or the moment that goes with it, before the game goes on.
fn offered(s: &State, play: &Play, offer: &Offer, stage: &Stage) -> El {
    let newer = &offer.newer;
    let title = match (newer.is_first, newer.is_moment) {
        (true, false) => strings::FIRST_SAVE,
        (true, true) => strings::FIRST_MOMENT,
        (false, false) => strings::NEWER_SAVE,
        (false, true) => strings::NEWER_MOMENT,
    };
    let (opens, how) = if newer.is_moment {
        ("opens-on-moment", strings::OPENS_ON_MOMENT)
    } else {
        ("opens-on-title", strings::OPENS_ON_TITLE)
    };
    let (kept, stay) = if offer.is_first {
        (strings::FIRST_SAVE_TEXT, strings::START_WITHOUT)
    } else {
        (strings::NEWER_SAVE_TEXT, strings::STAY_HERE)
    };
    let (day, time) = moment(newer.made);
    let made = strings::made_there(&day, &time, &newer.from);
    let mut words = vec![("made", made, colour::words_dim())];
    if newer.has_unread {
        words.push((
            "unread-save",
            strings::UNREAD_THERE.into(),
            colour::warning(),
        ));
    }
    words.push((opens, how.into(), colour::words()));
    words.push(("kept", kept.into(), colour::words_dim()));
    let goes = play.asked().is_some();
    let take = if goes {
        strings::GOING_BACK
    } else {
        strings::PLAY_FROM_IT
    };
    let take = Button {
        is_off: goes,
        ..Button::new(TAKE, Mark::Play, take, |s, tx| {
            let now = tx.clock();
            s.playing(tx, |play| play.take(now));
        })
        .main()
    };
    let stay = Button::new(STAY, Mark::Here, stay, |s, tx| {
        let now = tx.clock();
        s.playing(tx, |play| play.stay(now));
    });
    // Where the player is here is not what is offered: its picture would mislead.
    let of = match play.offered_picture() {
        Some(pixels) => Subjects::Moment(pixels),
        None => Subjects::Game(s.played_subject(play).without_picture()),
    };
    asks(s, stage, "offered", of, title, words, vec![take, stay])
}

/// It did not start, or stopped by itself.
fn over_for_good(s: &State, play: &Play, stage: &Stage, title: &str, why: String) -> El {
    let back = Button::new(
        BACK_TO_GAMES,
        Mark::Back,
        strings::BACK_TO_GAMES,
        |s, tx| {
            s.playing(tx, Play::leave);
        },
    );
    let words = ("why", why, colour::words_dim());
    let of = game(s, play);
    asks(
        s,
        stage,
        "failed",
        of,
        title,
        vec![words],
        vec![back.main()],
    )
}

fn instruction(play: &Play, case: Case, brush: Brush) -> El {
    let words = match case {
        Case::FingerDown => strings::PLAY_MEASURE_FINGER,
        Case::NoTouch => strings::PLAY_MEASURE_NO_TOUCH,
        Case::DrawnOver => strings::PLAY_MEASURE_OVER,
    };
    plate(play, "instruction").child(text(words).font(brush.words()).color(colour::words()))
}

/// The three cases side by side, on one screen to capture.
fn figures(play: &Play, stage: &Stage, done: &[Figures]) -> El {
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
    let whole = (stage.window.layout.window.0 - 64.0).min(388.0);
    let column = (whole * 0.21).floor();
    let line = |name: &'static str, cells: Vec<String>, ink: Color| {
        row()
            .w_full()
            .py(3.0)
            .child(
                text(name)
                    .grow(1.0)
                    .font(stage.brush.words())
                    .color(colour::words_dim()),
            )
            .children(cells.into_iter().map(|cell| {
                row()
                    .w(column)
                    .justify_end()
                    .child(text(cell).font(stage.brush.words()).color(ink))
            }))
    };
    let heads = strings::PLAY_MEASURE_COLUMNS.map(str::to_owned).into();
    let pass = done.iter().find_map(|figures| figures.shown);
    let close = Button::new(
        "close-figures",
        Mark::Done,
        strings::MEASURE_CLOSE,
        |s, tx| {
            s.playing(tx, Play::resume);
        },
    );
    let brush = stage.brush;
    let side = (brush.grid.dots(whole), brush.grid.dots(HIGH));
    plate(play, "figures")
        .w(whole + 32.0)
        .child(line(
            strings::MEASURE_TITLE,
            heads,
            colour::rgb(play.palette.ink),
        ))
        .children(
            LINES.map(|(name, cell)| line(name, done.iter().map(cell).collect(), colour::words())),
        )
        .children(pass.map(|pass| {
            text(strings::play_measure_conditions(pass.hz, pass.real_times))
                .py(10.0)
                .font(stage.brush.words())
                .color(colour::words_dim())
                .wrap()
        }))
        .child(brush.button(close, side, (0.0, 0.0)))
}

fn shown(figures: &Figures, say: impl Fn(&crate::measure::Pass) -> String) -> String {
    figures.shown.as_ref().map_or_else(|| "–".into(), say)
}
