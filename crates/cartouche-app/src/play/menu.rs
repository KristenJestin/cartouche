//! The menu of a game: rows of buttons that start where the menu button was, over the game that
//! waits. And the choice of where the buttons are.

use cartouche_core::layout::{Fitted, Hold, Layout, Part, Placement, Rect};
use rune::{El, ImageFilter, Tx, el, text};

use super::buttons::Grid;
use super::sprites::{self, Drawn, LIP, Mark, Shape};
use super::{Mode, Play, Then};
use crate::controls::CHANGE_KEYS_IN_GAME;
use crate::home::{Screen, State};
use crate::saves::SAVES_IN_GAME;
use crate::strings;
use crate::theme::{colour, motion, type_};

pub(crate) const RESUME: &str = "resume-game";
pub(crate) const RESET: &str = "reset-game";
pub(crate) const CANCEL_RESET: &str = "cancel-reset";
pub(crate) const PLACEMENT: &str = "placement";
const CLOSE_PLACEMENTS: &str = "close-placements";

/// From the top of a row to the top of the next, in points: what is wanted, and what a finger
/// needs.
const PITCH: f32 = 56.0;
const LEAST: f32 = 47.0;
/// A row, when there is room.
const WIDE: f32 = 232.0;
/// What says that the game waits, above the rows.
const HEAD: f32 = 74.0;

/// What a key of the menu names, for ever: the view finds the choice again by it.
pub(crate) fn placement_key(placement: Placement) -> String {
    format!("placement-{}", placement.id())
}

/// What the view knows of the window.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub window: (f32, f32),
    /// What the system covers: the top, the right, the bottom, the left.
    pub covered: [f32; 4],
    pub grid: Grid,
}

impl Room {
    fn top(&self) -> f32 {
        self.covered[0] + 6.0
    }

    fn bottom(&self) -> f32 {
        self.window.1 - self.covered[2] - 6.0
    }
}

/// Where the rows of a menu go, `count` of them between `top` and `bottom`. The first one, which
/// goes back to the game, is where the menu button is: a second tap there undoes the first. The
/// next ones go down from it, or up, or on both sides, the nearest first.
fn pitches(button: Rect, (top, bottom): (f32, f32), count: usize) -> Vec<(f32, f32)> {
    let others = count - 1;
    let below = (bottom - button.y) / count as f32;
    if below >= LEAST || others == 0 {
        let pitch = below.min(PITCH);
        return (0..count)
            .map(|row| (button.y + row as f32 * pitch, pitch))
            .collect();
    }
    let above = (button.bottom() - top) / count as f32;
    if above >= LEAST {
        let pitch = above.min(PITCH);
        let row = |row: usize| (button.bottom() - (row + 1) as f32 * pitch, pitch);
        return (0..count).map(row).collect();
    }
    let first = button.height.clamp(LEAST, PITCH);
    let y = (button.centre().1 - first / 2.0).clamp(top, (bottom - first).max(top));
    let room = |rows: usize, height: f32| match rows {
        0 => PITCH,
        rows => (height / rows as f32).min(PITCH),
    };
    let split = |up: usize| (room(up, y - top), room(others - up, bottom - y - first));
    let up = (0..=others)
        .max_by(|a, b| {
            let least = |up| split(up).0.min(split(up).1);
            // As many below as above does.
            least(*a).total_cmp(&least(*b)).then(b.cmp(a))
        })
        .unwrap_or_default();
    let (above, below) = split(up);
    let mut rows = vec![(y, first)];
    rows.extend((1..=up).map(|row| (y - row as f32 * above, above)));
    rows.extend((0..others - up).map(|row| (y + first + row as f32 * below, below)));
    rows
}

