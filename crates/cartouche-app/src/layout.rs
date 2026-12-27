//! Where things go for a given window, and how a place in the list survives a rotation. Nothing
//! here draws.

use crate::theme::size;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The card above the shelves, everything scrolls.
    Portrait,
    /// A phone on its side: the card beside the shelves, as tall as the screen.
    Landscape,
    /// A desktop window: the card beside, and the shelves as wide as the window, line after line.
    Wide,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub shape: Shape,
    /// Of the "Resume" card.
    pub card: f32,
    pub picture: f32,
    /// What the shelves have, margins included.
    pub shelves: f32,
    /// The lines of covers of a search, and of the shelves of a wide window.
    pub grid: Grid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub columns: usize,
    /// Of a cover.
    pub width: f32,
}

impl Grid {
    /// As many covers of at least `smallest` as `width` holds, enlarged to fill it.
    fn new(width: f32, smallest: f32) -> Self {
        let inside = (width - 2.0 * size::MARGIN).max(smallest);
        let columns = ((inside + size::COVER_GAP) / (smallest + size::COVER_GAP)).floor();
        Grid {
            columns: columns as usize,
            width: ((inside - (columns - 1.0) * size::COVER_GAP) / columns).floor(),
        }
    }

    /// From the top of a line to the top of the next.
    pub fn line(self) -> f32 {
        cell_height(self.width) + size::COVER_GAP
    }

    pub fn height(self, count: usize) -> f32 {
        count.div_ceil(self.columns) as f32 * self.line()
    }
}

/// A cover and its name.
pub fn cell_height(width: f32) -> f32 {
    cover_height(width) + size::COVER_NAME_TOP + size::COVER_NAME
}

pub fn cover_height(width: f32) -> f32 {
    (width * size::COVER_RATIO).round()
}

pub const SHELF_HEAD: f32 = size::SHELF_TOP + size::SHELF_NAME + size::SHELF_NAME_BOTTOM;

impl Layout {
    /// `window` without the system bars and the camera.
    pub fn new(window: (f32, f32), has_card: bool) -> Self {
        let (width, height) = window;
        let shape = if width >= 840.0 && height >= 480.0 {
            Shape::Wide
        } else if width >= 560.0 && width > height {
            Shape::Landscape
        } else {
            Shape::Portrait
        };
        let beside = |card: f32| {
            if has_card {
                width - size::CARD_MARGIN - card
            } else {
                width
            }
        };
        match shape {
            Shape::Portrait => {
                let card = width - 2.0 * size::CARD_MARGIN;
                Layout {
                    shape,
                    card,
                    // Of a phone's card, or a banner on a tablet.
                    picture: (card * 0.4).clamp(size::PICTURE, 320.0),
                    shelves: width,
                    grid: Grid::new(width, 96.0),
                }
            }
            Shape::Landscape => {
                let card = (width * 0.4).clamp(260.0, 340.0);
                let room = height - 2.0 * size::BAR_TOP - size::CARD_BODY;
                Layout {
                    shape,
                    card,
                    picture: room.max(0.0),
                    shelves: beside(card),
                    grid: Grid::new(width, 96.0),
                }
            }
            Shape::Wide => {
                let card = 380.0;
                let bar = size::BAR_TOP + size::BAR + size::BAR_BOTTOM;
                let room = height - bar - size::CARD_MARGIN - size::CARD_BODY;
                Layout {
                    shape,
                    card,
                    // The whole picture of a DS screen, when the window is tall enough.
                    picture: room.clamp(0.0, card * 0.75),
                    shelves: beside(card),
                    grid: Grid::new(beside(card), 128.0),
                }
            }
        }
    }

    pub fn card_height(&self) -> f32 {
        self.picture + size::CARD_BODY
    }

    /// The grid of a search, which has the whole window.
    pub fn whole_grid(&self, width: f32) -> Grid {
        match self.shape {
            Shape::Wide => Grid::new(width, 128.0),
            _ => Grid::new(width, 96.0),
        }
    }

    /// The height of a shelf of `count` games, its name included.
    fn shelf(&self, count: usize) -> f32 {
        SHELF_HEAD
            + match self.shape {
                // The header of a shelf is a line of the grid like the others.
                Shape::Wide => size::COVER_GAP + self.grid.height(count),
                _ => cell_height(size::COVER),
            }
    }

    /// What is above the first shelf and scrolls with it.
    fn above(&self, has_card: bool) -> f32 {
        if has_card && self.shape == Shape::Portrait {
            self.card_height()
        } else {
            0.0
        }
    }
}

/// A place in the home's list that means the same in every shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// On the card, this far from the top.
    Card(f32),
    /// `into` points under the top of a shelf.
    Shelf { index: usize, into: f32 },
}

