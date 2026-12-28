//! Where things go for a given window, and how a place in the list survives a rotation. Nothing
//! here draws.

use crate::pixel::{Fade, Frame};
use crate::theme::size;

/// From this many games on, the others are in a grid under the last one.
pub const GRID_FROM: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The words under the game's image.
    Portrait,
    /// A phone on its side: the words at the bottom left, the image goes away towards them.
    Landscape,
    /// A desktop window: the same, larger, with the keys and the name of the next game.
    Wide,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub shape: Shape,
    /// The whole window: a game's image goes under the system's bars.
    pub window: (f32, f32),
    pub scale: f32,
    /// What the last game takes above the grid.
    pub head: f32,
    pub grid: Grid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub columns: usize,
    /// Of a tile. A whole number of the screen's pixels.
    pub width: f32,
    pub height: f32,
}

impl Grid {
    /// As many tiles of at least `smallest` as `width` holds, enlarged to fill it.
    fn new(width: f32, smallest: f32, scale: f32) -> Self {
        let gap = size::TILE_GAP;
        let columns = ((width + gap) / (smallest + gap)).floor().max(1.0);
        let tile = (width - (columns - 1.0) * gap) / columns;
        Grid {
            columns: columns as usize,
            width: (tile * scale).floor() / scale,
            height: (tile * size::TILE_RATIO * scale).round() / scale,
        }
    }

    /// From the top of a line to the top of the next.
    pub fn line(self) -> f32 {
        self.height + size::TILE_GAP
    }
}

impl Layout {
    /// `sides`: what the system covers at the left and at the right.
    pub fn new(window: (f32, f32), sides: f32, scale: f32) -> Self {
        let (width, height) = window;
        let shape = if width >= 840.0 && height >= 480.0 {
            Shape::Wide
        } else if width >= 560.0 && width > height {
            Shape::Landscape
        } else {
            Shape::Portrait
        };
        let (head, smallest) = match shape {
            Shape::Portrait => ((width * 1.089).min(height * 0.49).max(300.0), 112.0),
            Shape::Landscape => ((height * 0.72).max(230.0), 112.0),
            Shape::Wide => (height * 0.6, 160.0),
        };
        Layout {
            shape,
            window,
            scale,
            head: (head * scale).round() / scale,
            grid: Grid::new(width - sides, smallest, scale),
        }
    }

    /// The screen's pixels to a side of what is shown large.
    fn pixels(&self, side: f32) -> f32 {
        (side * self.scale).ceil()
    }

    /// The screen's pixels to one of a game shown on the whole window.
    fn large(&self) -> f32 {
        let (width, height) = (self.pixels(self.window.0), self.pixels(self.window.1));
        // The image of a game is 192 pixels high, or 160, and at least 240 wide.
        let wide = match self.shape {
            Shape::Portrait => (width / 240.0).max(height / 192.0),
            Shape::Landscape => (width / 192.0).max(height / 160.0),
            Shape::Wide => (width / 240.0).max(height / 160.0),
        };
        wide.ceil()
    }

    /// The points to a pixel of a game shown on the whole window.
    pub fn cell(&self) -> f32 {
        self.large() / self.scale
    }

    /// What the next game takes at the right, in points.
    pub fn peek(&self) -> f32 {
        f32::from(self.page(true).peek) * self.cell()
    }

    /// One game on the whole window.
    pub fn page(&self, has_next: bool) -> Frame {
        let pixels = self.large();
        let units = |side: f32| (self.pixels(side) / pixels).ceil() as u16;
        // A hint, or what has room for the name.
        let peek = match self.shape {
            Shape::Portrait => 18.0,
            Shape::Landscape => 74.0,
            Shape::Wide => (self.window.0 * 0.122).clamp(140.0, 232.0),
        };
        let shown = (peek * self.scale / pixels).round().max(1.0) as u16;
        let width = units(self.window.0);
        // The last column may be cut by the edge of the window.
        let peek = (width - units_whole(self.pixels(self.window.0), pixels)) + shown;
        Frame {
            width,
            height: units(self.window.1),
            pixel: 1,
            dot: 1,
            fade: match self.shape {
                Shape::Portrait => Fade::Tall,
                Shape::Landscape => Fade::Side,
                Shape::Wide => Fade::Wide,
            },
            peek: if has_next { peek + 1 } else { 0 },
        }
    }

    /// The last game above the others, and the points to one of its units.
    pub fn head(&self) -> (Frame, f32) {
        let (width, height) = (self.pixels(self.window.0), self.pixels(self.head));
        // Two units to a pixel of the game, three to a dot.
        let unit = (width / 240.0).max(height / 160.0) / 2.0;
        let unit = unit.ceil().max(1.0);
        let frame = Frame {
            width: (width / unit).ceil() as u16,
            height: (height / unit).ceil() as u16,
            pixel: 2,
            dot: match self.shape {
                Shape::Portrait => 3,
                // The words are beside the image: its dots are the game's pixels.
                _ => 2,
            },
            fade: match self.shape {
                Shape::Portrait => Fade::TallHead,
                Shape::Landscape => Fade::Side,
                Shape::Wide => Fade::Wide,
            },
            peek: 0,
        };
        (frame, unit / self.scale)
    }

    /// A part of the window that shows one game with nothing over it, likewise.
    pub fn part(&self, (width, height): (f32, f32)) -> (Frame, f32) {
        let (width, height) = (self.pixels(width).max(1.0), self.pixels(height).max(1.0));
        let unit = (width / 240.0).max(height / 160.0).ceil();
        let frame = Frame {
            width: (width / unit).ceil() as u16,
            height: (height / unit).ceil() as u16,
            pixel: 1,
            dot: 1,
            fade: Fade::Bare,
            peek: 0,
        };
        (frame, unit / self.scale)
    }

