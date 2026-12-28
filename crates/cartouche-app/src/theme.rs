//! Every colour, size, text style and motion of the app. The home, its grid and its search are drawn
//! in pixels, in the colours of each game (`palette.rs`); the other screens still have the
//! "Étagère" look, whose tokens are kept for them.

use rune::tok::TextStyle;
use rune::{Color, Family, Icon, Spring, SpringPair, Transition};

/// The fonts the app brings, each with its licence beside it.
pub(crate) const FONTS: &[&[u8]] = &[
    include_bytes!("../fonts/figtree/Figtree-Regular.ttf"),
    include_bytes!("../fonts/figtree/Figtree-SemiBold.ttf"),
    include_bytes!("../fonts/figtree/Figtree-Bold.ttf"),
    TITLE_FONT,
    WORDS_FONT,
    include_bytes!("../fonts/jersey-10/Jersey10.ttf"),
];
pub(crate) const TITLE_FONT: &[u8] = include_bytes!("../fonts/bricolage/BricolageGrotesque.ttf");
pub(crate) const FAMILIES: (&str, &str) = ("Figtree", "ui-monospace");
pub(crate) const TITLE_FAMILY: &str = "Bricolage Grotesque";
/// Of the screens drawn in pixels: the words, then the name of a game.
pub(crate) const WORDS_FONT: &[u8] = include_bytes!("../fonts/sofia-sans/SofiaSans.ttf");
pub(crate) const WORDS_FAMILY: &str = "Sofia Sans";
const NAME_FAMILY: &str = "Jersey 10";

pub(crate) mod colour {
    use super::Color;

    use crate::palette::{DIM, Rgb, TEXT};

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
        Color::srgb(0xffd7a3)
    }
    /// Behind the name of a key.
    pub(crate) fn key() -> Color {
        words().alpha(0.16)
    }

    pub(crate) fn background() -> Color {
        Color::srgb(0x14120f)
    }
    /// Around a game, darker than the rest.
    pub(crate) fn game() -> Color {
        Color::srgb(0x0b0a08)
    }
    /// Over a game that is paused.
    pub(crate) fn veil() -> Color {
        game().alpha(0.55)
    }
    pub(crate) fn text() -> Color {
        Color::srgb(0xece5d8)
    }
    pub(crate) fn dim() -> Color {
        Color::srgb(0xa99f90)
    }
    pub(crate) fn card() -> Color {
        Color::srgb(0x1e1b17)
    }
    /// A second button on a card, the search field, a cover that is not there yet.
    pub(crate) fn raised() -> Color {
        Color::srgb(0x2b2721)
    }
    pub(crate) fn raised_pressed() -> Color {
        Color::srgb(0x3a352d)
    }
    pub(crate) fn accent() -> Color {
        Color::srgb(0x8fcf8a)
    }
    pub(crate) fn accent_pressed() -> Color {
        Color::srgb(0x7cbb77)
    }
    pub(crate) fn on_accent() -> Color {
        Color::srgb(0x13210f)
    }
    /// Behind the promise that nothing is erased, and its words.
    pub(crate) fn promise() -> Color {
        Color::srgb(0x1c2a1a)
    }
    pub(crate) fn on_promise() -> Color {
        Color::srgb(0xcfe8c9)
    }
    /// The kinds of entries of the saves.
    pub(crate) fn game_save() -> Color {
        Color::srgb(0xe6c37a)
    }
    pub(crate) fn snapshot() -> Color {
        Color::srgb(0xa8c7e8)
    }
    /// Around the entry where the player is.
    pub(crate) fn outline() -> Color {
        Color::srgb(0x2f2a23)
    }
}

pub(crate) mod type_ {
    use super::{Family, NAME_FAMILY, TITLE_FAMILY, TextStyle, WORDS_FAMILY};

    const fn sofia(
        size: f32,
        weight: f32,
        variations: &'static str,
        line_height: f32,
    ) -> TextStyle {
        TextStyle {
            family: Family::Named(WORDS_FAMILY),
            variations,
            line_height,
            ..TextStyle::new(size, weight)
        }
    }
    /// The name of a game, and titles, in a face made of squares. About this size: each square is
    /// a whole number of the screen's pixels, of which there are `scale` to a point.
    pub(crate) fn name(size: f32, scale: f32) -> TextStyle {
        /// Squares to the size of the face, and from a line to the next.
        const SQUARES: f32 = 1400.0 / 75.0;
        const LINE: f32 = 15.0;
        let square = (size * scale / SQUARES).round().max(1.0) / scale;
        TextStyle {
            family: Family::Named(NAME_FAMILY),
            line_height: LINE * square,
            ..TextStyle::new(SQUARES * square, 400.0)
        }
    }
    pub(crate) const LINE: TextStyle = sofia(17.0, 500.0, "'wght' 500", 22.0);
    pub(crate) const LINE_SMALL: TextStyle = sofia(15.0, 500.0, "'wght' 500", 19.0);
    pub(crate) const LINE_WIDE: TextStyle = sofia(25.0, 500.0, "'wght' 500", 32.0);
    pub(crate) const MAIN: TextStyle = sofia(21.0, 750.0, "'wght' 750", 26.0);
    pub(crate) const MAIN_SMALL: TextStyle = sofia(19.0, 750.0, "'wght' 750", 24.0);
    pub(crate) const MAIN_WIDE: TextStyle = sofia(27.0, 750.0, "'wght' 750", 34.0);
    pub(crate) const LINK: TextStyle = sofia(17.0, 650.0, "'wght' 650", 22.0);
    pub(crate) const SAID: TextStyle = sofia(15.0, 650.0, "'wght' 650", 19.0);
    pub(crate) const KEY: TextStyle = sofia(15.0, 700.0, "'wght' 700", 18.0);