/// Whether the rows take the place of the second screen of a DS. The main one is always seen.
pub(super) fn covers_second(fitted: &Fitted, window: (f32, f32)) -> bool {
    let (Some(menu), Some(second)) = (fitted.place(Part::Menu), fitted.place(Part::Second)) else {
        return false;
    };
    let is_beside = window.0 > window.1;
    let is_left = |place: Rect| place.centre().0 < window.0 / 2.0;
    !is_beside || is_left(menu) == is_left(second)
}

/// Where everything of the menu is.
struct Places {
    rows: Vec<Rect>,
    /// Under the rows, where they would be over the game.
    ground: Option<Rect>,
    /// Whether that ground comes from the left, the right or the bottom.
    from: Side,
    head: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
    Bottom,
}

impl Places {
    fn new(room: &Room, hold: Hold, fitted: &Fitted, count: usize, needs: f32) -> Places {
        let (width, height) = room.window;
        let whole = Rect::new(0.0, 0.0, width, height);
        let button = fitted.place(Part::Menu).unwrap_or(whole);
        let main = fitted.place(Part::Main).unwrap_or(whole);
        let bottom = room.bottom();
        let is_upright = height > width && button.y >= main.bottom();
        if is_upright {
            // Under the game; on a small phone, over its bottom.
            let bottom = bottom.min(height - 24.0).max(button.bottom());
            let top = (main.bottom() + HEAD + 10.0)
                .min(bottom - count as f32 * 48.0)
                .max(room.top() + HEAD);
            let wide = WIDE.min(width - 16.0);
            let right = button.right().max(width - room.covered[1] - 8.0);
            let rows = pitches(button, (top, bottom), count);
            let head_at = (top - HEAD).min(main.bottom() + 10.0);
            let is_over = head_at < main.bottom();
            return Places {
                rows: rows
                    .into_iter()
                    .map(|(y, pitch)| Rect::new(right - wide, y, wide, pitch - room.grid.unit))
                    .collect(),
                ground: is_over.then(|| Rect::new(0.0, head_at, width, height - head_at)),
                from: Side::Bottom,
                head: Some(Rect::new(22.0, head_at, width - 44.0, HEAD)),
            };
        }
        let is_left = button.centre().0 < width / 2.0;
        // A computer has no thumb to stay near of: its rows are as wide as they are wanted.
        let is_large = width.min(height) >= 480.0 && hold == Hold::HandsOff;
        let free = if is_left {
            main.x - button.x
        } else {
            button.right() - main.right()
        } - 4.0;
        let wide = if is_large {
            WIDE
        } else {
            free.clamp(needs, WIDE)
        };
        let x = if is_left {
            button.x
        } else {
            button.right() - wide
        };
        let rows: Vec<Rect> = pitches(button, (room.top(), bottom), count)
            .into_iter()
            .map(|(y, pitch)| Rect::new(x, y, wide, pitch - room.grid.unit))
            .collect();
        let first = rows.iter().map(|row| row.y).fold(f32::MAX, f32::min);
        let last = rows.iter().map(Rect::bottom).fold(0.0, f32::max);
        let ground = if is_left {
            Rect::new(0.0, 0.0, x + wide + 8.0, height)
        } else {
            Rect::new(x - 8.0, 0.0, width - x + 8.0, height)
        };
        let is_over = if is_left {
            ground.right() > main.x
        } else {
            ground.x < main.right()
        };
        // On the other side of the game, or where the rows leave room.
        let other = if is_left {
            let under = fitted.place(Part::Second).filter(|s| s.x >= main.right());
            let y = under.map_or(room.top(), |second| second.bottom()) + 12.0;
            let x = main.right() + 8.0;
            let end = width - button.x;
            Rect::new(x, y, end - x, bottom - y)
        } else {
            let x = (width - button.right()).max(12.0);
            Rect::new(x, room.top() + 12.0, main.x - 8.0 - x, bottom - room.top())
        };
        let above = Rect::new(x, room.top() + 8.0, wide, first - room.top() - 16.0);
        let under = Rect::new(x, last + 16.0, wide, bottom - last - 16.0);
        let head = [other, under, above]
            .into_iter()
            .find(|place| place.width >= 90.0 && place.height >= HEAD);
        Places {
            rows,
            ground: (is_over || hold == Hold::HandsOff).then_some(ground),
            from: if is_left { Side::Left } else { Side::Right },
            head,
        }
    }
}

