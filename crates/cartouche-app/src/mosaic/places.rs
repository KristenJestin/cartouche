//! Where the cards of the home go, for a window and for the games there are. Nothing here draws.

use cartouche_core::layout::Rect;

use crate::brush::Grid;
use crate::card::{Cut, Kind};
use crate::layout::Shape;
use crate::library::Console;
use crate::sprites::BASE;

/// What the places depend on. In points.
pub(super) struct Room {
    pub shape: Shape,
    pub window: (f32, f32),
    /// What the system covers.
    pub safe: [f32; 4],
    /// What the lines at the top take.
    pub band: f32,
    /// The least that All games, Add and Keys need, one beside the other.
    pub tools: f32,
    pub grid: Grid,
}

/// Another game than the last one.
#[derive(Clone, Copy)]
pub(super) struct Other {
    pub console: Console,
    /// It has a picture or a cover to show.
    pub has_image: bool,
}

/// A card, and what is on it, from the top left of its face.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Card {
    /// In the window, as long as nothing scrolled, with the base it stands on.
    pub place: Rect,
    pub cut: Cut,
    /// The line that says when it was played.
    pub line: Option<Rect>,
    /// Continue and what is beside it.
    pub buttons: Option<Rect>,
}

#[derive(Debug)]
pub(super) struct Places {
    /// What scrolls: the cards, without the large one when that one is beside them.
    pub list: Rect,
    /// How tall all it holds is.
    pub long: f32,
    pub front: Card,
    /// By their rank, from the second game on.
    pub others: Vec<Card>,
    /// Where a second game would be.
    pub free: Option<Rect>,
    pub tools: Rect,
    /// The keys, at the bottom of a computer's window.
    pub hints: Option<Rect>,
}

impl Card {
    /// One of the grid of all the games: its name is written under its logo.
    pub(crate) fn named(grid: Grid, width: f32, height: f32) -> Card {
        const FOOT: f32 = 20.0;
        let (mut card, wide, high) = cut(grid, Kind::Small, Rect::new(0.0, 0.0, width, height));
        card.cut.foot = FOOT as u16;
        card.cut.is_named_below = true;
        card.cut.sign = [5.0, 17.0, wide - 10.0, high - FOOT - 19.0].map(|side| side as u16);
        let dot = grid.dot;
        card.line = Some(line(grid, 4.0 * dot, (wide - 8.0) * dot, high, 5.0 * dot));
        card
    }
}

/// On whole pixels of the screen, and as many whole squares as it holds.
fn snapped(grid: Grid, place: Rect) -> Rect {
    Rect::new(
        grid.snap(place.x),
        grid.snap(place.y),
        grid.dots(place.width),
        grid.dots(place.height),
    )
}

/// A card without anything on it yet, and its face in squares.
fn cut(grid: Grid, kind: Kind, place: Rect) -> (Card, f32, f32) {
    let place = snapped(grid, place);
    let dots = |side: f32| (side / grid.dot).round() as u16;
    let (width, height) = (dots(place.width), dots(place.height) - BASE as u16);
    let card = Card {
        place,
        cut: Cut {
            kind,
            width,
            height,
            picture: [0; 4],
            sign: [0; 4],
            foot: 0,
            is_named_below: false,
            dot: (grid.dot * grid.scale).round() as u16,
        },
        line: None,
        buttons: None,
    };
    (card, f32::from(width), f32::from(height))
}

/// A line of words whose capitals end so many points above the bottom of the face.
fn line(grid: Grid, x: f32, width: f32, high: f32, under: f32) -> Rect {
    // A capital has ten squares of the sixteen of its line, and three under it.
    let y = grid.snap(high * grid.dot - under - 13.0 * grid.dot);
    Rect::new(x, y, width, 16.0 * grid.dot)
}

/// More games than this, and the home shows the first ones: the others are behind "All games".
const MANY: usize = 11;
pub(super) const TOOLS: f32 = 48.0;
const HINTS: f32 = 40.0;
/// Tall enough for a picture above the words.
const TALL: f32 = 270.0;
/// Over the first card and under the last: the ring of the focus is there.
const EDGE: f32 = 10.0;

/// How a card of the first two kinds is made. In points.
struct Style {
    pad: f32,
    foot: f32,
    /// The part of its height the logo has.
    logo: f32,
    /// How high its buttons are, if it has them.
    buttons: Option<f32>,
}

