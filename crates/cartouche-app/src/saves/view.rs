//! What the screen of the saves draws: the list, and one moment of it that is chosen, open in its
//! place on a phone held upright, large beside the list elsewhere.

use std::rc::Rc;

use cartouche_core::layout::Rect;
use cartouche_core::{Entry, EntryId, Kind, Listed};
use rune::{BackGestureEvent, El, GrowthSpec, ScrollPos, ScrollSpec, Tx, col, el, row, text};

use super::list::{Line, Row, Rows, key_of};
use super::{DAYS, Doing, GRID, IMPORT, LIST, Saves};
use crate::brush::{Brush, Button, HIGH};
use crate::home::State;
use crate::layout::Shape;
use crate::pages::Window;
use crate::sprites::Mark;
use crate::stage::{End, Stage, Subjects, line};
use crate::strings;
use crate::theme::{colour, motion, type_};

/// The button of the chosen entry.
pub(crate) fn go_key(id: &EntryId) -> String {
    format!("go-{id}")
}

pub(crate) fn export_key(id: &EntryId) -> String {
    format!("export-{id}")
}

/// The days are above the list, or beside it, from this many entries on.
const LONG: usize = 13;
/// Between two entries.
const GAP: f32 = 4.0;
/// The name of a day.
const DAY: f32 = 36.0;
/// The place of a day among the others.
const TAB: f32 = 48.0;
/// The days beside the list.
const RAIL: f32 = 86.0;

/// How the screen is cut in this window.
#[derive(Clone, Copy)]
struct Cut {
    /// Where the list starts, and how wide it is.
    left: f32,
    list: f32,
    /// An entry, and its picture at the right.
    row: f32,
    picture: f32,
    /// The chosen one, open in the list. `None`: it is beside it.
    open: Option<f32>,
}

/// Of an open entry, the picture and the words; its buttons are under.
const OPEN: f32 = 144.0;

impl Cut {
    fn new(stage: &Stage, has_days: bool) -> Cut {
        let (width, _) = stage.window.layout.window;
        let days = if has_days { RAIL } else { 0.0 };
        let safe = stage.window.safe;
        let snap = |points: f32| stage.brush.grid.snap(points);
        match stage.window.layout.shape {
            Shape::Portrait => Cut {
                left: safe[3],
                list: width - safe[3] - safe[1],
                row: 76.0,
                picture: snap((width - safe[3] - safe[1]) * 0.54),
                open: Some(OPEN + 8.0 + stage.brush.grid.whole(HIGH) + 14.0),
            },
            Shape::Landscape => Cut {
                left: stage.side() + days - 12.0,
                list: snap((width * 0.37).clamp(236.0, 330.0)),
                row: 60.0,
                picture: 108.0,
                open: None,
            },
            Shape::Wide => Cut {
                left: stage.side() + days - 12.0,
                list: 380.0,
                row: 76.0,
                picture: 150.0,
                open: None,
            },
        }
    }

    /// From the start of an entry to its words.
    fn inside(&self) -> f32 {
        if self.open.is_some() { 16.0 } else { 12.0 }
    }

    fn height(&self, rows: &Rows, at: usize, chosen: Option<&EntryId>) -> f32 {
        match rows.line(at) {
            Line::Day(_) => DAY,
            Line::Entry(row) => match (&row.listed, self.open) {
                (Listed::Entry(entry), Some(open)) if Some(&entry.id) == chosen => open + GAP,
                (Listed::Entry(_), _) => self.row + GAP,
                // Its words are all there is of it.
                (Listed::Unreadable { .. }, _) => 118.0,
            },
        }
    }
}

