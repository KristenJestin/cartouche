//! What the screen of the saves draws: the list, and one moment of it that is chosen, open in its
//! place on a phone held upright, large beside the list elsewhere.

use std::rc::Rc;

use cartouche_core::layout::Rect;
use cartouche_core::{Entry, EntryId, Kind, Listed};
use rune::tok::TextStyle;
use rune::{BackGestureEvent, El, GrowthSpec, ScrollPos, ScrollSpec, Tx, col, el, row, text};

use super::list::{Line, Row, Rows, key_of};
use super::{DAYS, Doing, GRID, IMPORT, LIST, Saves};
use crate::brush::{Brush, Button, HIGH, pressable};
use crate::home::State;
use crate::layout::Shape;
use crate::logo;
use crate::pages::Window;
use crate::palette::Palette;
use crate::sprites::Mark;
use crate::stage::{End, Stage, Subjects};
use crate::strings;
use crate::theme::{colour, motion, size, type_};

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
/// How high a day among the others is, in squares of the words.
const TAB: f32 = 40.0;

/// How the screen is cut in this window.
#[derive(Clone, Copy)]
struct Cut {
    /// Where the list starts, and how wide it is.
    left: f32,
    list: f32,
    /// Of the words.
    line: f32,
    /// An entry, and its picture at the right.
    row: f32,
    picture: f32,
    /// The picture and the words of the chosen one, open in the list. `None`: it is beside it.
    open: Option<f32>,
    /// Its buttons, under.
    foot: f32,
}

/// As wide as the longest name of a day needs.
fn tab_width(brush: &Brush, rows: &Rows) -> f32 {
    let names = rows.days.iter().map(|(day, _)| strings::short_day(day));
    let needs = names.map(|name| brush.needs(&Button::word("", name, |_, _| {})));
    needs.fold(size::TOUCH, f32::max)
}

/// The days beside the list, with what is around them.
fn rail(brush: &Brush, rows: &Rows) -> f32 {
    tab_width(brush, rows) + 24.0
}

/// The time of an entry, larger.
fn time_font(brush: &Brush) -> TextStyle {
    type_::head(brush.grid.scale)
}

impl Cut {
    fn new(stage: &Stage, days: Option<&Rc<Rows>>) -> Cut {
        let (width, _) = stage.window.layout.window;
        let days = days.map_or(0.0, |rows| rail(&stage.brush, rows));
        let safe = stage.window.safe;
        let snap = |points: f32| stage.brush.grid.snap(points);
        let line = stage.brush.words().line_height;
        let row = |lines: f32| snap(f32::max(lines * line + 12.0, 60.0));
        match stage.window.layout.shape {
            Shape::Portrait => Cut {
                left: safe[3],
                list: width - safe[3] - safe[1],
                line,
                row: row(3.0),
                picture: snap((width - safe[3] - safe[1]) * 0.46),
                open: Some(snap(time_font(&stage.brush).line_height + 5.0 * line + 8.0)),
                foot: 8.0 + stage.brush.grid.dots(HIGH) + 14.0,
            },
            Shape::Landscape => Cut {
                left: stage.side() + days - 12.0,
                list: snap((width * 0.37).clamp(236.0, 330.0)),
                line,
                row: row(2.0),
                picture: 108.0,
                open: None,
                foot: 0.0,
            },
            Shape::Wide => Cut {
                left: stage.side() + days - 12.0,
                list: f32::max(380.0, 230.0 * stage.brush.grid.dot),
                line,
                row: row(3.0),
                picture: 150.0,
                open: None,
                foot: 0.0,
            },
        }
    }

    /// From the start of an entry to its words.
    fn inside(&self) -> f32 {
        if self.open.is_some() { 16.0 } else { 12.0 }
    }

