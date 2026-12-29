//! Where things go for a given window, and how a place in the list survives a rotation. Nothing
//! here draws.

use crate::pixel::{Fade, Frame};
use crate::theme::type_;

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
    pub grid: Grid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub columns: usize,
    /// Of a tile. A whole number of the screen's pixels.
    pub width: f32,
    pub height: f32,
    /// Between two of them, across and down.
    pub gap: f32,
}

impl Grid {
    /// As many cards as `width` holds, at least two, enlarged to fill it: one size for all, in
    /// whole squares of their words.
    fn new(width: f32, shape: Shape, scale: f32) -> Self {
        const NARROWEST: f32 = 95.0;
        let dot = type_::dot(scale) / scale;
        let (gap, height) = match shape {
            Shape::Portrait => (11.0, 108.0),
            Shape::Landscape => (12.0, 96.0),
            Shape::Wide => (12.0, 134.0),
        };
        let whole = |side: f32| (side / dot + 0.01).floor() * dot;
        let columns = ((width + gap) / (NARROWEST * dot + gap)).floor().max(2.0);
        Grid {
            columns: columns as usize,
            width: whole((width - (columns - 1.0) * gap) / columns),
            height: whole(height),
            gap,
        }
    }

    /// From the top of a line to the top of the next.
    pub fn line(self) -> f32 {
        self.height + self.gap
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
        let grid = Grid::new(width - sides - 2.0 * margin(shape, width), shape, scale);
        Layout {
            shape,
            window,
            scale,
            grid,
        }
    }

    /// Beside the grid of the games, and what is over it.
    pub fn margin(&self) -> f32 {
        margin(self.shape, self.window.0)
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

    /// One image on the whole window.
    pub fn page(&self) -> Frame {
        let units = |side: f32| (self.pixels(side) / self.large()).ceil() as u16;
        Frame {
            width: units(self.window.0),
            height: units(self.window.1),
            pixel: 1,
            dot: 1,
            fade: match self.shape {
                Shape::Portrait => Fade::Tall,
                Shape::Landscape => Fade::Side,
                Shape::Wide => Fade::Wide,
            },
        }
    }

    /// A part of the window that shows one game with nothing over it, and the points to one of
    /// its units.
    pub fn part(&self, (width, height): (f32, f32)) -> (Frame, f32) {
        let (width, height) = (self.pixels(width).max(1.0), self.pixels(height).max(1.0));
        let unit = (width / 240.0).max(height / 160.0).ceil();
        let frame = Frame {
            width: (width / unit).ceil() as u16,
            height: (height / unit).ceil() as u16,
            pixel: 1,
            dot: 1,
            fade: Fade::Bare,
        };
        (frame, unit / self.scale)
    }
}

fn margin(shape: Shape, width: f32) -> f32 {
    match shape {
        Shape::Portrait => 14.0,
        Shape::Landscape if width < 700.0 => 14.0,
        _ => 28.0,
    }
}

/// A place in a list of games that means the same in every shape: the first game shown, and how far
/// its line has gone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    first: usize,
    into: f32,
}

impl Place {
    pub fn at(y: f32, grid: Grid) -> Self {
        let line = (y / grid.line()).floor().max(0.0);
        Place {
            first: line as usize * grid.columns,
            into: y - line * grid.line(),
        }
    }

    pub fn y(self, grid: Grid) -> f32 {
        // The very top is the top of every shape.
        (self.first / grid.columns) as f32 * grid.line() + self.into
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
    fn the_grid_fills_the_width_with_cards_of_one_size_in_whole_squares() {
        for width in [360.0, 393.0, 411.0, 752.0, 1280.0, 1920.0] {
            for scale in [1.0, 1.25, 2.625, 3.0] {
                let layout = Layout::new((width, 800.0), 0.0, scale);
                let grid = layout.grid;
                let free = width - 2.0 * layout.margin();
                let used = grid.columns as f32 * (grid.width + grid.gap) - grid.gap;
                let square = type_::dot(scale) / scale;
                assert!(
                    grid.columns >= 2 && used <= free + 0.01,
                    "{width} at {scale}"
                );
                assert!(free - used <= grid.columns as f32 * square + 0.01);
                for side in [grid.width, grid.height] {
                    let squares = side / square;
                    assert!((squares - squares.round()).abs() < 0.01, "{side}");
                }
            }
        }
        // Those of the mock-up.
        let columns = |window, scale| Layout::new(window, 0.0, scale).grid.columns;
        assert_eq!(columns(PORTRAIT, 3.0), 2);
        assert_eq!(columns(LANDSCAPE, 3.0), 5);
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
            let part = (window.0 / 2.0, window.1 / 3.0);
            let (small, small_unit) = layout.part(part);
            for (frame, unit, (width, height)) in [
                (layout.page(), layout.cell(), window),
                (small, small_unit, part),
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
            let place = Place::at(from.grid.line() * 5.0, from.grid);
            for to in layouts {
                let shown = Place::at(place.y(to.grid), to.grid).first;
                assert!((shown..shown + to.grid.columns).contains(&place.first));
            }
        }
        let grid = layouts[0].grid;
        assert_eq!(Place::at(grid.line() * 20.0, grid).first, 20 * grid.columns);
        assert_eq!(Place::at(0.0, grid).y(grid), 0.0);
    }
}