impl State {
    /// The keyboard or the gamepad came to a row of the menu, or left it.
    fn menu_focus(&mut self, key: &'static str, is_on: bool) {
        if let Screen::Play(play) = &mut self.screen {
            if is_on {
                play.focused = Some(key);
            } else if play.focused == Some(key) {
                play.focused = None;
            }
        }
    }

    /// The game goes on with its buttons there: they are seen at once.
    fn place_buttons(&mut self, placement: Placement, tx: &mut Tx) {
        let mut is_kept = true;
        self.playing(tx, |play| {
            is_kept = play.place_buttons(placement);
            play.resume()
        });
        if !is_kept {
            self.say(strings::PLACEMENT_NOT_KEPT, tx);
        }
    }
}

impl Play {
    pub(super) fn choose_placement(&mut self) -> Then {
        self.turn_to(Mode::Placing)
    }

    /// Returns whether it is written.
    fn place_buttons(&mut self, placement: Placement) -> bool {
        let (Some(console), Some(hold)) = (self.console, self.hold()) else {
            return true;
        };
        let placed = self.placements.get_mut().set(console, hold, placement);
        placed.is_ok()
    }

    /// What the keyboard goes to on the page of the placements.
    pub(crate) fn chosen_placement(&self) -> String {
        let chosen = self.console.zip(self.hold());
        placement_key(chosen.map_or(Placement::Standard, |(console, hold)| {
            self.placements.borrow().get(console, hold)
        }))
    }
}

type Press = Box<dyn Fn(&mut State, &mut Tx)>;

struct Row {
    key: &'static str,
    mark: Mark,
    name: &'static str,
    /// Beside the name, where there is room.
    hint: Option<String>,
    is_main: bool,
    is_off: bool,
    press: Press,
}

impl Row {
    fn new(
        key: &'static str,
        mark: Mark,
        name: &'static str,
        press: impl Fn(&mut State, &mut Tx) + 'static,
    ) -> Row {
        Row {
            key,
            mark,
            name,
            hint: None,
            is_main: false,
            is_off: false,
            press: Box::new(press),
        }
    }
}

const ICON: usize = 11;

fn name_width(name: &str) -> f32 {
    rune::text::measure(name, &[], type_::ROW, None).0.ceil()
}

impl Play {
    /// The rows of the menu, and what it says.
    fn said(&self, hold: Hold) -> (Vec<Row>, &'static str, String) {
        if matches!(self.mode, Mode::AskingReset) {
            let goes = self.asked().is_some();
            let keep = Row {
                is_main: true,
                ..Row::new(CANCEL_RESET, Mark::Play, strings::KEEP_PLAYING, |s, tx| {
                    s.playing(tx, Play::resume);
                })
            };
            let name = if goes {
                strings::RESETTING
            } else {
                strings::RESET
            };
            let reset = Row {
                is_off: goes,
                ..Row::new("do-reset", Mark::Restart, name, |s, tx| {
                    s.playing(tx, Play::reset);
                })
            };
            return (
                vec![keep, reset],
                strings::RESET_TITLE,
                strings::RESET_TEXT.into(),
            );
        }
        let resume = Row {
            is_main: true,
            ..Row::new(RESUME, Mark::Play, strings::RESUME, |s, tx| {
                s.playing(tx, Play::resume);
            })
        };
        let snapshot = match &self.kept {
            Some(at) => Row {
                hint: Some(at.clone()),
                ..Row::new("snapshot", Mark::Done, strings::KEPT, |s, tx| {
                    s.playing(tx, Play::snapshot);
                })
            },
            None => Row::new("snapshot", Mark::Snapshot, strings::SNAPSHOT, |s, tx| {
                s.playing(tx, Play::snapshot);
            }),
        };
        let mut rows = vec![
            resume,
            snapshot,
            Row::new(SAVES_IN_GAME, Mark::Saves, strings::SAVES, |s, tx| {
                s.open_saves_in_game(tx);
            }),
            Row::new(
                CHANGE_KEYS_IN_GAME,
                Mark::Keys,
                strings::KEYS_CELL,
                |s, tx| s.open_keys(tx),
            ),
        ];
        let has_choice = self
            .console
            .is_some_and(|console| Placement::ready(console, hold).len() > 1);
        if has_choice {
            rows.push(Row::new(
                PLACEMENT,
                Mark::Placement,
                strings::PLACEMENT,
                |s, tx| s.playing(tx, Play::choose_placement),
            ));
        }
        rows.push(Row::new(RESET, Mark::Restart, strings::RESET, |s, tx| {
            s.playing(tx, Play::ask_reset);
        }));
        rows.push(Row::new(
            "leave-game",
            Mark::Leave,
            strings::LEAVE_GAME,
            |s, tx| s.playing(tx, Play::leave),
        ));
        (rows, strings::PAUSED, self.title.clone())
    }

