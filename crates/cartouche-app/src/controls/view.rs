//! The screen that changes the keys: a gamepad or the keyboard at the top, then a line per button
//! of the console.

use cartouche_core::layout::Button;
use cartouche_input::{Action, Of};
use rune::{BackGestureEvent, El, PhysicalInput, ScrollSpec, Sequence, Tx, col, row, text};

use super::KeysScreen;
use crate::home::State;
use crate::strings;
use crate::theme::{colour, icon as icons, motion, size, type_};
use crate::view::{bar, icon_button};

pub(crate) fn row_key(action: Action) -> String {
    format!("key-{}", action.name())
}

pub(crate) fn change_keys() -> El {
    icon_button(super::CHANGE_KEYS, strings::CHANGE_KEYS, &icons::KEYS)
        .on_press(|s: &mut State, tx: &mut Tx| s.open_keys(tx))
}

/// `width`: of the window, without what the system covers.
pub(crate) fn keys(s: &State, screen: &KeysScreen, width: f32, bottom: f32) -> El {
    let controls = &s.controls;
    let devices = controls.devices();
    let back = icon_button("back", strings::BACK, &icons::BACK)
        .on_press(|s: &mut State, tx: &mut Tx| s.back_from_keys(tx));
    let title = text(strings::KEYS_TITLE)
        .font(type_::SHELF)
        .color(colour::text());

    let line = |words: &'static str| {
        text(words)
            .w_full()
            .font(type_::BODY)
            .color(colour::dim())
            .wrap()
    };
    let mut page = col()
        .key("keys-page")
        .w_full()
        .child(line(strings::KEYS_TEXT));
    page = if devices.len() > 1 {
        page.child(
            row()
                .key("devices")
                .w_full()
                .flex_wrap()
                .mt(size::CARD_PADDING)
                .gap(size::BUTTON_GAP)
                .children(devices.into_iter().enumerate().map(|(at, (of, name))| {
                    let is_shown = of == screen.of;
                    device(at, of, &name, is_shown)
                })),
        )
    } else {
        page.child(line(strings::NO_GAMEPAD).mt(size::BUTTON_GAP))
    };

    let inside = (width - 2.0 * size::MARGIN).min(if width >= size::TWO_COLUMNS {
        2.0 * size::PAGE
    } else {
        size::PAGE
    });
    let columns = if width >= size::TWO_COLUMNS { 2 } else { 1 };
    let all: Vec<_> = controls.store.keys(&screen.of).all().collect();
    // Two by two, line after line: a gamepad and a reader go through them in this order.
    page = page.child(
        col()
            .key("actions")
            .w_full()
            .mt(size::CARD_PADDING)
            .gap(size::BUTTON_GAP)
            .children(all.chunks(columns).enumerate().map(|(at, line)| {
                let width = (inside - (columns - 1) as f32 * size::BUTTON_GAP) / columns as f32;
                let one =
                    |(action, keys): &(Action, &[String])| one(s, screen, *action, keys).w(width);
                row()
                    .key(format!("line-{at}"))
                    .gap(size::BUTTON_GAP)
                    .children(line.iter().map(one))
            })),
    );
    if controls.store.is_changed(&screen.of) {
        page = page.child(
            row()
                .key("default-keys")
                .role("button")
                .label(strings::DEFAULT_KEYS)
                .focusable(true)
                .w_full()
                .h(size::BUTTON)
                .mt(size::MARGIN)
                .radius(size::BUTTON / 2.0)
                .center()
                .fill(colour::raised())
                .press_fill(colour::raised_pressed())
                .press_scale(motion::PRESSED)
                .on_press(|s: &mut State, tx: &mut Tx| s.default_keys(tx))
                .child(
                    text(strings::DEFAULT_KEYS)
                        .font(type_::BUTTON)
                        .color(colour::text()),
                ),
        );
    }

    col()
        .key("keys-screen")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .transition(motion::fade())
        .on_escape(|s: &mut State, tx: &mut Tx| s.back_from_keys(tx))
        // The game beneath hears Android's back too, unless it is taken here.
        .on_back_gesture(|s: &mut State, event: BackGestureEvent, tx: &mut Tx| {
            if matches!(event, BackGestureEvent::Committed) {
                s.back_from_keys(tx);
            }
            true
        })
        .child(
            bar().pl(size::MARGIN - size::BAR_TOP).child(
                row()
                    .items_center()
                    .gap(size::PILL_EDGE)
                    .child(back)
                    .child(title),
            ),
        )
        .child(
            col()
                .key("keys-list")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .items_center()
                        .pt(size::BUTTON_GAP)
                        .pb(bottom)
                        .child(col().w(inside).child(page)),
                ),
        )
}

fn device(at: usize, of: Of, name: &str, is_shown: bool) -> El {
    let (fill, pressed, ink) = if is_shown {
        (
            colour::accent(),
            colour::accent_pressed(),
            colour::on_accent(),
        )
    } else {
        (colour::raised(), colour::raised_pressed(), colour::text())
    };
    row()
        .key(format!("device-{at}"))
        .role("button")
        .label(name.to_owned())
        .focusable(true)
        .h(size::TOUCH)
        .max_w(size::PAGE - 2.0 * size::MARGIN)
        .px(size::MARGIN)
        .radius(size::TOUCH / 2.0)
        .items_center()
        .fill(fill)
        .press_fill(pressed)
        .press_scale(motion::PRESSED)
        .on_press(move |s: &mut State| s.show_keys_of(of.clone()))
        .child(
            text(name.to_owned())
                .font(type_::COUNT)
                .color(ink)
                .truncate(),
        )
}

fn one(s: &State, screen: &KeysScreen, action: Action, keys: &[String]) -> El {
    let is_awaited = screen.awaited.is_some_and(|(awaited, _)| awaited == action);
    let name = strings::action(action);
    let mut names: Vec<String> = Vec::new();
    for key in keys {
        names.push(s.controls.key_name(&screen.of, key));
    }
    let names = names.join(", ");
    let says = if is_awaited {
        let words = match screen.of {
            Of::Keyboard => strings::PRESS_ON_KEYBOARD,
            Of::Pad(..) => strings::PRESS_ON_GAMEPAD,
        };
        text(words)
            .key("awaited")
            .font(type_::COUNT)
            .color(colour::accent())
            .sequence(Sequence::new(motion::BREATHES).repeating())
    } else {
        text(names.clone())
            .key("names")
            .font(type_::BODY)
            .color(colour::dim())
            .truncate()
    };
    let mut console = row()
        .gap(size::BADGE_EDGE)
        .items_baseline()
        .child(text(name).font(type_::SHELF).color(colour::text()));
    if matches!(
        action,
        Action::Touch | Action::Button(Button::X | Button::Y)
    ) {
        console = console.child(text(strings::ON_DS).font(type_::COVER).color(colour::dim()));
    }
    row()
        .key(row_key(action))
        .role("button")
        .label(strings::key_line(name, &names))
        .focusable(true)
        .h(size::BUTTON)
        .px(size::CARD_PADDING)
        .gap(size::CARD_PADDING)
        .radius(size::COVER_RADIUS)
        .items_center()
        .justify_between()
        .fill(if is_awaited {
            colour::raised()
        } else {
            colour::card()
        })
        .hover_fill(colour::raised())
        .press_fill(colour::raised())
        .on_press(move |s: &mut State, tx: &mut Tx| s.await_key(action, tx))
        .on_physical_input(|s: &mut State, input: &PhysicalInput, tx: &mut Tx| {
            s.keys_key(input, tx)
        })
        .child(console)
        .child(row().grow(1.0).min_w(0.0).justify_end().child(says))
}