pub(crate) fn saves(s: &State, saves: &Saves, window: &Window, brush: Brush) -> El {
    let stage = Stage { window, brush };
    let (width, height) = window.layout.window;
    saves.window.set((width, height));
    let screen = stage
        .screen("saves-screen")
        .on_escape(|s: &mut State, tx: &mut Tx| s.back_from_saves(tx))
        // The game beneath hears Android's back too, unless it is taken here.
        .on_back_gesture(|s: &mut State, event: BackGestureEvent, tx: &mut Tx| {
            if matches!(event, BackGestureEvent::Committed) {
                s.back_from_saves(tx);
            }
            true
        });
    let days = saves.rows.as_ref().filter(|rows| has_days(rows));
    let cut = Cut::new(&stage, days.is_some());
    let is_beside = cut.open.is_none();
    let has_moment = is_beside && saves.rows.as_ref().is_some_and(|rows| !rows.all.is_empty());
    // What is above the list keeps its place while the list moves.
    let (left, wide) = if has_moment {
        (cut.left + 12.0, cut.list - 24.0)
    } else {
        let side = stage.side();
        (side, width - side - window.safe[1] - 16.0)
    };
    let mut column = col()
        .absolute(left, 0.0)
        .size(wide, height)
        .pt(window.safe[0] + 6.0)
        .child(head(saves, &stage, wide))
        .children(saves.said.as_deref().map(|words| said(words, wide)));
    let Some(rows) = &saves.rows else {
        // The time to read the list, or why it cannot be, said above.
        return screen.child(column);
    };
    if rows.all.is_empty() {
        return screen.child(
            column
                .child(lines_above(rows, wide))
                .child(empty(&stage, wide)),
        );
    }
    let chosen = saves.chosen();
    if !is_beside {
        column = column.children(days.map(|rows| tabs(saves, rows, &stage)));
    }
    let list = col()
        .key(LIST)
        .w(cut.list)
        .ml(cut.left - left)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(|s: &mut State, at: ScrollPos, tx: &mut Tx| {
            s.saves_scrolled(at, tx);
        })
        .child(
            col()
                .w(cut.list)
                .pb(window.bottom)
                .child(lines_above(rows, wide).ml(left - cut.left))
                .child(entries(rows, cut, chosen.cloned())),
        );
    let moment = has_moment
        .then(|| rows.entry(chosen?))
        .flatten()
        .map(|row| {
            let x = cut.left + cut.list + 12.0;
            beside(
                s,
                saves,
                rows,
                row,
                &stage,
                Rect::new(x, 0.0, width - x, height),
            )
        });
    let rail = days.filter(|_| is_beside).map(|rows| {
        tabs(saves, rows, &stage)
            .absolute(stage.side() - 12.0, window.safe[0] + 6.0)
            .size(RAIL, height - window.safe[0] - 6.0)
    });
    // From the left to the right, for the keyboard and a reader.
    screen
        .children(rail)
        .child(column.child(list))
        .children(moment)
}

fn has_days(rows: &Rows) -> bool {
    rows.all.len() >= LONG && rows.days.len() > 1
}

fn head(saves: &Saves, stage: &Stage, width: f32) -> El {
    let words = match saves.doing {
        Some(Doing::Importing) => strings::IMPORTING,
        Some(Doing::Exporting) => strings::EXPORTING,
        _ => strings::IMPORT,
    };
    let import = Button {
        label: Some(strings::IMPORT_SAVE.into()),
        is_off: matches!(saves.doing, Some(Doing::Importing | Doing::Exporting)),
        ..Button::new(IMPORT, Mark::Import, words, |s, tx| s.pick_save(tx))
    };
    let side = stage.brush.grid.whole(48.0);
    let import = stage.brush.button(
        import,
        (stage.brush.grid.whole(stage.brush.least(words) + 4.0), side),
        (0.0, 0.0),
    );
    let names = col().child(stage.title(strings::SAVES).max_lines(1)).child(
        text(saves.title.clone())
            .key("saves-of")
            .font(type_::HINT)
            .color(colour::words_dim())
            .truncate(),
    );
    stage.head(
        |s: &mut State, tx: &mut Tx| s.back_from_saves(tx),
        Some(names),
        Some(import),
        width,
    )
}

/// Out of the scroll: what came of a press is seen wherever the list is.
fn said(words: &str, width: f32) -> El {
    row()
        .key("saves-said")
        .w(width)
        .pt(4.0)
        .pb(10.0)
        .transition(motion::rise())
        .child(
            text(words.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .font(type_::LINE_SMALL)
                .color(colour::words())
                .wrap(),
        )
}

/// The promise, and what the player should know of these saves.
fn lines_above(rows: &Rows, width: f32) -> El {
    let promise = format!(
        "{}{}",
        strings::NOTHING_ERASED,
        strings::NOTHING_ERASED_TEXT
    );
    let line = |key: &'static str, words: String, ink| {
        text(words)
            .key(key)
            .w(width)
            .font(type_::HINT)
            .color(ink)
            .wrap()
    };
    let reminder = rows.should_save.then(|| {
        let words = strings::SAVE_IN_GAME.into();
        line("save-in-game", words, colour::warning())
    });
    let trouble = rows.trouble.as_deref().map(|why| {
        let words = strings::not_listed(why);
        line("not-listed", words, colour::warning())
    });
    col()
        .w(width)
        .pt(4.0)
        .gap(8.0)
        .child(line("promise", promise, colour::words_dim()))
        .children(reminder)
        .children(trouble)
}