/// How many of the other games are shown.
pub(super) fn shown(shape: Shape, others: usize) -> usize {
    match shape {
        _ if others < MANY => others,
        Shape::Wide => MANY,
        _ => MANY - 1,
    }
}

impl Room {
    /// `others`: those that are shown, in their order.
    pub fn places(&self, others: &[Other]) -> Places {
        match self.shape {
            Shape::Portrait => self.upright(others),
            _ => self.lying(others),
        }
    }

    fn upright(&self, others: &[Other]) -> Places {
        const GAP: f32 = 12.0;
        let (width, height) = self.window;
        let [top, right, bottom, left] = self.safe;
        let (x, wide) = (left + GAP, width - left - right - 2.0 * GAP);
        let top = top + self.band;
        let from = top + 8.0;
        let tools = height - (bottom + 8.0).max(14.0) - TOOLS;
        let free = tools - 14.0 - from;
        let high = match others.len() {
            0 => (free - 160.0).max(260.0),
            1 => free * 0.57,
            _ => (free * 0.47).clamp(300.0, 370.0),
        };
        let style = Style {
            pad: 14.0,
            foot: 14.0,
            logo: 0.3,
            buttons: Some(52.0),
        };
        let front = self.large(Rect::new(x, from, wide, high), &style);
        let y = from + high + GAP;
        let rest = Rect::new(x, y, wide, (from + free - y).max(110.0));
        let (mut cards, mut slot) = (Vec::new(), None);
        match others.len() {
            0 => slot = Some(snapped(self.grid, rest)),
            1 => {
                let style = Style {
                    logo: 0.42,
                    buttons: None,
                    ..style
                };
                cards.push(self.large(rest, &style));
            }
            count => {
                let lines = count.div_ceil(2) as f32;
                let line = if count >= MANY - 1 {
                    ((free - high) / 3.36 - GAP).max(92.0)
                } else {
                    ((free - high) / lines - GAP).clamp(108.0, 210.0)
                };
                self.lines(&mut cards, others, rest, line, (2, GAP));
            }
        }
        let list = Rect::new(0.0, top, width, tools - 6.0 - top);
        Places {
            long: end(&cards, slot).max(front.place.y + front.place.height) + EDGE - top,
            list,
            front,
            others: cards,
            free: slot,
            tools: Rect::new(
                self.grid.snap(x),
                self.grid.snap(tools),
                self.grid.dots(wide),
                TOOLS,
            ),
            hints: None,
        }
    }

    fn lying(&self, others: &[Other]) -> Places {
        let (width, height) = self.window;
        let [top, right, bottom, left] = self.safe;
        let is_wide = self.shape == Shape::Wide;
        let margin = if width < 700.0 { 14.0 } else { 28.0 };
        let beside = |covered: f32| (covered + 10.0).max(margin);
        let (x, wide) = (beside(left), width - beside(left) - beside(right));
        let (gap, above, under) = if is_wide {
            (18.0, 20.0, 20.0)
        } else {
            (12.0, 10.0, 14.0)
        };
        let from = top + self.band + above;
        let hints = if is_wide { HINTS } else { 0.0 };
        let end_y = height - (bottom + 4.0).max(under) - hints;
        let part = match (others.len(), is_wide) {
            (0, false) => 0.56,
            (0, true) => 0.6,
            (1, _) => 0.54,
            (_, false) => 0.462,
            (_, true) => 0.47,
        };
        let style = if is_wide {
            Style {
                pad: 24.0,
                foot: 22.0,
                logo: 0.27,
                buttons: Some(60.0),
            }
        } else {
            Style {
                pad: 14.0,
                foot: 12.0,
                logo: 0.33,
                buttons: Some(48.0),
            }
        };
        let large = (wide * part).min(wide - gap - self.tools);
        let front = self.large(Rect::new(x, from, large, end_y - from), &style);
        let (rx, rw) = (x + large + gap, wide - large - gap);
        let y = from + TOOLS + gap;
        let rest = Rect::new(rx, y, rw, end_y - y);
        let (mut cards, mut slot) = (Vec::new(), None);
        match others.len() {
            0 => slot = Some(snapped(self.grid, rest)),
            1 => {
                let style = Style {
                    logo: 0.3,
                    buttons: None,
                    ..style
                };
                cards.push(self.large(rest, &style));
            }
            count => {
                let per = if is_wide && count > 6 { 3 } else { 2 };
                let lines = count.div_ceil(per) as f32;
                let least = if is_wide { 140.0 } else { 80.0 };
                let line = ((rest.height - gap * (lines - 1.0)) / lines).max(least);
                self.lines(&mut cards, others, rest, line, (per, gap));
            }
        }
        // A long list goes under the system's bar.
        let to = if is_wide { end_y + 6.0 } else { height };
        let rx = self.grid.snap(rx);
        let list = Rect::new(rx - EDGE, y - EDGE, rw + 2.0 * EDGE, to - y + EDGE);
        let under = if is_wide { EDGE } else { height - end_y };
        Places {
            long: end(&cards, slot) + under - list.y,
            list,
            front,
            others: cards,
            free: slot,
            tools: Rect::new(rx, self.grid.snap(from), self.grid.dots(rw), TOOLS),
            hints: is_wide.then(|| Rect::new(x, end_y + 10.0, wide, hints)),
        }
    }

