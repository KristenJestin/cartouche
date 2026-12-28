//! Every size, text style and motion of the app, and the colours that no game gives: those of a
//! game are in `palette.rs`. All of it is drawn in pixels.

use rune::tok::TextStyle;
use rune::{Color, Family, FontSmoothing, Spring, SpringPair, Transition};

/// The one font the app brings, with its licence beside it. It is made of squares.
pub(crate) const FONTS: &[&[u8]] = &[FONT];
pub(crate) const FONT: &[u8] = include_bytes!("../fonts/jersey-10/Jersey10.ttf");
pub(crate) const FAMILY: &str = "Jersey 10";
pub(crate) const FAMILIES: (&str, &str) = (FAMILY, FAMILY);
/// Rune's one way of drawing letters that puts each on a whole pixel of the screen. With the sizes
/// of `type_`, each square then covers whole pixels: nothing is smoothed.
pub(crate) const SMOOTHING: FontSmoothing = FontSmoothing::Hinted;

pub(crate) mod colour {
    use super::Color;

    use crate::palette::{DIM, Rgb, TEXT, WARNING};

    /// Of a game, or over it: see `palette.rs`.
    pub(crate) fn rgb([red, green, blue]: Rgb) -> Color {
        Color::srgb(u32::from_be_bytes([0, red, green, blue]))
    }
    /// Over the ground of any game.
    pub(crate) fn words() -> Color {
        rgb(TEXT)
    }
    pub(crate) fn words_dim() -> Color {
        rgb(DIM)
    }
    /// Something is not as it should be.
    pub(crate) fn warning() -> Color {
        rgb(WARNING)
    }

    /// Over a game that is left.
    pub(crate) fn veil() -> Color {
        Color::BLACK.alpha(0.55)
    }
}

/// The words. Each square of a letter is a whole number of the screen's pixels, of which there are
/// `scale` to a point: at any other size they would be blurred, or uneven.
pub(crate) mod type_ {
    use super::{FAMILY, Family, TextStyle};

    /// Of the size of the face, and of a capital, in squares.
    pub(crate) const SQUARES: f32 = 1400.0 / 75.0;
    pub(crate) const CAPITAL: f32 = 10.0;
    /// The least a capital measures, in points.
    const READ: f32 = 11.0;

    /// The screen's pixels to a square of the words that are read, which is also one of the buttons.
    pub(crate) fn dot(scale: f32) -> f32 {
        (READ / CAPITAL * scale - 0.001).ceil().max(1.0)
    }

    fn squares(pixels: f32, line: f32, scale: f32) -> TextStyle {
        let square = pixels / scale;
        TextStyle {
            family: Family::Named(FAMILY),
            line_height: line * square,
            ..TextStyle::new(SQUARES * square, 400.0)
        }
    }

    /// The name of a game, and titles: about this size.
    pub(crate) fn name(size: f32, scale: f32) -> TextStyle {
        let pixels = (size * scale / SQUARES).round();
        squares(pixels.max(dot(scale)), 15.0, scale)
    }

    /// Everything that is read.
    pub(crate) fn words(scale: f32) -> TextStyle {
        squares(dot(scale), 16.0, scale)
    }

    /// The first line of a few others.
    pub(crate) fn head(scale: f32) -> TextStyle {
        squares((1.8 * scale).round().max(dot(scale) + 1.0), 16.0, scale)
    }

    /// The title of a screen: larger than what is under it on every screen.
    pub(crate) fn title(scale: f32) -> TextStyle {
        let pixels = (37.0 * scale / SQUARES).round();
        squares(pixels.max(dot(scale) + 1.0), 15.0, scale)
    }

    /// On a button of the game: about this size, however small.
    pub(crate) fn touch(size: f32, scale: f32) -> TextStyle {
        squares((size * scale / SQUARES).round().max(1.0), 16.0, scale)
    }
}

/// Points. What a finger touches is at least `TOUCH` on both sides.
pub(crate) mod size {
    /// Between two tiles of the grid, and the height of one over its width.
    pub(crate) const TILE_GAP: f32 = 3.0;
    pub(crate) const TILE_RATIO: f32 = 1.1;
    /// What a corner of a button lacks on both sides.
    pub(crate) const NOTCH: f32 = 4.0;

    pub(crate) const TOUCH: f32 = 48.0;
    /// Under the end of a list.
    pub(crate) const MARGIN: f32 = 20.0;