impl Default for Place {
    fn default() -> Self {
        Place::Card(0.0)
    }
}

impl Place {
    /// `shelves` is the number of games on each.
    pub fn at(y: f32, layout: &Layout, has_card: bool, shelves: &[usize]) -> Place {
        let mut top = layout.above(has_card);
        // The very top is the top of every shape, card or not.
        if y <= 0.0 || y < top || shelves.is_empty() {
            return Place::Card(y);
        }
        for (index, &count) in shelves.iter().enumerate() {
            let height = layout.shelf(count);
            if y < top + height || index + 1 == shelves.len() {
                return Place::Shelf {
                    index,
                    into: y - top,
                };
            }
            top += height;
        }
        unreachable!("the last shelf takes what is left")
    }

    pub fn y(self, layout: &Layout, has_card: bool, shelves: &[usize]) -> f32 {
        let above = layout.above(has_card);
        match self {
            Place::Card(y) => y.min(above),
            Place::Shelf { index, into } => {
                let before: f32 = shelves[..index].iter().map(|&n| layout.shelf(n)).sum();
                above + before + into.min(layout.shelf(shelves[index]))
            }
        }
    }
}

/// The first game shown by a grid, and how far its line has gone: the same after a rotation,
/// which changes the number of columns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GridPlace {
    pub first: usize,
    pub into: f32,
}

impl GridPlace {
    pub fn at(y: f32, grid: Grid) -> Self {
        let line = (y / grid.line()).max(0.0).floor();
        GridPlace {
            first: line as usize * grid.columns,
            into: y - line * grid.line(),
        }
    }

    pub fn y(self, grid: Grid) -> f32 {
        (self.first / grid.columns) as f32 * grid.line() + self.into
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORTRAIT: (f32, f32) = (360.0, 752.0);
    const LANDSCAPE: (f32, f32) = (752.0, 360.0);
    const DESKTOP: (f32, f32) = (1280.0, 800.0);

    #[test]
    fn each_window_has_its_shape() {
        assert_eq!(Layout::new(PORTRAIT, true).shape, Shape::Portrait);
        assert_eq!(Layout::new(LANDSCAPE, true).shape, Shape::Landscape);
        assert_eq!(Layout::new(DESKTOP, true).shape, Shape::Wide);
        // A desktop window made small, and a tablet upright.
        assert_eq!(Layout::new((420.0, 400.0), true).shape, Shape::Portrait);
        assert_eq!(Layout::new((800.0, 1232.0), true).shape, Shape::Portrait);
    }

    #[test]
    fn in_landscape_the_card_is_never_taller_than_the_screen() {
        for height in [300.0, 320.0, 360.0, 411.0, 479.0] {
            let layout = Layout::new((780.0, height), true);
            assert_eq!(layout.shape, Shape::Landscape);
            assert!(layout.card_height() + 2.0 * size::BAR_TOP <= height);
            assert!(layout.shelves >= 3.0 * size::COVER);
        }
    }

    #[test]
    fn a_grid_fills_the_width() {
        for width in [360.0, 393.0, 411.0, 752.0, 1280.0, 1920.0] {
            for smallest in [96.0, 128.0] {
                let grid = Grid::new(width, smallest);
                let used = grid.columns as f32 * (grid.width + size::COVER_GAP) - size::COVER_GAP;
                let inside = width - 2.0 * size::MARGIN;
                assert!(used <= inside && inside - used < grid.columns as f32);
                assert!(grid.width >= smallest);
            }
        }
        assert_eq!(Grid::new(360.0, 96.0).columns, 3);
    }

    #[test]
    fn a_place_is_the_same_in_every_shape() {
        let shelves = [6, 8];
        let place = Place::Shelf {
            index: 1,
            into: 30.0,
        };
        for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
            let layout = Layout::new(window, true);
            let y = place.y(&layout, true, &shelves);
            assert_eq!(Place::at(y, &layout, true, &shelves), place, "{window:?}");
        }
        // The card does not scroll in landscape.
        let landscape = Layout::new(LANDSCAPE, true);
        assert_eq!(Place::Card(80.0).y(&landscape, true, &shelves), 0.0);
    }

    #[test]
    fn a_grid_shows_the_same_first_game_after_a_rotation() {
        let (portrait, landscape) = (Grid::new(360.0, 96.0), Grid::new(752.0, 96.0));
        let place = GridPlace::at(portrait.line() * 20.0, portrait);
        assert_eq!(place.first, 60);
        let shown = GridPlace::at(place.y(landscape), landscape).first;
        assert!((shown..shown + landscape.columns).contains(&60));
    }
}