    /// Line after line, each as wide as the place: one of a GBA is wider than one of a DS. An odd
    /// number of them starts with one that has a whole line, and its picture.
    fn lines(
        &self,
        cards: &mut Vec<Card>,
        mut others: &[Other],
        within: Rect,
        high: f32,
        (per, gap): (usize, f32),
    ) {
        let mut y = within.y;
        if others.len() % per == 1 {
            let place = Rect::new(within.x, y, within.width, high);
            cards.push(self.of(others[0], place, true));
            others = &others[1..];
            y += high + gap;
        }
        while !others.is_empty() {
            let line;
            (line, others) = others.split_at(per.min(others.len()));
            let part = |other: &Other| match other.console {
                Console::Gba => 1.5,
                Console::Ds => 1.12,
            };
            let whole: f32 = line.iter().map(part).sum();
            let wide = within.width - gap * (line.len() - 1) as f32;
            let mut x = within.x;
            for other in line {
                let width = wide * part(other) / whole;
                cards.push(self.of(*other, Rect::new(x, y, width, high), false));
                x += width + gap;
            }
            y += high + gap;
        }
    }

    fn of(&self, other: Other, place: Rect, is_first: bool) -> Card {
        if place.height >= TALL {
            let style = Style {
                pad: 14.0,
                foot: 14.0,
                logo: 0.3,
                buttons: None,
            };
            self.large(place, &style)
        } else if is_first && other.has_image {
            self.side(place)
        } else {
            self.small(place)
        }
    }

    fn large(&self, place: Rect, style: &Style) -> Card {
        let (mut card, wide, high) = cut(self.grid, Kind::Large, place);
        let dot = self.grid.dot;
        let whole = |points: f32| (points / dot).round();
        let over = style.buttons.map_or(0.0, |buttons| buttons + 12.0);
        let words = whole(style.foot + over + 8.0) + 10.0;
        // A low window has less for it, but enough to read a name.
        let logo = (high * style.logo)
            .clamp(48.0 / dot, 210.0 / dot)
            .min(high - words - 18.0)
            .floor();
        // Of the dots the card is dithered with, twice those of the words.
        let picture = (high - words - logo * 0.42).min(wide * 1.02);
        let picture = ((picture / 2.0).round() * 2.0).max(2.0);
        let pad = whole(style.pad);
        let sign = (wide * 0.78)
            .min(400.0 / dot)
            .min(wide - 2.0 * pad + 2.0)
            .floor();
        card.cut.picture = [0.0, 0.0, wide, picture].map(|side| side as u16);
        card.cut.sign = [pad - 2.0, high - words - logo, sign, logo].map(|side| side as u16);
        let (x, inside) = (pad * dot, (wide - 2.0 * pad) * dot);
        card.line = Some(line(self.grid, x, inside, high, style.foot + over));
        card.buttons = style.buttons.map(|buttons| {
            let y = self.grid.snap(high * dot - style.foot - buttons);
            Rect::new(x, y, inside, buttons)
        });
        card
    }

    fn side(&self, place: Rect) -> Card {
        const PICTURE: f32 = 0.58;
        let (mut card, wide, high) = cut(self.grid, Kind::Side, place);
        let dot = self.grid.dot;
        let whole = |points: f32| (points / dot).round();
        let picture = (wide * PICTURE / 2.0).round() * 2.0;
        let pad = whole(12.0);
        let sign = (wide * (1.0 - PICTURE * 0.72) - pad).floor();
        let has_line = high * dot >= 125.0;
        let words = if has_line {
            whole(11.0 + 8.0) + 10.0
        } else {
            whole(7.0)
        };
        // Under the mark of the console.
        let free = high - words - 18.0;
        let logo = (high * 0.56)
            .clamp(48.0 / dot, 210.0 / dot)
            .min(free)
            .floor();
        let y = 18.0 + ((free - logo) / 2.0).floor();
        card.cut.picture = [wide - picture, 0.0, picture, high].map(|side| side as u16);
        card.cut.sign = [pad - 2.0, y, sign, logo].map(|side| side as u16);
        card.line = has_line.then(|| line(self.grid, pad * dot, (sign - 2.0) * dot, high, 11.0));
        card
    }

