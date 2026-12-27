//! What the screen of the saves draws.

use std::rc::Rc;

use cartouche_core::{Entry, EntryId, Kind, Listed};
use rune::{
    Align, BackGestureEvent, Color, El, GridSection, GridSectionItem, ImageFilter, ScrollPos,
    ScrollSpec, Span, SurfaceFit, Tx, col, el, icon, rich, row, text,
};

use super::list::{Row, Rows, key_of};
use super::{Doing, GRID, IMPORT, LIST, Saves};
use crate::home::State;
use crate::strings;
use crate::theme::{colour, icon as icons, motion, size, type_};
use crate::view::{bar, icon_button};

/// The button of an entry.
pub(crate) fn go_key(id: &EntryId) -> String {
    format!("go-{id}")
}

pub(crate) fn export_key(id: &EntryId) -> String {
    format!("export-{id}")
}

/// `window`: without what the system covers. `bottom`: what a list leaves free under its end.
pub(crate) fn saves(saves: &Saves, window: (f32, f32), bottom: f32) -> El {
    saves.window.set(window);
    let screen = col()
        .key("saves-screen")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .transition(motion::fade())
        .on_escape(|s: &mut State, tx: &mut Tx| s.back_from_saves(tx))
        // The game beneath hears Android's back too, unless it is taken here.
        .on_back_gesture(|s: &mut State, event: BackGestureEvent, tx: &mut Tx| {
            if matches!(event, BackGestureEvent::Committed) {
                s.back_from_saves(tx);
            }
            true
        })
        .child(head(saves))
        .children(saves.said.as_deref().map(said));
    let Some(rows) = &saves.rows else {
        // The time to read the list, or why it cannot be, said above.
        return screen;
    };
    let promise = lines_above(rows);
    if rows.all.is_empty() {
        return screen.child(promise).child(empty());
    }
    screen.child(
        col()
            .key(LIST)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .on_scroll_offset_state(|s: &mut State, at: ScrollPos, tx: &mut Tx| {
                s.saves_scrolled(at, tx);
            })
            .child(
                col()
                    .w_full()
                    .pb(bottom)
                    .child(promise)
                    .child(grid(rows, window.0)),
            ),
    )
}

fn head(saves: &Saves) -> El {
    let back = icon_button("back", strings::BACK, &icons::BACK)
        .on_press(|s: &mut State, tx: &mut Tx| s.back_from_saves(tx));
    let names = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            text(strings::SAVES)
                .font(type_::SHELF)
                .color(colour::text()),
        )
        .child(
            text(saves.title.clone())
                .key("saves-of")
                .font(type_::COVER)
                .color(colour::dim())
                .truncate(),
        );
    let words = match saves.doing {
        Some(Doing::Importing) => strings::IMPORTING,
        Some(Doing::Exporting) => strings::EXPORTING,
        _ => strings::IMPORT,
    };
    let import = pill(IMPORT, words, colour::raised(), colour::raised_pressed())
        .label(strings::IMPORT_SAVE)
        .on_press(|s: &mut State, tx: &mut Tx| s.pick_save(tx))
        .child(text(words).font(type_::GO_BACK).color(colour::text()));
    bar()
        .pl(size::MARGIN - size::BAR_TOP)
        .pr(size::CARD_MARGIN)
        .gap(size::PILL_EDGE)
        .child(back)
        .child(names)
        .child(import)
}

/// As high as a finger needs.
fn pill(key: impl Into<String>, name: &str, fill: Color, pressed: Color) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(name.to_owned())
        .focusable(true)
        .h(size::TOUCH)
        .px(size::CARD_PADDING_TOP)
        .gap(size::BADGE_EDGE)
        .radius(size::TOUCH / 2.0)
        .center()
        .fill(fill)
        .press_fill(pressed)
        .press_scale(motion::PRESSED)
}