fn empty(stage: &Stage, width: f32) -> El {
    col()
        .key("no-saves")
        .w(width)
        .pt(28.0)
        .child(
            text(strings::NO_SAVES_TITLE)
                .font(type_::HEAD)
                .color(colour::words()),
        )
        .child(
            line(strings::NO_SAVES_TEXT, colour::words_dim())
                .mt(4.0)
                .max_w(stage.words().max(320.0)),
        )
}

/// A long list goes to any of its days at one press.
fn tabs(saves: &Saves, rows: &Rows, stage: &Stage) -> El {
    let is_upright = stage.is_upright();
    let shown = saves.day.get().min(rows.days.len() - 1);
    let one = |(at, (day, count)): (usize, &(String, usize))| {
        let is_shown = at == shown;
        let ink = if is_shown {
            colour::words()
        } else {
            colour::words_dim()
        };
        let bar = el().fill(if is_shown { ink } else { ink.alpha(0.0) });
        let bar = if is_upright {
            bar.pin(Some(0.0), None, Some(0.0), Some(2.0)).h(3.0)
        } else {
            bar.pin(Some(0.0), Some(8.0), None, Some(8.0)).w(3.0)
        };
        col()
            .key(day_tab(at))
            .role("button")
            .label(strings::day_of(day, *count))
            .focusable(true)
            .min_w(TAB)
            .h(TAB)
            .px(8.0)
            .justify_center()
            .press_offset(0.0, 1.0)
            .on_press(move |s: &mut State, tx: &mut Tx| s.show_day(at, tx))
            .child(
                text(strings::short_day(day))
                    .font(type_::SAID)
                    .color(ink)
                    .max_lines(1),
            )
            .child(text(count.to_string()).font(type_::HINT).color(ink))
            .child(bar)
    };
    let all = rows.days.iter().enumerate().map(one);
    if is_upright {
        let (width, _) = stage.window.layout.window;
        col()
            .key(DAYS)
            .w(width - stage.side())
            .h(TAB + 4.0)
            .scroll_x()
            .child(row().ml(-8.0).children(all))
    } else {
        col()
            .key(DAYS)
            .scroll(ScrollSpec::default())
            .child(col().w(RAIL).pb(stage.window.bottom).children(all))
    }
}

pub(crate) fn day_tab(at: usize) -> String {
    format!("to-day-{at}")
}

fn entries(rows: &Rc<Rows>, cut: Cut, chosen: Option<EntryId>) -> El {
    let count = rows.lines();
    let (named, sized, shown) = (rows.clone(), rows.clone(), rows.clone());
    let version = (
        Rc::as_ptr(rows) as usize,
        chosen.as_ref().map(ToString::to_string),
        cut.row.to_bits(),
        cut.open.map(f32::to_bits),
    );
    let of_size = chosen.clone();
    col()
        .key(GRID)
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            cut.row + GAP,
            move |_: &State, at| match named.line(at) {
                Line::Day(day) => day_key(day).into(),
                Line::Entry(row) => row.key().into(),
            },
            move |s: &State, at| {
                let line = match shown.line(at) {
                    Line::Day(day) => heading(&shown.days[day], cut),
                    Line::Entry(row) => {
                        let one = s.saves.as_ref().map_or_else(el, |saves| match &row.listed {
                            Listed::Entry(entry) => {
                                one(s, saves, &shown, (row, entry), cut, chosen.as_ref())
                            }
                            Listed::Unreadable { .. } => unreadable(cut),
                        });
                        col().w_full().child(one)
                    }
                };
                line.h(cut.height(&shown, at, chosen.as_ref()))
            },
        )
        .virtual_row_heights(move |_: &State, at| cut.height(&sized, at, of_size.as_ref()))
        .virtual_row_heights_version(version)
}