    fn small(&self, place: Rect) -> Card {
        let (mut card, wide, high) = cut(self.grid, Kind::Small, place);
        let foot = if high >= 84.0 { 21.0 } else { 0.0 };
        card.cut.foot = foot as u16;
        card.cut.sign = [5.0, 17.0, wide - 10.0, high - foot - 23.0].map(|side| side as u16);
        let dot = self.grid.dot;
        card.line =
            (foot > 0.0).then(|| line(self.grid, 4.0 * dot, (wide - 8.0) * dot, high, 5.0 * dot));
        card
    }
}

fn end(cards: &[Card], free: Option<Rect>) -> f32 {
    let places = cards.iter().map(|card| card.place).chain(free);
    places
        .map(|place| place.y + place.height)
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Layout;

    const WINDOWS: [((f32, f32), f32); 9] = [
        ((360.0, 800.0), 3.0),
        ((360.0, 640.0), 2.0),
        ((411.4, 914.3), 2.625),
        ((800.0, 1232.0), 2.0),
        ((800.0, 360.0), 3.0),
        ((640.0, 360.0), 2.0),
        ((1280.0, 800.0), 1.0),
        ((1900.0, 1030.0), 1.25),
        ((840.0, 480.0), 1.0),
    ];

    fn each(mut check: impl FnMut(&Room, usize, Places)) {
        for (window, scale) in WINDOWS {
            for band in [0.0, 62.0] {
                for count in 0..=30 {
                    let room = Room {
                        shape: Layout::new(window, 0.0, scale).shape,
                        window,
                        safe: [0.0; 4],
                        band,
                        tools: 320.0,
                        grid: Grid::new(window, scale),
                    };
                    let other = |rank: usize| Other {
                        console: Console::ALL[rank % 2],
                        has_image: rank % 3 < 2,
                    };
                    let others: Vec<_> = (0..shown(room.shape, count)).map(other).collect();
                    check(&room, count, room.places(&others));
                }
            }
        }
    }

    #[test]
    fn every_card_is_whole_squares_and_holds_what_is_on_it() {
        each(|room, count, places| {
            let what = format!("{count} others in {:?}", room.window);
            let dot = room.grid.dot;
            for card in places.others.iter().chain([&places.front]) {
                let (cut, place) = (card.cut, card.place);
                let (wide, high) = (f32::from(cut.width) * dot, f32::from(cut.height) * dot);
                assert!((wide - place.width).abs() < 0.01, "{what}");
                assert!(
                    (high + BASE as f32 * dot - place.height).abs() < 0.01,
                    "{what}"
                );
                let [x, y, width, height] = cut.sign;
                assert!(width >= 24 && height >= 14, "{what}: {card:?}");
                assert!(x + width <= cut.width && y + height <= cut.height, "{what}");
                let [x, y, width, height] = cut.picture;
                assert!(x + width <= cut.width && y + height <= cut.height, "{what}");
                let sign_end = f32::from(cut.sign[1] + cut.sign[3]) * dot;
                let mut above = sign_end;
                for part in [card.line, card.buttons].into_iter().flatten() {
                    assert!(part.y >= above - 0.6, "{what}: {card:?}");
                    assert!(part.x >= 0.0 && part.x + part.width <= wide, "{what}");
                    assert!(part.y + part.height <= high + 0.01, "{what}: {card:?}");
                    above = part.y + 13.0 * dot;
                }
            }
            assert_eq!(places.others.len(), shown(room.shape, count), "{what}");
            assert_eq!(places.free.is_some(), count == 0, "{what}");
        });
    }

    #[test]
    fn the_first_games_have_the_largest_cards() {
        each(|room, count, places| {
            let large = |card: &Card| card.place.width * card.place.height;
            let what = format!("{count} others in {:?}", room.window);
            for card in &places.others {
                assert!(large(card) < large(&places.front), "{what}");
            }
        });
    }
}