    /// Over the game that waits.
    pub(super) fn menu(&self, room: &Room, hold: Hold, fitted: &Fitted) -> El {
        let grid = room.grid;
        let ground = self.palette.ground;
        let (rows, title, words) = self.said(hold);
        let (icon, gap) = ((ICON as f32) * grid.unit, 7.0);
        let widest = rows.iter().map(|row| name_width(row.name));
        let needs = 3.0 * gap + icon + widest.fold(0.0, f32::max);
        let places = Places::new(room, hold, fitted, rows.len(), needs);
        let main = fitted.place(Part::Main).unwrap_or_default();
        let deep = 6.0 * grid.unit;
        let is_beside = places.from != Side::Bottom;
        let mut menu = el()
            .key("sheet")
            .absolute(0.0, 0.0)
            .size(room.window.0, room.window.1)
            .transition(motion::fade());
        // The game goes away towards the menu.
        if let Some(place) = places.ground {
            let (over, ends) = match places.from {
                Side::Left => (
                    Rect::new(place.right(), 0.0, deep, place.height),
                    (1.05, -0.05),
                ),
                Side::Right => (
                    Rect::new(place.x - deep, 0.0, deep, place.height),
                    (-0.05, 1.05),
                ),
                Side::Bottom => (
                    Rect::new(0.0, place.y - deep, place.width, deep),
                    (-0.05, 1.05),
                ),
            };
            menu = menu
                .child(
                    el().absolute(place.x, place.y)
                        .size(place.width, place.height)
                        .fill(colour::rgb(ground)),
                )
                .child(self.seam(grid, over, is_beside, ends, ground));
        } else if is_beside {
            let edge = |x: f32| Rect::new(x, main.y, deep, main.height);
            menu = menu
                .child(self.seam(grid, edge(main.x), true, (1.05, -0.05), ground))
                .child(self.seam(grid, edge(main.right() - deep), true, (-0.05, 1.05), ground));
        } else {
            let edge = Rect::new(main.x, main.bottom() - deep, main.width, deep);
            menu = menu.child(self.seam(grid, edge, false, (-0.05, 1.05), ground));
        }
        let head = places.head.map(|place| {
            // It is asked: every word of it is needed.
            let lines = if matches!(self.mode, Mode::AskingReset) {
                9
            } else {
                2
            };
            el().key("game-title")
                .absolute(place.x, place.y)
                .size(place.width, HEAD.min(place.height))
                .on_press(|s: &mut State, tx: &mut Tx| {
                    let now = tx.clock();
                    s.playing(tx, |play| play.title_pressed(now));
                })
                .child(
                    rune::col()
                        .w(place.width)
                        .gap(3.0)
                        .child(text(title).font(type_::HEAD).color(colour::words()).wrap())
                        .child(
                            text(words)
                                .font(type_::LINE_SMALL)
                                .color(colour::words_dim())
                                .max_lines(lines),
                        ),
                )
        });
        // One light row: the one the keyboard or the gamepad is on, or the first.
        let is_somewhere = rows.iter().any(|row| self.focused == Some(row.key));
        let rows = rows.into_iter().zip(places.rows).map(|(row, place)| {
            let is_light = self.focused == Some(row.key) || row.is_main && !is_somewhere;
            self.row(grid, row, place, is_light)
        });
        // The first is the first to a screen reader and to the keyboard.
        menu.children(rows).children(head)
    }