    fn height(&self, rows: &Rows, at: usize, chosen: Option<&EntryId>) -> f32 {
        match rows.line(at) {
            Line::Day(_) => self.line + 14.0,
            Line::Entry(row) => match (&row.listed, self.open) {
                (Listed::Entry(entry), Some(open)) if Some(&entry.id) == chosen => {
                    open + self.foot + GAP
                }
                (Listed::Entry(_), _) => self.row + GAP,
                // Its words are all there is of it.
                (Listed::Unreadable { .. }, _) => 6.0 * self.line + 16.0,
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
    let cut = Cut::new(&stage, days);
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
        .children(saves.said.as_deref().map(|words| said(words, wide, &stage)));
    let Some(rows) = &saves.rows else {
        // The time to read the list, or why it cannot be, said above.
        return screen.child(column);
    };
    if rows.all.is_empty() {
        return screen.child(
            column
                .child(lines_above(rows, wide, &stage))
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
                .child(lines_above(rows, wide, &stage).ml(left - cut.left))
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
            .size(rail(&stage.brush, rows), height - window.safe[0] - 6.0)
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
    let side = stage.brush.grid.dots(48.0);
    // The names come first: the icon says it too.
    let wide = stage.brush.needs(&import);
    let title = type_::title(stage.window.layout.scale);
    let names = [(strings::SAVES, title), (&saves.title, stage.brush.words())]
        .map(|(words, font)| rune::text::measure(words, &[], font, None).0);
    let fits = side + wide + 24.0 + names[0].max(names[1]) <= width;
    let (import, wide) = if fits {
        (import, wide)
    } else {
        let import = Button {
            mark: Some(Mark::Get),
            ..import.alone()
        };
        (import, side)
    };
    let import = stage.brush.button(import, (wide, side), (0.0, 0.0));
    let names = col().child(stage.title(strings::SAVES).max_lines(1)).child(
        text(saves.title.clone())
            .key("saves-of")
            .font(stage.brush.words())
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
fn said(words: &str, width: f32, stage: &Stage) -> El {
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
                .font(stage.brush.words())
                .color(colour::words())
                .wrap(),
        )
}

/// The promise, and what the player should know of these saves.
fn lines_above(rows: &Rows, width: f32, stage: &Stage) -> El {
    let promise = format!(
        "{}{}",
        strings::NOTHING_ERASED,
        strings::NOTHING_ERASED_TEXT
    );
    let line = |key: &'static str, words: String, ink| {
        text(words)
            .key(key)
            .w(width)
            .font(stage.brush.words())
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
                .font(type_::head(stage.window.layout.scale))
                .color(colour::words()),
        )
        .child(
            stage
                .line(strings::NO_SAVES_TEXT, colour::words_dim())
                .mt(4.0)
                .max_w(stage.words().max(320.0)),
        )
}

/// A long list goes to any of its days at one press.
fn tabs(saves: &Saves, rows: &Rows, stage: &Stage) -> El {
    let brush = stage.brush;
    let shown = saves.day.get().min(rows.days.len() - 1);
    let high = TAB * brush.grid.dot;
    let least = if stage.is_upright() {
        size::TOUCH
    } else {
        tab_width(&brush, rows)
    };
    let one = |(at, (day, count)): (usize, &(String, usize))| {
        let button = Button {
            label: Some(strings::day_of(day, *count)),
            under: Some(count.to_string()),
            is_main: at == shown,
            ..Button::word(day_tab(at), strings::short_day(day), move |s, tx| {
                s.show_day(at, tx);
            })
        };
        let wide = brush.needs(&button).max(least);
        brush.button(button, (wide, high), (0.0, 0.0))
    };
    let all = rows.days.iter().enumerate().map(one);
    if stage.is_upright() {
        let (width, _) = stage.window.layout.window;
        // Room around the first one for its ring, which the scroll would cut.
        let around = 7.0 * brush.grid.dot;
        col()
            .key(DAYS)
            .ml(-around)
            .w(width - stage.side() + around)
            .h(high + 2.0 * around)
            .scroll_x()
            .child(row().px(around).py(around).gap(8.0).children(all))
    } else {
        col().key(DAYS).scroll(ScrollSpec::default()).child(
            col()
                .w(rail(&brush, rows))
                .pt(8.0)
                .pl(12.0)
                .gap(8.0)
                .pb(stage.window.bottom)
                .children(all),
        )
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
                    Line::Day(day) => heading(s, &shown.days[day], cut),
                    Line::Entry(row) => {
                        let one = s.saves.as_ref().map_or_else(el, |saves| match &row.listed {
                            Listed::Entry(entry) => {
                                one(s, saves, &shown, (row, entry), cut, chosen.as_ref())
                            }
                            Listed::Unreadable { .. } => unreadable(s, cut),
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

fn words_of(s: &State) -> TextStyle {
    s.brush(Palette::house()).words()
}

/// By its rank: its name changes at midnight.
pub(crate) fn day_key(day: usize) -> String {
    format!("day-{day}")
}

fn heading(s: &State, (day, _): &(String, usize), cut: Cut) -> El {
    row()
        .w_full()
        .px(cut.inside())
        .pb(6.0)
        .items_end()
        .child(text(day.clone()).font(words_of(s)).color(colour::words()))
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
    let picture = picture_of(saves, entry);
    let end = if picture.is_some() {
        x + 10.0
    } else {
        cut.list - 12.0
    };
    let picture = picture.map(|of| {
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
            .font(stage.brush.words())
            .color(colour::words_dim())
            .truncate()
    });
    // A lying phone has less room: the cause is said beside the list.
    let count = if stage.window.layout.shape == Shape::Landscape {
        1
    } else {
        2
    };
    let key = key_of(&entry.id);
    let lower = stage.brush.lower(&key);
    let mut line = el()
        .key(key.clone())
        .role("button")
        .label(strings::entry_line(&listed.time, kind, &cause))
        .focusable(true)
        .focus_ring(2.0, -2.0, colour::words())
        .w_full()
        .h(cut.row)
        .children(picture)
        .child(
            col()
                .absolute(cut.inside(), lower)
                .size(end - cut.inside(), cut.row)
                .justify_center()
                .inert()
                .child(
                    text(listed.time.clone())
                        .font(stage.brush.words())
                        .color(colour::words()),
                )
                .children(words.into_iter().take(count)),
        );
    if is_chosen {
        line = line.fill(colour::rgb(ground));
    }
    pressable(line, key, Rc::new(move |s, tx| s.choose_save(&id, tx)))
}

/// The time of the chosen entry, what it is, and its buttons.
fn details(rows: &Rows, listed: &Row, entry: &Entry, brush: &Brush) -> El {
    let (kind, cause) = says(rows, entry);
    col()
        .child(
            text(listed.time.clone())
                .font(time_font(brush))
                .color(colour::words()),
        )
        .child(text(kind).font(brush.words()).color(colour::words()).wrap())
        .child(
            text(cause)
                .font(brush.words())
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
    let high = brush.grid.dots(HIGH);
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
    let wide = brush.grid.dots(left);
    row()
        .gap(10.0)
        .child(brush.button(go, (wide, high), (0.0, 0.0)))
        .children(export)
}

/// The logo on the picture of the chosen one, while the game goes there.
fn over(s: &State, saves: &Saves, stage: &Stage, size: (f32, f32)) -> Option<El> {
    let goes = saves.is_moving();
    goes.then(|| logo::over(&s.large_logo, stage.brush.grid, size))
}

/// The chosen one, in the list.
fn open(s: &State, saves: &Saves, rows: &Rows, of: (&Row, &Entry), cut: Cut, stage: &Stage) -> El {
    let (listed, entry) = of;
    let high = cut.open.unwrap_or_default();
    let width = cut.list * 0.6;
    let x = stage.brush.grid.snap(cut.list - width);
    let place = Rect::new(x, 0.0, cut.list - x, high);
    let picture = stage.picture(s, &shown(saves, entry), place, &[End::Left, End::Bottom]);
    let picture = picture.children(over(s, saves, stage, (cut.list - x, high)));
    el().key(key_of(&entry.id))
        .w_full()
        .h(high + cut.foot)
        .child(picture)
        .child(
            col()
                .absolute(cut.inside(), 0.0)
                .size(x - cut.inside() + 6.0, high)
                .justify_center()
                .child(details(rows, listed, entry, &stage.brush)),
        )
        .child(
            buttons(saves, rows, of, stage.brush, cut.list - 2.0 * cut.inside())
                .absolute(cut.inside(), high + 8.0),
        )
}

/// The chosen one, beside the list: large, with its buttons under the other thumb.
fn beside(s: &State, saves: &Saves, rows: &Rows, listed: &Row, stage: &Stage, place: Rect) -> El {
    let Listed::Entry(entry) = &listed.listed else {
        return el();
    };
    let brush = &stage.brush;
    let right = stage.window.safe[1] + if stage.window.is_wide() { 36.0 } else { 20.0 };
    let room = place.width - 12.0 - right;
    let most = brush.wanted(strings::GO_BACK_HERE) + brush.grid.dots(HIGH) + 10.0;
    let (kind, cause) = says(rows, entry);
    let measure = |words: &str, width| rune::text::measure(words, &[], brush.words(), width);
    let words = measure(kind, None).0.max(measure(&cause, None).0);
    let line = brush.words().line_height;
    let under = stage.window.under() * 0.5;
    // The words beside the buttons, or above them.
    let is_beside = words + 14.0 + most <= room;
    let foot = if is_beside {
        f32::max(time_font(brush).line_height + 2.0 * line, HIGH)
    } else {
        time_font(brush).line_height + measure(&cause, Some(room)).1 + 6.0 + HIGH
    };
    let high = brush.grid.whole(place.height - foot - 8.0 - under);
    let of = shown(saves, entry);
    let picture = stage.picture(
        s,
        &of,
        Rect::new(0.0, 0.0, place.width, high),
        &[End::Left, End::Bottom],
    );
    let picture = picture.children(over(s, saves, stage, (place.width, high)));
    let buttons = buttons(saves, rows, (listed, entry), stage.brush, most.min(room));
    let foot = if is_beside {
        row()
            .gap(12.0)
            .items_center()
            .justify_between()
            .child(details(rows, listed, entry, brush).grow(1.0).min_w(0.0))
            .child(buttons)
    } else {
        let time = text(listed.time.clone())
            .font(time_font(brush))
            .color(colour::words());
        let kind = text(kind).font(brush.words()).color(colour::words());
        let cause = text(cause)
            .font(brush.words())
            .color(colour::words_dim())
            .wrap();
        col()
            .child(row().gap(10.0).items_baseline().child(time).child(kind))
            .child(cause)
            .child(buttons.mt(6.0))
    };
    el().key("moment")
        .absolute(place.x, 0.0)
        .size(place.width, place.height)
        .child(picture)
        .child(foot.absolute(12.0, high + 4.0).w(room))
}

/// It is there, and cannot be used: the core's reason is of no help to a player.
fn unreadable(s: &State, cut: Cut) -> El {
    col()
        .w_full()
        .px(cut.inside())
        .pt(8.0)
        .child(
            text(strings::UNREADABLE_ENTRY)
                .font(words_of(s))
                .color(colour::words_dim()),
        )
        .child(
            text(strings::UNREADABLE_WHY)
                .font(words_of(s))
                .color(colour::words_dim())
                .max_lines(5),
        )
}