/// Out of the scroll: what came of a press is seen wherever the list is.
fn said(words: &str) -> El {
    row()
        .key("saves-said")
        .w_full()
        .px(size::MARGIN)
        .pb(size::BUTTON_GAP)
        .transition(motion::rise())
        .child(
            text(words.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .font(type_::BODY)
                .color(colour::text())
                .wrap(),
        )
}

/// The promise, and what the player should know of these saves.
fn lines_above(rows: &Rows) -> El {
    let words = format!(
        "{}{}",
        strings::NOTHING_ERASED,
        strings::NOTHING_ERASED_TEXT
    );
    let promise = row()
        .key("promise")
        .w_full()
        .px(size::CARD_PADDING_TOP)
        .py(size::CARD_PADDING_TOP)
        .gap(size::BUTTON_GAP)
        .radius(size::MENU_RADIUS)
        .fill(colour::promise())
        .child(icon(&icons::SHIELD, size::PLAY_ICON).color(colour::accent()))
        .child(
            rich(
                words,
                vec![Span::new(0, strings::NOTHING_ERASED.len()).weight(700.0)],
            )
            .grow(1.0)
            .min_w(0.0)
            .font(type_::BODY)
            .color(colour::on_promise())
            .wrap(),
        );
    let line = |key: &'static str, words: String| {
        text(words)
            .key(key)
            .w_full()
            .px(size::BUTTON_GAP / 2.0)
            .font(type_::BODY)
            .color(colour::game_save())
            .wrap()
    };
    let reminder = rows
        .should_save
        .then(|| line("save-in-game", strings::SAVE_IN_GAME.into()));
    let trouble = rows.trouble.as_deref();
    col()
        .w_full()
        .px(size::CARD_MARGIN)
        .gap(size::BUTTON_GAP)
        .child(promise)
        .children(reminder)
        .children(trouble.map(|why| line("not-listed", strings::not_listed(why))))
}

fn empty() -> El {
    col()
        .key("no-saves")
        .w_full()
        .grow(1.0)
        .center()
        .px(size::MARGIN)
        .child(
            text(strings::NO_SAVES_TITLE)
                .font(type_::TITLE)
                .color(colour::text()),
        )
        .child(
            text(strings::NO_SAVES_TEXT)
                .mt(4.0)
                .font(type_::BODY)
                .color(colour::dim())
                .align(Align::Center)
                .wrap(),
        )
}

/// How many entries a line has, and how wide they are.
fn columns(width: f32) -> (usize, f32) {
    let inside = (width - 2.0 * size::CARD_MARGIN).max(1.0);
    let columns = ((inside + size::ENTRY_GAP) / (size::ENTRY_WIDTH + size::ENTRY_GAP)).floor();
    let columns = columns.max(1.0);
    let width = (inside - (columns - 1.0) * size::ENTRY_GAP) / columns;
    (columns as usize, width.floor())
}

fn grid(rows: &Rc<Rows>, width: f32) -> El {
    let (columns, width) = columns(width);
    // Where each day starts in the list.
    let starts: Rc<Vec<usize>> = Rc::new(
        rows.days
            .iter()
            .scan(0, |next, (_, count)| {
                let start = *next;
                *next += count;
                Some(start)
            })
            .collect(),
    );
    let sections = rows
        .days
        .iter()
        .map(|(_, count)| GridSection::new(*count).header_height(size::DAY));
    let (named, shown) = (rows.clone(), rows.clone());
    let named_starts = starts.clone();
    col()
        .key(GRID)
        .w_full()
        .px(size::CARD_MARGIN)
        .gap(size::ENTRY_GAP)
        .focus_group()
        .virtual_grid_sections(
            sections,
            (width, size::ENTRY),
            move |_: &State, item| match item {
                GridSectionItem::Header(day) => format!("day-{}", named.days[day].0).into(),
                GridSectionItem::Tile { section, index } => {
                    named.all[named_starts[section] + index].key().into()
                }
            },
            move |s: &State, item| match item {
                GridSectionItem::Header(day) => heading(&shown.days[day].0),
                GridSectionItem::Tile { section, index } => {
                    let row = &shown.all[starts[section] + index];
                    s.saves.as_ref().map_or_else(el, |saves| match &row.listed {
                        Listed::Entry(entry) => one(saves, &shown, row, entry, width),
                        Listed::Unreadable { .. } => unreadable(width),
                    })
                }
            },
        )
        .virtual_grid_cols(columns)
}

fn heading(day: &str) -> El {
    row()
        .w_full()
        .h(size::DAY)
        .px(size::BUTTON_GAP / 2.0)
        .items_end()
        .child(text(day.to_owned()).font(type_::COUNT).color(colour::dim()))
}