    /// On a button of the game, this large.
    pub(crate) fn touch(size: f32) -> TextStyle {
        sofia(size, 800.0, "'wght' 800", (size * 1.2).round())
    }
    /// On a row of its menu, what is beside, and what says that the game waits.
    pub(crate) const ROW: TextStyle = sofia(17.0, 650.0, "'wght' 650", 21.0);
    pub(crate) const HINT: TextStyle = sofia(14.0, 500.0, "'wght' 500", 18.0);
    pub(crate) const HEAD: TextStyle = sofia(20.0, 700.0, "'wght' 700", 25.0);

    const fn figtree(size: f32, weight: f32, line_height: f32) -> TextStyle {
        TextStyle {
            line_height,
            ..TextStyle::new(size, weight)
        }
    }

    /// The title of the last game, alone in the display face.
    pub(crate) const TITLE: TextStyle = TextStyle {
        family: Family::Named(TITLE_FAMILY),
        tracking: -0.46,
        variations: "'wght' 700, 'wdth' 100, 'opsz' 48",
        ..figtree(23.0, 700.0, 25.0)
    };
    pub(crate) const BODY: TextStyle = figtree(14.0, 400.0, 20.0);
    pub(crate) const INPUT: TextStyle = figtree(17.0, 400.0, 24.0);
    pub(crate) const BUTTON: TextStyle = figtree(17.0, 700.0, 24.0);
    pub(crate) const SHELF: TextStyle = figtree(17.0, 700.0, 24.0);
    pub(crate) const COUNT: TextStyle = figtree(14.0, 600.0, 20.0);
    pub(crate) const COVER: TextStyle = figtree(13.0, 600.0, 16.0);
    /// A code to compare with the one of another screen.
    pub(crate) const CODE: TextStyle = TextStyle {
        tracking: 3.0,
        ..figtree(34.0, 700.0, 44.0)
    };
    /// The time of an entry, what the player can do with it, and what is said of it.
    pub(crate) const TIME: TextStyle = figtree(18.0, 600.0, 22.0);
    pub(crate) const GO_BACK: TextStyle = figtree(14.0, 700.0, 20.0);
    pub(crate) const DETAIL: TextStyle = figtree(13.0, 400.0, 18.0);
    pub(crate) const FIGURE: TextStyle = figtree(20.0, 700.0, 26.0);
}

/// Points. What a finger touches is at least `TOUCH` on both sides.
pub(crate) mod size {
    /// Between two tiles of the grid, and the height of one over its width.
    pub(crate) const TILE_GAP: f32 = 3.0;
    pub(crate) const TILE_RATIO: f32 = 1.1;
    /// What a corner of a button lacks on both sides.
    pub(crate) const NOTCH: f32 = 4.0;

    pub(crate) const TOUCH: f32 = 48.0;
    pub(crate) const ICON: f32 = 24.0;
    pub(crate) const PLAY_ICON: f32 = 22.0;

    /// From the edge of the screen to a card, and to a text or a cover.
    pub(crate) const CARD_MARGIN: f32 = 16.0;
    pub(crate) const MARGIN: f32 = 20.0;

    pub(crate) const BAR_TOP: f32 = 12.0;
    pub(crate) const BAR: f32 = TOUCH;
    pub(crate) const BAR_BOTTOM: f32 = 10.0;

    pub(crate) const CARD_RADIUS: f32 = 16.0;
    pub(crate) const CARD_PADDING_TOP: f32 = 14.0;
    pub(crate) const CARD_PADDING: f32 = 16.0;
    pub(crate) const BUTTON: f32 = 52.0;
    pub(crate) const BUTTON_GAP: f32 = 10.0;

    pub(crate) const COVER_GAP: f32 = 12.0;
    pub(crate) const COVER_RADIUS: f32 = 8.0;

    /// A sheet does not take the whole width of a wide screen.
    pub(crate) const SHEET: f32 = 420.0;
    /// Between a button and the end of the line it is in.
    pub(crate) const PILL_EDGE: f32 = 2.0;

    /// What a screen that asks one thing has at most.
    pub(crate) const PAGE: f32 = 460.0;
    pub(crate) const CHOICE: f32 = 84.0;
    pub(crate) const BADGE_ICON: f32 = 14.0;
    pub(crate) const BADGE_EDGE: f32 = 6.0;
    pub(crate) const PROGRESS: f32 = 4.0;