    /// One of the grid, likewise.
    pub fn tile(&self) -> (Frame, f32) {
        // On a computer's screen a cover at one pixel to one is no longer drawn in pixels.
        let unit = self.scale.round().max(2.0);
        let units = |side: f32| (self.pixels(side) / unit).ceil() as u16;
        let frame = Frame {
            width: units(self.grid.width),
            height: units(self.grid.height),
            pixel: 1,
            dot: if self.shape == Shape::Wide { 2 } else { 3 },
            fade: Fade::Tile,
            peek: 0,
        };
        (frame, unit / self.scale)
    }
}

fn units_whole(side: f32, unit: f32) -> u16 {
    (side / unit).floor() as u16
}

/// A place in a list of games that means the same in every shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// On the last game, this far from the top.
    Head(f32),
    /// The first game shown by the grid, and how far its line has gone.
    Grid { first: usize, into: f32 },
}

impl Default for Place {
    fn default() -> Self {
        Place::Head(0.0)
    }
}

impl Place {
    /// `head`: what is above the grid and scrolls with it.
    pub fn at(y: f32, grid: Grid, head: f32) -> Self {
        // The very top is the top of every shape.
        if y <= 0.0 || y < head {
            return Place::Head(y);
        }
        let line = ((y - head) / grid.line()).floor();
        Place::Grid {
            first: line as usize * grid.columns,
            into: y - head - line * grid.line(),
        }
    }

    pub fn y(self, grid: Grid, head: f32) -> f32 {
        match self {
            Place::Head(y) => y.min(head),
            Place::Grid { first, into } => {
                head + (first / grid.columns) as f32 * grid.line() + into
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORTRAIT: (f32, f32) = (360.0, 800.0);
    const LANDSCAPE: (f32, f32) = (800.0, 360.0);
    const DESKTOP: (f32, f32) = (1900.0, 1030.0);

    #[test]
    fn each_window_has_its_shape() {
        let shape = |window| Layout::new(window, 0.0, 1.0).shape;
        assert_eq!(shape(PORTRAIT), Shape::Portrait);
        assert_eq!(shape(LANDSCAPE), Shape::Landscape);
        assert_eq!(shape(DESKTOP), Shape::Wide);
        // A desktop window made small, and a tablet upright.
        assert_eq!(shape((420.0, 400.0)), Shape::Portrait);
        assert_eq!(shape((800.0, 1232.0)), Shape::Portrait);
    }

    #[test]
    fn a_grid_fills_the_width_with_whole_pixels() {
        for width in [360.0, 393.0, 411.0, 752.0, 1280.0, 1920.0] {
            for scale in [1.0, 1.25, 2.625, 3.0] {
                let grid = Grid::new(width, 112.0, scale);
                let used = grid.columns as f32 * (grid.width + size::TILE_GAP) - size::TILE_GAP;
                assert!(used <= width + 0.01, "{width} at {scale}");
                assert!((width - used) * scale <= grid.columns as f32 + 0.1);
                assert!(grid.width >= 112.0 - 1.0);
                assert!(((grid.width * scale).round() - grid.width * scale).abs() < 0.01);
            }
        }
        assert_eq!(Grid::new(360.0, 112.0, 3.0).columns, 3);
    }

    #[test]
    fn the_pixels_of_a_game_are_whole_ones_of_the_screen_and_cover_the_window() {
        let windows = [
            (PORTRAIT, 3.0),
            ((411.4, 914.3), 2.625),
            (LANDSCAPE, 3.0),
            (DESKTOP, 1.0),
            (DESKTOP, 1.5),
            ((800.0, 1232.0), 2.0),
        ];
        for (window, scale) in windows {
            let layout = Layout::new(window, 0.0, scale);
            let (head, head_unit) = layout.head();
            let (tile, tile_unit) = layout.tile();
            for (frame, unit, (width, height)) in [
                (layout.page(true), layout.cell(), window),
                (head, head_unit, (window.0, layout.head)),
                (tile, tile_unit, (layout.grid.width, layout.grid.height)),
            ] {
                let pixels = unit * scale;
                assert!((pixels - pixels.round()).abs() < 0.001, "{pixels}");
                assert!(f32::from(frame.width) * unit >= width - 0.001);
                assert!(f32::from(frame.height) * unit >= height - 0.001);
            }
        }
        // Those of the mock-ups.
        assert_eq!(Layout::new(PORTRAIT, 0.0, 3.0).large(), 13.0);
        assert_eq!(Layout::new(LANDSCAPE, 0.0, 3.0).large(), 13.0);
        assert_eq!(Layout::new(DESKTOP, 0.0, 1.0).large(), 8.0);
    }

    #[test]
    fn a_place_is_the_same_in_every_shape() {
        let layouts = [PORTRAIT, LANDSCAPE, DESKTOP].map(|w| Layout::new(w, 0.0, 1.0));
        for from in layouts {
            let place = Place::at(from.head + from.grid.line() * 5.0, from.grid, from.head);
            let Place::Grid { first, .. } = place else {
                panic!("under the last game")
            };
            for to in layouts {
                let shown = Place::at(place.y(to.grid, to.head), to.grid, to.head);
                let Place::Grid { first: shown, .. } = shown else {
                    panic!("under the last game")
                };
                assert!((shown..shown + to.grid.columns).contains(&first));
            }
        }
        // A list without a head, as a search.
        let grid = layouts[0].grid;
        let place = Place::at(grid.line() * 20.0, grid, 0.0);
        assert_eq!(
            place,
            Place::Grid {
                first: 60,
                into: 0.0
            }
        );
        assert_eq!(Place::at(0.0, grid, 0.0).y(grid, 0.0), 0.0);
    }
}