/// By its rank: saves that came late bring the same day a second time.
pub(crate) fn day_key(day: usize) -> String {
    format!("day-{day}")
}

fn heading((day, _): &(String, usize), cut: Cut) -> El {
    row()
        .w_full()
        .px(cut.inside())
        .pb(6.0)
        .items_end()
        .child(text(day.clone()).font(type_::SAID).color(colour::words()))
}

/// What an entry is, and why it was made.
fn says(rows: &Rows, entry: &Entry) -> (&'static str, String) {
    let cause = if rows.resumes.as_ref() == Some(&entry.id) {
        strings::WHERE_YOU_ARE.into()
    } else {
        strings::entry_cause(entry)
    };
    (strings::entry_kind(entry), cause)
}

fn picture_of(saves: &Saves, entry: &Entry) -> Option<Subjects> {
    let pictures = saves.pictures.as_ref()?;
    pictures.get(&entry.id).map(Subjects::Moment)
}

/// It may have come without a picture: the game says at least which one it is, and not where the
/// player left it, which is another moment.
fn shown(saves: &Saves, entry: &Entry) -> Subjects {
    let game = || Subjects::Game(saves.subject.clone().without_picture());
    picture_of(saves, entry).unwrap_or_else(game)
}

fn one(
    s: &State,
    saves: &Saves,
    rows: &Rows,
    (listed, entry): (&Row, &Entry),
    cut: Cut,
    chosen: Option<&EntryId>,
) -> El {
    let Some(window) = s.window() else {
        return el();
    };
    let stage = Stage {
        window: &window,
        brush: s.brush(saves.palette),
    };
    let is_chosen = chosen == Some(&entry.id);
    if let (true, Some(_)) = (is_chosen, cut.open) {
        return open(s, saves, rows, (listed, entry), cut, &stage);
    }
    let (kind, cause) = says(rows, entry);
    let ground = if is_chosen {
        saves.palette.mid
    } else {
        saves.palette.ground
    };
    let x = cut.list - cut.picture;
    let picture = picture_of(saves, entry).map(|of| {
        let place = Rect::new(x, 0.0, cut.picture, cut.row);
        stage.picture(s, &of, place, &[]).children(stage.ends(
            (cut.picture, cut.row),
            14,
            ground,
            &[End::Left],
        ))
    });
    let id = entry.id.clone();
    let words = [kind.to_owned(), cause.clone()].map(|words| {
        text(words)
            .font(type_::HINT)
            .color(colour::words_dim())
            .truncate()
    });
    // A lying phone has less room: the cause is said beside the list.
    let count = if cut.row < 70.0 { 1 } else { 2 };
    let mut line = el()
        .key(key_of(&entry.id))
        .role("button")
        .label(strings::entry_line(&listed.time, kind, &cause))
        .focusable(true)
        .focus_ring(2.0, -2.0, colour::words())
        .w_full()
        .h(cut.row)
        .press_offset(0.0, 1.0)
        .on_press(move |s: &mut State, tx: &mut Tx| s.choose_save(&id, tx))
        .children(picture)
        .child(
            col()
                .absolute(cut.inside(), 0.0)
                .size(x - cut.inside() + 10.0, cut.row)
                .justify_center()
                .inert()
                .child(
                    text(listed.time.clone())
                        .font(type_::MAIN)
                        .color(colour::words()),
                )
                .children(words.into_iter().take(count)),
        );
    if is_chosen {
        line = line.fill(colour::rgb(ground));
    }
    line
}

/// The time of the chosen entry, what it is, and its buttons.
fn details(rows: &Rows, listed: &Row, entry: &Entry) -> El {
    let (kind, cause) = says(rows, entry);
    col()
        .child(
            text(listed.time.clone())
                .font(type_::MAIN_WIDE)
                .color(colour::words()),
        )
        .child(
            text(kind)
                .font(type_::LINE_SMALL)
                .color(colour::words())
                .wrap(),
        )
        .child(
            text(cause)
                .font(type_::LINE_SMALL)
                .color(colour::words_dim())
                .max_lines(3),
        )
}

