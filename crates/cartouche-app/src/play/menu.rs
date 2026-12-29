//! The menu of a game: rows of buttons that start where the menu button was, over the game that
//! waits. And the choice of where the buttons are.

use std::rc::Rc;

use cartouche_core::layout::{Fitted, Hold, Layout, Part, Placement, Rect};
use rune::{El, ImageFilter, Tx, el, text};

use super::{Mode, Play, Then};
use crate::brush::{Brush, Button, lit, pressable};
use crate::controls::CHANGE_KEYS_IN_GAME;
use crate::home::State;
use crate::logo;
use crate::saves::SAVES_IN_GAME;
use crate::sprites::{self, BASE, Mark};
use crate::strings;
use crate::theme::{colour, motion};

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
pub(super) struct Room<'a> {
    pub window: (f32, f32),
    /// What the system covers: the top, the right, the bottom, the left.
    pub covered: [f32; 4],
    pub brush: Brush<'a>,
}

impl Room<'_> {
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
                    .map(|(y, pitch)| {
                        Rect::new(right - wide, y, wide, pitch - room.brush.grid.unit)
                    })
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
            .map(|(y, pitch)| Rect::new(x, y, wide, pitch - room.brush.grid.unit))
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

impl Play {
    /// The rows of the menu, and what it says.
    fn said(&self, brush: &Brush, hold: Hold) -> (Vec<Button>, &'static str, String) {
        if matches!(self.mode, Mode::AskingReset) {
            let goes = self.asked().is_some();
            let keep = Button {
                is_main: true,
                ..Button::new(CANCEL_RESET, Mark::Play, strings::KEEP_PLAYING, |s, tx| {
                    s.playing(tx, Play::resume);
                })
            };
            let name = if goes {
                strings::RESETTING
            } else {
                strings::RESET
            };
            let reset = Button {
                is_off: goes,
                ..Button::new("do-reset", Mark::Restart, name, |s, tx| {
                    s.playing(tx, Play::reset);
                })
            };
            return (
                vec![keep, reset],
                strings::RESET_TITLE,
                strings::RESET_TEXT.into(),
            );
        }
        let resume = Button {
            is_main: true,
            ..Button::new(RESUME, Mark::Play, strings::RESUME, |s, tx| {
                s.playing(tx, Play::resume);
            })
        };
        let snapshot = match &self.kept {
            Some(at) => Button {
                hint: Some(at.clone()),
                sign: (self.kept_logo.is_shown()).then(|| logo::in_line(brush, &self.kept_logo)),
                ..Button::new("snapshot", Mark::Done, strings::KEPT, |s, tx| {
                    s.playing(tx, Play::snapshot);
                })
            },
            None => Button::new("snapshot", Mark::Snapshot, strings::SNAPSHOT, |s, tx| {
                s.playing(tx, Play::snapshot);
            }),
        };
        let mut rows = vec![
            resume,
            snapshot,
            Button::new(SAVES_IN_GAME, Mark::Saves, strings::SAVES, |s, tx| {
                s.open_saves_in_game(tx);
            }),
            Button::new(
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
            rows.push(Button::new(
                PLACEMENT,
                Mark::Placement,
                strings::PLACEMENT,
                |s, tx| s.playing(tx, Play::choose_placement),
            ));
        }
        rows.push(Button::new(
            RESET,
            Mark::Restart,
            strings::RESET,
            |s, tx| {
                s.playing(tx, Play::ask_reset);
            },
        ));
        rows.push(Button::new(
            "leave-game",
            Mark::Leave,
            strings::LEAVE_GAME,
            |s, tx| s.playing(tx, Play::leave),
        ));
        (rows, strings::PAUSED, self.title.clone())
    }

    /// Over the game that waits.
    pub(super) fn menu(&self, room: &Room, hold: Hold, fitted: &Fitted) -> El {
        let brush = room.brush;
        let grid = brush.grid;
        let ground = self.palette.around;
        let (rows, title, words) = self.said(&brush, hold);
        let needs = rows.iter().map(|row| brush.least(&row.name));
        let needs = needs.fold(0.0, f32::max);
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
                .child(brush.seam(over, is_beside, ends, ground));
        } else if is_beside {
            let edge = |x: f32| Rect::new(x, main.y, deep, main.height);
            menu = menu
                .child(brush.seam(edge(main.x), true, (1.05, -0.05), ground))
                .child(brush.seam(edge(main.right() - deep), true, (-0.05, 1.05), ground));
        } else {
            let edge = Rect::new(main.x, main.bottom() - deep, main.width, deep);
            menu = menu.child(brush.seam(edge, false, (-0.05, 1.05), ground));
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
                        .child(
                            text(title)
                                .font(brush.words())
                                .color(colour::words())
                                .wrap(),
                        )
                        .child(
                            text(words)
                                .font(brush.words())
                                .color(colour::words_dim())
                                .max_lines(lines),
                        ),
                )
        });
        let rows = rows.into_iter().zip(places.rows).map(|(row, place)| {
            let row = Button {
                is_row: true,
                ..row
            };
            brush
                .button(row, (place.width, place.height), (place.x, place.y))
                .absolute(place.x, place.y)
        });
        // The first is the first to a screen reader and to the keyboard.
        menu.children(rows).children(head)
    }

    /// Where the buttons may be, each drawn small. Nothing else is on the screen.
    pub(super) fn placements(&self, room: &Room, hold: Hold) -> El {
        let (width, height) = room.window;
        let brush = room.brush;
        let grid = brush.grid;
        let mut page = el()
            .key("placements")
            .absolute(0.0, 0.0)
            .size(width, height)
            .fill(colour::rgb(self.palette.around))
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
        let (name_height, edge) = (brush.words().line_height + 4.0, 7.0 * grid.dot);
        let foot_height = name_height + (BASE + 1) as f32 * grid.dot;
        let count = ready.len() as f32;
        let most = (inside - gap * (count - 1.0)) / count - 2.0 * edge;
        let tall = height - first - foot - foot_height - edge;
        let shrink = (most / width).min(tall / height).max(0.05);
        let cell = grid.fine();
        let (drawn_width, drawn_height) = (width * shrink, height * shrink);
        let card_width = grid.dots(drawn_width + 2.0 * edge);
        let card_height = grid.dots(drawn_height + edge + foot_height);
        let start = side + (inside - card_width * count - gap * (count - 1.0)) / 2.0;
        page = page.child(
            el().key("placements-title")
                .absolute(side, top + 16.0)
                .size(inside - brush.least(strings::BACK).max(112.0), 48.0)
                .child(
                    rune::row().h(48.0).items_center().child(
                        text(strings::PLACEMENTS)
                            .font(brush.words())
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
            let key = placement_key(placement);
            let colours = brush.slab_colours(is_chosen);
            let pose = brush.pose_of(&key);
            let lower = pose.lower() as f32 * grid.dot;
            let drawing = brush.miniature(placement, || {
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
            let name_at = Rect::new(
                edge,
                card_height - foot_height + lower,
                brush.icon_side(),
                name_height,
            );
            let is_marked =
                is_chosen.then(|| brush.small_mark(Mark::Done, colours.ink, place, name_at));
            let card = lit(el().key(key.clone()), key.clone());
            let press = Rc::new(move |s: &mut State, tx: &mut Tx| s.place_buttons(placement, tx));
            page = page.child(
                pressable(card, key, press)
                    .role("button")
                    .label(said)
                    .absolute(place.0, place.1)
                    .size(card_width, card_height)
                    .child(brush.slab(colours, (card_width, card_height), pose, (0.0, 0.0)))
                    .child(
                        el().absolute(
                            grid.snap((card_width - drawn_width) / 2.0),
                            grid.snap(edge) + lower,
                        )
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
                                edge
                            })
                            .items_center()
                            .inert()
                            .child(
                                text(name)
                                    .font(brush.words())
                                    .truncate()
                                    .color(colour::rgb(colours.ink)),
                            ),
                    ),
            );
        }
        let close = Button::new(CLOSE_PLACEMENTS, Mark::Back, strings::BACK, |s, tx| {
            s.playing(tx, Play::back);
        });
        let wide = brush.least(strings::BACK).max(112.0);
        let place = Rect::new(width - side - wide, top + 16.0, wide, 48.0);
        page.child(
            brush
                .button(close, (place.width, place.height), (place.x, place.y))
                .absolute(place.x, place.y),
        )
    }
}

/// A whole number of cells.
fn drawing_side(points: f32, cell: f32) -> f32 {
    (points / cell).round().max(1.0) * cell
}
