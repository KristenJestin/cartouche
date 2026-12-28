//! The screen that changes the keys: a gamepad or the keyboard at the top, what each button of the
//! console has, and the console itself, whose buttons are pressed to change theirs.

use std::rc::Rc;

use cartouche_core::layout::{Button, Rect};
use cartouche_input::{Action, Of};
use rune::{BackGestureEvent, El, PhysicalInput, ScrollSpec, Sequence, Tx, col, el, row, text};

use super::KeysScreen;
use crate::brush::{self, Brush, HIGH, lit, pressable};
use crate::home::State;
use crate::pages::Window;
use crate::sprites::{Drawn, Mark, Shape};
use crate::stage::Stage;
use crate::strings;
use crate::theme::{colour, motion, type_};

pub(crate) fn row_key(action: Action) -> String {
    format!("key-{}", action.name())
}

/// A third of the cross, and of the four round buttons, where there is room.
const CELL: f32 = 51.0;
/// What says something keeps this height: the console under it does not move while a key is awaited.
const SAID: f32 = 270.0;
/// Of a computer's window, the screen takes no more.
const MOST: f32 = 900.0;

struct Map<'a> {
    s: &'a State,
    screen: &'a KeysScreen,
    brush: Brush<'a>,
    /// Points, whole squares.
    cell: f32,
}

pub(crate) fn keys(s: &State, screen: &KeysScreen, window: &Window, brush: Brush) -> El {
    let stage = Stage { window, brush };
    let (width, height) = window.layout.window;
    // The smallest phone needs all of its width for buttons that a finger hits.
    let edge = if width < 340.0 { 12.0 } else { 16.0 };
    let side = if stage.is_upright() {
        window.safe[3].max(window.safe[1]) + edge
    } else {
        stage.side().max(window.safe[1] + edge)
    };
    let inside = (width - 2.0 * side).min(MOST.max(560.0 * brush.grid.dot));
    let map = Map {
        s,
        screen,
        brush,
        cell: brush.grid.whole(((inside - 8.0) / 6.0).clamp(48.0, CELL)),
    };
    let above = window.safe[0] + 6.0 + Stage::HEAD;
    let head = stage.head(
        |s: &mut State, tx: &mut Tx| s.back_from_keys(tx),
        Some(stage.title(strings::KEYS_TITLE)),
        default_keys(s, screen, &stage, inside).filter(|_| !stage.is_upright()),
        inside,
    );
    let part = 3.0 * map.cell;
    let page = if stage.is_upright() {
        let small = brush.grid.whole((inside - 30.0) / 4.0);
        let between = (inside - 2.0 * part).max(0.0);
        // The console is under the thumbs.
        col()
            .w(inside)
            .min_h(height - above - window.bottom - 4.0)
            .justify_between()
            .gap(12.0)
            .child(says(s, screen, &stage, inside))
            .child(
                row()
                    .gap(between)
                    .child(map.left(part))
                    .child(map.right(part)),
            )
            .child(
                row()
                    .gap(10.0)
                    .child(map.block(Action::Button(Button::Select), small))
                    .child(map.block(Action::Button(Button::Start), small))
                    .child(map.block(Action::Menu, small))
                    .child(map.block(Action::Touch, small)),
            )
    } else {
        let small = brush.grid.whole((part - 10.0) / 2.0);
        let two = |one, other| {
            row()
                .gap(10.0)
                .child(map.block(one, small))
                .child(map.block(other, small))
        };
        let buttons = Action::Button;
        let page = if window.is_wide() {
            row().items_center()
        } else {
            row().items_start()
        };
        page.w(inside)
            .min_h(if window.is_wide() {
                (height - above - window.bottom) * 0.8
            } else {
                0.0
            })
            .gap(28.0)
            .child(
                map.left(part)
                    .child(two(buttons(Button::Select), buttons(Button::Start))),
            )
            .child(says(s, screen, &stage, inside - 2.0 * part - 56.0))
            .child(map.right(part).child(two(Action::Menu, Action::Touch)))
    };
    stage
        .screen("keys-screen")
        .on_escape(|s: &mut State, tx: &mut Tx| s.back_from_keys(tx))
        // The game beneath hears Android's back too, unless it is taken here.
        .on_back_gesture(|s: &mut State, event: BackGestureEvent, tx: &mut Tx| {
            if matches!(event, BackGestureEvent::Committed) {
                s.back_from_keys(tx);
            }
            true
        })
        .child(
            col()
                .key("keys-list")
                .absolute(0.0, above)
                .size(width, height - above)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w(width)
                        .items_center()
                        .pt(4.0)
                        .pb(window.bottom)
                        .child(page.key("keys-page")),
                ),
        )
        .child(head.absolute((width - inside) / 2.0, window.safe[0] + 6.0))
}