/// To go back to it, and to take it out of the app. `width`: `None` for as wide as they need.
fn buttons(saves: &Saves, rows: &Rows, of: (&Row, &Entry), brush: Brush, width: f32) -> El {
    let (listed, entry) = of;
    let is_here = rows.resumes.as_ref() == Some(&entry.id);
    let to = (!is_here).then(|| entry.id.clone());
    let goes = matches!(&saves.doing, Some(Doing::GoingBack(id)) if *id == to);
    let kind = strings::entry_kind(entry);
    let (mark, words, label) = if is_here {
        (Mark::Play, strings::RESUME, strings::RESUME.to_owned())
    } else {
        let label = strings::go_back_to(&listed.time, kind);
        (Mark::Restart, strings::GO_BACK_HERE, label)
    };
    let words = if goes { strings::GOING_BACK } else { words };
    let go = Button {
        label: Some(label),
        is_off: goes,
        ..Button::new(go_key(&entry.id), mark, words, move |s, tx| {
            s.go_back(to.clone(), tx);
        })
        .main()
    };
    let high = brush.grid.whole(HIGH);
    // A snapshot is of use to this app only.
    let export = (entry.kind == Kind::Save).then(|| {
        let id = entry.id.clone();
        let button = Button::new(
            export_key(&id),
            Mark::Export,
            strings::EXPORT_SAVE,
            move |s, tx| s.pick_export(id.clone(), tx),
        );
        brush.button(button.alone(), (high, high), (0.0, 0.0))
    });
    let left = width - export.as_ref().map_or(0.0, |_| high + 10.0);
    let wide = brush.grid.whole(left);
    row()
        .gap(10.0)
        .child(brush.button(go, (wide, high), (0.0, 0.0)))
        .children(export)
}

/// The chosen one, in the list.
fn open(s: &State, saves: &Saves, rows: &Rows, of: (&Row, &Entry), cut: Cut, stage: &Stage) -> El {
    let (listed, entry) = of;
    let width = cut.list * 0.6;
    let x = stage.brush.grid.snap(cut.list - width);
    let place = Rect::new(x, 0.0, cut.list - x, OPEN);
    let picture = stage.picture(s, &shown(saves, entry), place, &[End::Left, End::Bottom]);
    el().key(key_of(&entry.id))
        .w_full()
        .h(cut.open.unwrap_or_default())
        .child(picture)
        .child(
            col()
                .absolute(cut.inside(), 0.0)
                .size(x - cut.inside() + 6.0, OPEN)
                .justify_center()
                .child(details(rows, listed, entry)),
        )
        .child(
            buttons(saves, rows, of, stage.brush, cut.list - 2.0 * cut.inside())
                .absolute(cut.inside(), OPEN + 8.0),
        )
}

/// The chosen one, beside the list: large, with its buttons under the other thumb.
fn beside(s: &State, saves: &Saves, rows: &Rows, listed: &Row, stage: &Stage, place: Rect) -> El {
    let Listed::Entry(entry) = &listed.listed else {
        return el();
    };
    let right = stage.window.safe[1] + if stage.window.is_wide() { 36.0 } else { 20.0 };
    let foot = 92.0 + stage.window.under() * 0.5;
    let high = stage.brush.grid.whole(place.height - foot);
    let of = shown(saves, entry);
    let picture = stage.picture(
        s,
        &of,
        Rect::new(0.0, 0.0, place.width, high),
        &[End::Left, End::Bottom],
    );
    let words = strings::GO_BACK_HERE;
    let room = place.width - 12.0 - right;
    let most = stage.brush.wanted(words) + stage.brush.grid.whole(HIGH) + 10.0;
    el().key("moment")
        .absolute(place.x, 0.0)
        .size(place.width, place.height)
        .child(picture)
        .child(
            row()
                .absolute(12.0, high + 4.0)
                .w(room)
                .gap(12.0)
                .items_center()
                .justify_between()
                .child(details(rows, listed, entry).grow(1.0).min_w(0.0))
                .child(buttons(
                    saves,
                    rows,
                    (listed, entry),
                    stage.brush,
                    most.min(room * 0.62),
                )),
        )
}

/// It is there, and cannot be used: the core's reason is of no help to a player.
fn unreadable(cut: Cut) -> El {
    col()
        .w_full()
        .px(cut.inside())
        .pt(8.0)
        .child(
            text(strings::UNREADABLE_ENTRY)
                .font(type_::MAIN)
                .color(colour::words_dim()),
        )
        .child(
            text(strings::UNREADABLE_WHY)
                .font(type_::HINT)
                .color(colour::words_dim())
                .max_lines(4),
        )
}