    fn row(&self, grid: Grid, row: Row, place: Rect, is_light: bool) -> El {
        const GAP: f32 = 7.0;
        let keys = self.palette.keys();
        let colours = if is_light { keys.light } else { keys.dim };
        let ink = colours.ink;
        let squares = (
            (place.width / grid.unit).round() as usize,
            ((place.height / grid.unit).round() as usize).saturating_sub(LIP),
        );
        let face = squares.1 as f32 * grid.unit;
        let at = (grid.snap(place.x) - place.x, grid.snap(place.y) - place.y);
        let drawn = if row.is_off { Drawn::Off } else { Drawn::Up };
        let icon = ICON as f32 * grid.unit;
        let is_wide = place.width >= 190.0;
        let before = if is_wide { 12.0 } else { GAP };
        let start = before + icon + if is_wide { 10.0 } else { GAP };
        let hint = row.hint.filter(|_| is_wide);
        let label = match &hint {
            Some(hint) => format!("{}, {hint}", row.name),
            None => row.name.to_owned(),
        };
        let (key, press) = (row.key, row.press);
        el().key(key)
            .role("button")
            .label(label)
            .absolute(place.x, place.y)
            .size(place.width, place.height)
            .focusable(true)
            // The light goes to it.
            .no_focus_ring()
            .on_focus_change(move |s: &mut State, is_on, tx: &mut Tx| {
                let is_seen = is_on && tx.focus_visible();
                s.menu_focus(key, is_seen);
            })
            .press_offset(0.0, grid.unit)
            .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx))
            .child(self.sprite(grid, Shape::Block, squares, colours, drawn, at))
            .child(self.mark(
                grid,
                row.mark,
                ink,
                (place.x, place.y),
                Rect::new(before, at.1, icon, face),
            ))
            .child(
                rune::row()
                    .absolute(start, at.1)
                    .size(place.width - start - GAP, face)
                    .items_center()
                    .justify_between()
                    .inert()
                    .child(text(row.name).font(type_::ROW).color(colour::rgb(ink)))
                    .children(
                        hint.map(|hint| {
                            text(hint).mr(6.0).font(type_::HINT).color(colour::rgb(ink))
                        }),
                    ),
            )
    }

    /// Where the buttons may be, each drawn small. Nothing else is on the screen.
    pub(super) fn placements(&self, room: &Room, hold: Hold) -> El {
        let (width, height) = room.window;
        let grid = room.grid;
        let keys = self.palette.keys();
        let mut page = el()
            .key("placements")
            .absolute(0.0, 0.0)
            .size(width, height)
            .fill(colour::rgb(self.palette.ground))
            .transition(motion::fade());
        let Some(console) = self.console else {
            return page;
        };
        let chosen = self.placements.borrow().get(console, hold);
        let ready = Placement::ready(console, hold);
        let [top, right, bottom, left] = room.covered;
        let side = left
            .max(right)
            .max(if width > height { 28.0 } else { 16.0 });
        let (inside, gap) = (width - 2.0 * side, 12.0);
        let (first, foot) = (top + 16.0 + 48.0 + 12.0, bottom + 16.0);
        // Under each drawing its name, and around it the edge of the button.
        let (name_height, edge) = (34.0, 4.0 * grid.unit);
        let count = ready.len() as f32;
        let most = (inside - gap * (count - 1.0)) / count - 2.0 * edge;
        let tall = height - first - foot - name_height - 2.0 * edge;
        let shrink = (most / width).min(tall / height).max(0.05);
        let cell = grid.fine();
        let (drawn_width, drawn_height) = (width * shrink, height * shrink);
        let card = (
            grid.squares(drawn_width + 2.0 * edge),
            grid.squares(drawn_height + 2.0 * edge + name_height),
        );
        let (card_width, card_height) = (card.0 as f32 * grid.unit, card.1 as f32 * grid.unit);
        let start = side + (inside - card_width * count - gap * (count - 1.0)) / 2.0;
        page = page.child(
            el().key("placements-title")
                .absolute(side, top + 16.0)
                .size(inside - 60.0, 48.0)
                .child(
                    rune::row().h(48.0).items_center().child(
                        text(strings::PLACEMENTS)
                            .font(type_::HEAD)
                            .color(colour::words()),
                    ),
                ),
        );
        for (rank, placement) in ready.iter().copied().enumerate() {
            let place = (
                grid.snap(start + rank as f32 * (card_width + gap)),
                grid.snap(first),
            );
            let is_chosen = placement == chosen;
            let colours = if is_chosen { keys.light } else { keys.dim };
            let drawing = self.miniature(placement, || {
                let area = (width - left - right, height - top - bottom);
                let layout = Layout::ready(console, hold, placement, area);
                let fitted = layout.fit(layout.area(room.window, room.covered));
                sprites::miniature(&fitted, room.window, cell / shrink, &self.palette)
            });
            let name = strings::placement(placement);
            let said = if is_chosen {
                format!("{name}, {}", strings::CHOSEN)
            } else {
                name.to_owned()
            };
            let name_at = Rect::new(edge, card_height - name_height, 11.0 * grid.unit, 30.0);
            let is_marked =
                is_chosen.then(|| self.mark(grid, Mark::Done, colours.ink, place, name_at));
            page = page.child(
                el().key(placement_key(placement))
                    .role("button")
                    .label(said)
                    .absolute(place.0, place.1)
                    .size(card_width, card_height)
                    .focusable(true)
                    .press_offset(0.0, grid.unit)
                    .on_press(move |s: &mut State, tx: &mut Tx| s.place_buttons(placement, tx))
                    .child(self.sprite(grid, Shape::Block, card, colours, Drawn::Up, (0.0, 0.0)))
                    .child(
                        el().absolute(grid.snap((card_width - drawn_width) / 2.0), grid.snap(edge))
                            .size(
                                drawing_side(drawn_width, cell),
                                drawing_side(drawn_height, cell),
                            )
                            .pixels(&drawing)
                            .image_filter(ImageFilter::Nearest)
                            .inert(),
                    )
                    .children(is_marked)
                    .child(
                        rune::row()
                            .absolute(0.0, name_at.y)
                            .size(card_width, name_at.height)
                            .pl(if is_chosen {
                                edge + name_at.width + 8.0
                            } else {
                                edge + 2.0
                            })
                            .items_center()
                            .inert()
                            .child(text(name).font(type_::ROW).color(colour::rgb(colours.ink))),
                    ),
            );
        }
        let close = Row::new(CLOSE_PLACEMENTS, Mark::Back, strings::BACK, |s, tx| {
            s.playing(tx, Play::back);
        });
        let place = Rect::new(width - side - 112.0, top + 16.0, 112.0, 48.0);
        page.child(self.row(grid, close, place, self.focused == Some(CLOSE_PLACEMENTS)))
    }
}

/// A whole number of cells.
fn drawing_side(points: f32, cell: f32) -> f32 {
    (points / cell).round().max(1.0) * cell
}