/// Whose keys these are, then what each button has, or the one that is awaited.
fn says(s: &State, screen: &KeysScreen, stage: &Stage, width: f32) -> El {
    let devices = s.controls.devices();
    let page = col().w(width).min_h(SAID);
    let page = if devices.len() > 1 {
        page.child(
            row()
                .key("devices")
                .w(width)
                .flex_wrap()
                .gap(10.0)
                .children(devices.into_iter().enumerate().map(|(at, (of, name))| {
                    let is_shown = of == screen.of;
                    device(at, of, name, is_shown, stage, width)
                })),
        )
    } else {
        page.child(
            text(strings::NO_GAMEPAD)
                .font(stage.brush.words())
                .color(colour::words_dim())
                .wrap(),
        )
    };
    let page = page.gap(8.0);
    let high = stage.brush.grid.dots(HIGH);
    if let Some((action, _)) = screen.awaited {
        let words = match screen.of {
            Of::Keyboard => strings::PRESS_ON_KEYBOARD,
            Of::Pad(..) => strings::PRESS_ON_GAMEPAD,
        };
        let cancel = brush::Button::new("cancel-key", Mark::Cancel, strings::CANCEL, |s, tx| {
            s.back_from_keys(tx);
        });
        let wide = stage.brush.wanted(strings::CANCEL);
        return page
            .child(
                text(strings::action(action))
                    .mt(8.0)
                    .font(type_::head(stage.window.layout.scale))
                    .color(colour::words()),
            )
            .child(
                text(words)
                    .key("awaited")
                    .font(stage.brush.words())
                    .color(colour::words())
                    .sequence(Sequence::new(motion::BREATHES).repeating()),
            )
            .child(stage.line(
                strings::key_now(&names(s, screen, action)),
                colour::words_dim(),
            ))
            .child(stage.brush.button(cancel, (wide, high), (0.0, 0.0)).mt(8.0));
    }
    let all: Vec<_> = s.controls.store.keys(&screen.of).all().collect();
    // The buttons with letters need little room, the names of the others' keys all of it.
    let letters = 6.min(all.len());
    let dots = |count: f32| count * stage.brush.grid.dot;
    let first = dots(74.0);
    let one = |(action, _): &(Action, &[String]), (column, name): (f32, f32)| {
        let mut name = row().w(name).gap(4.0).items_baseline().child(
            text(strings::action(*action))
                .font(stage.brush.words())
                .color(colour::words()),
        );
        if matches!(
            action,
            Action::Touch | Action::Button(Button::X | Button::Y)
        ) {
            name = name.child(
                text(strings::ON_DS)
                    .font(stage.brush.words())
                    .color(colour::words_dim()),
            );
        }
        row().w(column).gap(6.0).items_baseline().child(name).child(
            text(names(s, screen, *action))
                .key(format!("has-{}", action.name()))
                .grow(1.0)
                .min_w(0.0)
                .font(stage.brush.words())
                .color(colour::words_dim())
                .truncate(),
        )
    };
    let (left, right) = all.split_at(letters);
    let list = |part: &[_], widths| {
        col()
            .gap(2.0)
            .children(part.iter().map(|each| one(each, widths)))
    };
    // One under the other where there is no room for two: beside the console of a phone.
    let is_narrow = width < dots(210.0);
    let (first, short) = if is_narrow {
        (width, dots(62.0))
    } else {
        (first, dots(28.0))
    };
    let second = if is_narrow {
        width
    } else {
        width - first - 12.0
    };
    let table = if is_narrow { col() } else { row().gap(12.0) }
        // Said with each button of the console.
        .a11y_hidden()
        .child(list(left, (first, short)))
        .child(list(right, (second, dots(62.0))));
    page.child(
        text(strings::KEYS_TEXT)
            .font(stage.brush.words())
            .color(colour::words_dim())
            .wrap(),
    )
    .child(table)
    .children(default_keys(s, screen, stage, width).filter(|_| stage.is_upright()))
}

/// Once something was changed.
fn default_keys(s: &State, screen: &KeysScreen, stage: &Stage, width: f32) -> Option<El> {
    if !s.controls.store.is_changed(&screen.of) || screen.awaited.is_some() {
        return None;
    }
    let brush = stage.brush;
    let button = brush::Button::new(
        "default-keys",
        Mark::Restart,
        strings::DEFAULT_KEYS,
        State::default_keys,
    );
    let wide = brush.wanted(strings::DEFAULT_KEYS).min(width);
    Some(brush.button(button, (wide, brush.grid.dots(HIGH)), (0.0, 0.0)))
}

fn names(s: &State, screen: &KeysScreen, action: Action) -> String {
    let mut all = s.controls.store.keys(&screen.of).all();
    let keys = all.find(|(each, _)| *each == action);
    let name = |key: &String| s.controls.key_name(&screen.of, key);
    let names: Vec<String> = keys
        .map_or(&[][..], |(_, keys)| keys)
        .iter()
        .map(name)
        .collect();
    names.join(", ")
}

/// The one that is shown is in the light colour.
fn device(at: usize, of: Of, name: String, is_shown: bool, stage: &Stage, width: f32) -> El {
    let button = brush::Button {
        is_main: is_shown,
        ..brush::Button::word(format!("device-{at}"), name, move |s: &mut State, _| {
            s.show_keys_of(of.clone());
        })
    };
    let brush = stage.brush;
    let wide = brush.needs(&button).min(brush.grid.dots(width));
    brush.button(button, (wide, brush.grid.dots(48.0)), (0.0, 0.0))
}