fn tile(width: f32) -> El {
    row()
        .size(width, size::ENTRY)
        .px(size::ENTRY_PADDING)
        .py(size::ENTRY_PADDING)
        .gap(size::COVER_GAP)
        .radius(size::MENU_RADIUS)
}

fn one(saves: &Saves, rows: &Rows, row_: &Row, entry: &Entry, width: f32) -> El {
    let is_here = rows.resumes.as_ref() == Some(&entry.id);
    let (picture_width, picture_height) = size::ENTRY_PICTURE;
    let mut picture = el()
        .size(picture_width, picture_height)
        .radius(size::BADGE_EDGE)
        .fill(colour::raised());
    if let Some(pixels) = saves.pictures.as_ref().and_then(|all| all.get(&entry.id)) {
        picture = picture.child(
            el().key("picture")
                .absolute(0.0, 0.0)
                .size(picture_width, picture_height)
                .radius(size::BADGE_EDGE)
                .pixels_fit(&pixels, SurfaceFit::Fill)
                .image_filter(ImageFilter::Nearest)
                .transition(motion::fade()),
        );
    }

    let kind = strings::entry_kind(entry);
    let ink = match entry.kind {
        Kind::Save => colour::game_save(),
        Kind::Snapshot => colour::snapshot(),
    };
    let first = row()
        .gap(size::ENTRY_GAP)
        .items_baseline()
        .child(
            text(row_.time.clone())
                .font(type_::TIME)
                .color(colour::text()),
        )
        .child(text(kind).font(type_::COUNT).color(ink));
    let cause = if is_here {
        strings::WHERE_YOU_ARE.into()
    } else {
        strings::entry_cause(entry)
    };

    let to = (!is_here).then(|| entry.id.clone());
    let goes = matches!(&saves.doing, Some(Doing::GoingBack(id)) if *id == to);
    let (fill, pressed, ink) = if is_here {
        (
            colour::accent(),
            colour::accent_pressed(),
            colour::on_accent(),
        )
    } else {
        (colour::raised(), colour::raised_pressed(), colour::text())
    };
    let (words, name) = if is_here {
        (strings::RESUME, strings::RESUME.to_owned())
    } else {
        (strings::GO_BACK_HERE, strings::go_back_to(&row_.time, kind))
    };
    let drawing = (is_here && !goes).then(|| icon(&icons::PLAY, size::BADGE_ICON).color(ink));
    let go = pill(go_key(&entry.id), &name, fill, pressed)
        .on_press(move |s: &mut State, tx: &mut Tx| s.go_back(to.clone(), tx))
        .children(drawing)
        .child(
            text(if goes { strings::GOING_BACK } else { words })
                .font(type_::GO_BACK)
                .color(ink),
        );
    // A snapshot is of use to this app only.
    let export = (entry.kind == Kind::Save).then(|| {
        let id = entry.id.clone();
        icon_button("export", strings::EXPORT_SAVE, &icons::EXPORT)
            .key(export_key(&id))
            .hover_fill(colour::raised())
            .on_press(move |s: &mut State, tx: &mut Tx| s.pick_export(id.clone(), tx))
    });

    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(first)
        .child(
            text(cause)
                .mt(size::PILL_EDGE)
                .font(type_::DETAIL)
                .color(colour::dim())
                .truncate(),
        )
        .child(
            row()
                .mt(size::ENTRY_GAP)
                .gap(size::ENTRY_GAP)
                .child(go)
                .children(export),
        );
    let tile = tile(width).key(key_of(&entry.id));
    if is_here {
        tile.border(1.5, colour::outline())
    } else {
        tile.fill(colour::card())
    }
    .child(picture)
    .child(words)
}

/// It is there, and cannot be used: the core's reason is of no help to a player.
fn unreadable(width: f32) -> El {
    tile(width).fill(colour::card()).child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .child(
                text(strings::UNREADABLE_ENTRY)
                    .font(type_::TIME)
                    .color(colour::dim()),
            )
            .child(
                text(strings::UNREADABLE_WHY)
                    .mt(size::PILL_EDGE)
                    .font(type_::DETAIL)
                    .color(colour::dim())
                    .max_lines(4),
            ),
    )
}