    /// The screen of the keys: two columns of lines from this width on.
    pub(crate) const TWO_COLUMNS: f32 = 640.0;
    /// The stylus moved by a stick.
    pub(crate) const POINTER: f32 = 16.0;

    pub(crate) const MENU_RADIUS: f32 = 14.0;

    /// An entry of the saves: its picture on the left, at the DS's proportions.
    pub(crate) const ENTRY_PICTURE: (f32, f32) = (96.0, 72.0);
    pub(crate) const ENTRY_PADDING: f32 = 10.0;
    pub(crate) const ENTRY_GAP: f32 = 8.0;
    /// Two lines of words, and the buttons.
    pub(crate) const ENTRY: f32 = 2.0 * ENTRY_PADDING + 22.0 + 2.0 + 18.0 + ENTRY_GAP + TOUCH;
    /// An entry is at least this wide: a wider window has more of them per line.
    pub(crate) const ENTRY_WIDTH: f32 = 320.0;
    pub(crate) const DAY: f32 = 14.0 + 16.0;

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
    pub(crate) const PRESSED: f32 = 0.96;
    /// Something is awaited.
    pub(crate) const BREATHES: &[Beat] =
        &[Beat::new(0.0), Beat::new(0.8).opacity(0.45), Beat::new(1.6)];
    /// A direction held on a gamepad moves again after the first, then after each of the others.
    pub(crate) const HELD_FIRST: f64 = 0.4;
    pub(crate) const HELD_NEXT: f64 = 0.1;
    /// From a step to the next of a game that comes or goes.
    pub(crate) const STEP: f64 = 1.0 / 15.0;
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

/// The icons of the mock-ups, 24 points wide, drawn with a line of 2.
pub(crate) mod icon {
    use super::Icon;

    const fn line(name: &'static str, body: &'static str) -> Icon {
        Icon {
            name,
            view: 24.0,
            body,
        }
    }

    pub(crate) static SEARCH: Icon = line(
        "search",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="6.5"/><path d="M16 16l4.5 4.5"/></g>"#,
    );
    pub(crate) static ADD: Icon = line(
        "add",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></g>"#,
    );
    pub(crate) static BACK: Icon = line(
        "back",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 12H5M11 5.5L4.5 12l6.5 6.5"/></g>"#,
    );
    pub(crate) static GET: Icon = line(
        "get",
        r#"<g fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v11M6.5 10l5.5 5.5 5.5-5.5M5 20h14"/></g>"#,
    );
    pub(crate) static STOP: Icon = line(
        "stop",
        r#"<rect x="6" y="6" width="12" height="12" rx="2.5" fill="currentColor"/>"#,
    );
    pub(crate) static DEVICE: Icon = line(
        "device",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/></g>"#,
    );
    pub(crate) static SERVER: Icon = line(
        "server",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4.5" width="17" height="6.5" rx="2"/><rect x="3.5" y="13" width="17" height="6.5" rx="2"/><path d="M7.5 7.8h.01M7.5 16.3h.01"/></g>"#,
    );
    pub(crate) static CLOCK: Icon = line(
        "clock",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/></g>"#,
    );
    pub(crate) static KEYS: Icon = line(
        "keys",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M7.5 6.5h9a5 5 0 0 1 4.9 4.1l.9 4.7a2.4 2.4 0 0 1-4.2 1.9L16 14.5H8l-2.1 2.7a2.4 2.4 0 0 1-4.2-1.9l.9-4.7a5 5 0 0 1 4.9-4.1z"/><path d="M8.5 9v3M7 10.5h3M15.5 9.5h.01M17.5 11.5h.01"/></g>"#,
    );
    pub(crate) static RESET: Icon = line(
        "reset",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 12a8.5 8.5 0 1 0 2.8-6.3"/><path d="M3.5 4v5h5"/></g>"#,
    );
    pub(crate) static SHIELD: Icon = line(
        "shield",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l7.5 3v5.5c0 4.6-3.2 8-7.5 9.5-4.3-1.5-7.5-4.9-7.5-9.5V6z"/><path d="M8.5 12l2.5 2.5 4.5-5"/></g>"#,
    );
    /// `GET` the other way: out of the app.
    pub(crate) static EXPORT: Icon = line(
        "export",
        r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 15.5V4M6.5 9.5L12 4l5.5 5.5M5 20h14"/></g>"#,
    );
    pub(crate) static GRID: Icon = line(
        "grid",
        r#"<g fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round"><path d="M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z"/></g>"#,
    );
    /// The server does not answer.
    pub(crate) static AWAY: Icon = line(
        "away",
        r#"<g fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M4 8.5a12 12 0 0 1 16 0M7 12.5a7 7 0 0 1 10 0M12 17.5h.01M4 4l16 16"/></g>"#,
    );
    pub(crate) static PLAY: Icon = line(
        "play",
        r#"<path d="M8 5.5v13l10.5-6.5z" fill="currentColor" stroke="none"/>"#,
    );
}