impl Map<'_> {
    fn is_awaited(&self, action: Action) -> bool {
        self.screen
            .awaited
            .is_some_and(|(awaited, _)| awaited == action)
    }

    fn is_lit(&self, action: Action) -> bool {
        match self.screen.awaited {
            Some((awaited, _)) => awaited == action,
            None => self.brush.focused == Some(&row_key(action)) || self.is_down(action),
        }
    }

    fn is_down(&self, action: Action) -> bool {
        self.brush.lower(&row_key(action)) > 0.0
    }

    /// What is pressed to change the keys of a button, without what is drawn there.
    fn zone(&self, action: Action, (width, height): (f32, f32)) -> El {
        let key = row_key(action);
        let names = names(self.s, self.screen, action);
        let label = strings::key_line(strings::action(action), &names);
        let zone = lit(el().key(key.clone()), key.clone(), true)
            .role("button")
            .label(label)
            .size(width, height);
        pressable(zone, key, Rc::new(move |s, tx| s.await_key(action, tx))).on_physical_input(
            |s: &mut State, input: &PhysicalInput, tx: &mut Tx| s.keys_key(input, tx),
        )
    }

    fn drawn(&self, action: Action, shape: Shape, size: (f32, f32)) -> El {
        let keys = self.brush.palette.keys();
        let is_off = self.screen.awaited.is_some() && !self.is_awaited(action);
        let (colours, drawn) = match (self.is_lit(action), is_off) {
            _ if self.is_down(action) => (keys.low, Drawn::Held),
            (true, _) => (keys.light, Drawn::Up),
            (_, true) => (keys.low, Drawn::Off),
            _ => (keys.low, Drawn::Up),
        };
        let unit = self.brush.grid.unit;
        // What is seen of its side is in its place.
        let height = size.1 - 2.0 * unit;
        let face = Rect::new(0.0, 0.0, size.0, height);
        let what = match action {
            Action::Button(button) => {
                self.brush
                    .console(button, (size.0, height), face, colours, drawn)
            }
            _ => {
                let squares = (
                    self.brush.grid.squares(size.0),
                    self.brush.grid.squares(height),
                );
                let name = text(strings::action(action))
                    .font(self.brush.named(strings::action(action), 22.0, size.0))
                    .color(colour::rgb(colours.ink));
                el().absolute(0.0, 0.0)
                    .size(size.0, height)
                    .inert()
                    .child(
                        self.brush
                            .sprite(shape, squares, colours, drawn, (0.0, 0.0)),
                    )
                    .child(
                        el().absolute(0.0, 0.0)
                            .size(size.0, height)
                            .center()
                            .child(name),
                    )
            }
        };
        self.zone(action, size).child(what)
    }

    fn block(&self, action: Action, width: f32) -> El {
        self.drawn(action, Shape::Block, (width, self.brush.grid.whole(HIGH)))
    }

    /// The shoulder above the cross.
    fn left(&self, width: f32) -> El {
        const WAYS: [(Button, f32, f32, usize); 4] = [
            (Button::Up, 1.0, 0.0, 1),
            (Button::Left, 0.0, 1.0, 7),
            (Button::Right, 2.0, 1.0, 3),
            (Button::Down, 1.0, 2.0, 5),
        ];
        let lit = WAYS
            .iter()
            .find(|(button, ..)| self.is_lit(Action::Button(*button)));
        let brush = &self.brush;
        let side = brush.grid.squares(width);
        let cross = match lit {
            None if self.screen.awaited.is_some() => {
                let low = brush.palette.keys().low;
                brush.sprite(Shape::Cross, (side, side), low, Drawn::Off, (0.0, 0.0))
            }
            lit => brush.cross(side, lit.map_or(0, |(.., ways)| *ways), (0.0, 0.0)),
        };
        let zones = WAYS.map(|(button, x, y, _)| {
            self.zone(Action::Button(button), (self.cell, self.cell))
                .absolute(x * self.cell, y * self.cell)
        });
        col()
            .w(width)
            .gap(12.0)
            .child(self.block(Action::Button(Button::L), width))
            .child(
                el().size(width, width + 2.0 * brush.grid.unit)
                    .child(cross)
                    .children(zones),
            )
    }

    /// The shoulder above the four round buttons.
    fn right(&self, width: f32) -> El {
        let all = [
            (Button::X, 1.0, 0.0),
            (Button::Y, 0.0, 1.0),
            (Button::A, 2.0, 1.0),
            (Button::B, 1.0, 2.0),
        ];
        let round = all.map(|(button, x, y)| {
            let size = (self.cell, self.cell + 2.0 * self.brush.grid.unit);
            self.drawn(Action::Button(button), Shape::Round, size)
                .absolute(x * self.cell, y * self.cell)
        });
        col()
            .w(width)
            .gap(12.0)
            .child(self.block(Action::Button(Button::R), width))
            .child(
                el().size(width, width + 2.0 * self.brush.grid.unit)
                    .children(round),
            )
    }
}