    /// The stylus moved by a stick.
    pub(crate) const POINTER: f32 = 16.0;

    /// The keyboard's focus.
    pub(crate) const RING: f32 = 2.0;
    pub(crate) const RING_OFFSET: f32 = 3.0;
}

/// Everything moves on these, briefly. Rune turns them into short fades when the system asks for
/// less motion.
pub(crate) mod motion {
    use rune::Beat;

    use super::{Spring, SpringPair, Transition};

    pub(crate) const MOVE: Spring = rune::tok::motion::GLIDE;
    const FADE: Spring = Spring::new(0.2, 0.0);
    /// A button is seen pressed at least this long, then each step of its way back takes so long.
    pub(crate) const PRESSED: f64 = 0.09;
    pub(crate) const PRESS_STEP: f64 = 0.042;
    /// Something is awaited.
    pub(crate) const BREATHES: &[Beat] =
        &[Beat::new(0.0), Beat::new(0.8).opacity(0.45), Beat::new(1.6)];
    /// A direction held on a gamepad moves again after the first, then after each of the others.
    pub(crate) const HELD_FIRST: f64 = 0.4;
    pub(crate) const HELD_NEXT: f64 = 0.1;
    /// From a step to the next of a game that comes or goes.
    pub(crate) const STEP: f64 = 1.0 / 15.0;
    /// The images of a game that comes or goes may be late by this much in all: then they are
    /// passed over, and a slow phone does not keep the game waiting.
    pub(crate) const LATE: f64 = 0.5;
    /// A start that takes longer is said.
    pub(crate) const PATIENCE: f64 = 0.4;
    /// The home is awaited this long under the picture of a game that was left.
    pub(crate) const LEFT: f64 = 1.5;
    /// How long a new key is awaited.
    pub(crate) const KEY_AWAITED: f64 = 5.0;
    /// The stylus of the right stick is seen this long after it moved.
    pub(crate) const POINTER: f64 = 3.0;
    /// How long a notice of so many letters stays, in seconds: the time to read it.
    pub(crate) fn notice(letters: usize) -> f64 {
        (letters as f64 * 0.06).max(2.5)
    }

    /// A cover that has just been read, a screen that takes the place of another.
    pub(crate) fn fade() -> Transition {
        Transition::opacity().springs(SpringPair::new(FADE, FADE))
    }
    /// A block that comes from slightly below.
    pub(crate) fn rise() -> Transition {
        Transition::offset(0.0, 12.0).combined(Transition::opacity())
    }
}

#[cfg(test)]
mod tests {
    use super::type_::{CAPITAL, SQUARES, dot, head, name, words};

    #[test]
    fn a_square_of_a_letter_is_whole_pixels_and_a_capital_is_high_enough_to_be_read() {
        for scale in [1.0, 1.25, 1.5, 2.0, 2.625, 3.0, 3.5] {
            let sizes = [15.0, 19.0, 37.0, 62.0].map(|size| name(size, scale));
            for font in [words(scale), head(scale)].iter().chain(&sizes) {
                let square = font.size / SQUARES;
                let pixels = square * scale;
                assert!((pixels - pixels.round()).abs() < 0.001, "{pixels}");
                assert!(square * CAPITAL >= 10.99, "{square} at {scale}");
                let line = font.line_height * scale;
                assert!((line - line.round()).abs() < 0.001, "{line}");
            }
        }
        assert_eq!(
            [1.0, 1.5, 2.0, 2.625, 3.0].map(dot),
            [2.0, 2.0, 3.0, 3.0, 4.0]
        );
    }

    #[test]
    fn the_font_has_the_letters_of_our_words_and_of_french_names() {
        // The app brings its font when it opens: alone in its process, this test has no other.
        let nothing = crate::Source::Library(crate::library::Library::new(Vec::new()));
        let _app = crate::app(nothing).headless_runtime((360.0, 640.0), rune::Env::default());
        let font = |words: &str| rune::text::measure(words, &[], words_of(), None).0;
        // A letter it does not have comes from another font, whose widths are not whole squares.
        for letter in "éèêàçœÉÈÊÀÇŒîôûëïü…’“”·–&?!%+/0123456789".chars()
        {
            let squares = font(&letter.to_string()) / 2.0;
            assert!((squares - squares.round()).abs() < 0.01, "{letter}");
        }
    }

    fn words_of() -> rune::tok::TextStyle {
        words(1.0)
    }
}
