//! The home when it has no game, and what is said over it and the other screens.

use std::time::SystemTime;

use cartouche_library::Error;
use rune::{Color, El, ImageFilter, PixelsWrap, Tx, col, el, row, text};

use crate::brush::{Brush, Button};
use crate::controls::CHANGE_KEYS;
use crate::games::Server;
use crate::home::State;
use crate::layout::{Layout, Shape};
use crate::logo::{self, Logo};
use crate::looks::{Look, Room, Subject, Wanted};
use crate::mosaic::mosaic;
use crate::palette::{DIM, Palette, Rgb, TEXT, WARNING};
use crate::pixel::{Frame, icon_middle};
use crate::sprites::Mark;
use crate::strings;
use crate::theme::{colour, motion, size, type_};
use crate::update::{Check, Step, Updates, Version, Way};

/// The button of the line of a newer version.
pub(crate) const INSTALL: &str = "update-install";

/// What the parts of the screen need to know of the window.
#[derive(Clone, Copy)]
pub(crate) struct Window {
    pub layout: Layout,
    /// What the system covers.
    pub safe: [f32; 4],
    /// Free under the end of a list.
    pub bottom: f32,
}

impl Window {
    /// A whole number of the screen's pixels.
    pub(crate) fn whole(&self, points: f32) -> f32 {
        (points * self.layout.scale).round() / self.layout.scale
    }

    pub(crate) fn is_upright(&self) -> bool {
        self.layout.shape == Shape::Portrait
    }

    pub(crate) fn is_wide(&self) -> bool {
        self.layout.shape == Shape::Wide
    }

    /// Whether this is what `other` was but for the system's bars, which come and go around a game:
    /// Android may keep the window out of the camera's strip while they are there. A phone that is
    /// turned, or a window that is resized, is another one.
    pub(crate) fn is_same_screen(&self, other: &Window) -> bool {
        let (one, two) = (self.layout.window, other.layout.window);
        let covered = |sides: fn([f32; 4]) -> f32| sides(self.safe).max(sides(other.safe)) + 0.01;
        self.layout.scale == other.layout.scale
            && (one.0 > one.1) == (two.0 > two.1)
            && (one.0 - two.0).abs() <= covered(|[_, right, _, left]| left + right)
            && (one.1 - two.1).abs() <= covered(|[top, _, bottom, _]| top + bottom)
    }

    /// Where the top left of this one is in `other`, on the same screen.
    pub(crate) fn within(&self, other: &Window) -> (f32, f32) {
        // What the window gained on a side, the system now covers there.
        let gained = |before: f32, after: f32, more: f32| {
            (after - before).clamp(more.min(0.0), more.max(0.0))
        };
        let (one, two) = (self.layout.window, other.layout.window);
        (
            gained(self.safe[3], other.safe[3], two.0 - one.0),
            gained(self.safe[0], other.safe[0], two.1 - one.1),
        )
    }

    /// From the left of the window to the words.
    pub(crate) fn left(&self) -> f32 {
        self.safe[3]
            + match self.layout.shape {
                Shape::Portrait => 22.0,
                Shape::Landscape => 36.0,
                Shape::Wide => 72.0,
            }
    }

    /// From the buttons to the bottom of the window.
    pub(crate) fn under(&self) -> f32 {
        let least = match self.layout.shape {
            Shape::Portrait => 28.0,
            Shape::Landscape => 26.0,
            Shape::Wide => 64.0,
        };
        f32::max(least, self.safe[2] + 4.0)
    }
}

pub(crate) fn home(s: &State, window: &Window, now: SystemTime) -> El {
    let (width, height) = window.layout.window;
    let screen = el()
        .key("home-screen")
        .absolute(0.0, 0.0)
        .size(width, height)
        .fill(colour::rgb(Palette::house().ground))
        .child(s.brush(Palette::house()).slate(window.layout.window));
    if let Some(why) = s.unreadable() {
        return screen.child(alone(s, window, &unreadable(&why)));
    }
    let Some(library) = &s.library else {
        // The time to read a list from the disk: nothing to say yet.
        return screen;
    };
    if library.games().is_empty() {
        let brush = s.brush(Palette::house());
        let room = width - window.left() - 22.0;
        let lines = news(s, &brush, room).into_iter().map(|line| line.row);
        return screen.child(alone(s, window, &EMPTY)).child(
            col()
                .key("band")
                .absolute(window.left(), window.safe[0].max(6.0))
                .w(room)
                .children(lines),
        );
    }
    screen.children(mosaic(s, window, library.games(), now))
}

/// The image of a game over what holds it, `unit` points to a unit: its pixels are whole ones of
/// the screen.
fn image(look: &Look, frame: Frame, unit: f32) -> El {
    let (width, height) = (
        f32::from(frame.width) * unit,
        f32::from(frame.height) * unit,
    );
    el().key("look")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .pixels_wrap(
            look.image.pixels(),
            [0.0, 0.0, width, height],
            PixelsWrap::Extend,
        )
        .image_filter(ImageFilter::Nearest)
        .transition(motion::fade())
}

pub(crate) fn add_button(key: &str) -> Button {
    Button {
        label: Some(strings::ADD_GAME.into()),
        ..Button::new(key, Mark::Add, strings::ADD, State::open_add)
    }
}

pub(crate) fn keys_button(key: &str) -> Button {
    Button {
        label: Some(strings::CHANGE_KEYS.into()),
        ..Button::new(key, Mark::Keys, strings::KEYS_CELL, State::open_keys)
    }
}

pub(crate) fn all_button(key: &str) -> Button {
    Button::new(key, Mark::Grid, strings::ALL_GAMES, State::open_all)
}

/// As wide as its words.
fn small(brush: &Brush, button: Button) -> El {
    let size = (brush.needs(&button), brush.grid.dots(size::TOUCH));
    brush.button(button, size, (0.0, 0.0))
}

pub(crate) fn percent(done: u64, total: u64) -> u64 {
    (done * 100).checked_div(total).unwrap_or_default().min(100)
}

/// How much came, in steps of one pixel of the buttons' edges.
pub(crate) fn steps(percent: u64, width: f32, palette: &Palette, window: &Window) -> El {
    let step = window.whole(size::NOTCH);
    let steps = (width * percent as f32 / 100.0 / step).round();
    el().key("progress")
        .w(width)
        .h(2.0 * step)
        .fill(colour::rgb(palette.mid))
        .child(
            el().w(steps * step)
                .h(2.0 * step)
                .fill(colour::rgb(palette.ink)),
        )
}

/// The name of a game, as large as `sizes` allow in so many lines, which are made of about the same
/// length. The last size is taken whatever the name.
fn name(title: &str, width: f32, sizes: &[(f32, usize)], window: &Window) -> El {
    let scale = window.layout.scale;
    let lines = |size: f32, width: f32| {
        let font = type_::name(size, scale);
        let (_, height) = rune::text::measure(title, &[], font, Some(width));
        (height / font.line_height).round() as usize
    };
    let longest =
        |size: f32| rune::text::measure(title, &[], type_::name(size, scale), Some(0.0)).0;
    let suits =
        |(size, most): &&(f32, usize)| longest(*size) <= width && lines(*size, width) <= *most;
    let (size, most) = *sizes.iter().find(suits).unwrap_or(&sizes[sizes.len() - 1]);
    let count = lines(size, width);
    // As narrow as it goes without one more line.
    let (mut narrow, mut wide) = (longest(size).min(width), width);
    while count > 1 && wide - narrow > 2.0 {
        let middle = (narrow + wide) / 2.0;
        if lines(size, middle) > count {
            narrow = middle;
        } else {
            wide = middle;
        }
    }
    text(title)
        .w(wide.ceil())
        .font(type_::name(size, scale))
        .color(colour::words())
        .max_lines(most)
}

/// A box whose corners lack a pixel, larger than those of the screen.
pub(crate) fn edged(window: &Window, fill: Color) -> El {
    let notch = window.whole(size::NOTCH);
    let part = |key: &'static str, x: f32, y: f32| {
        el().key(key)
            .pin(Some(x), Some(y), Some(x), Some(y))
            .fill(fill)
    };
    row()
        .child(part("across", 0.0, notch))
        .child(part("down", notch, 0.0))
}

/// What takes the whole home when there is no game to show.
struct Alone {
    key: &'static str,
    title: &'static str,
    words: &'static str,
    action: (&'static str, &'static str, Mark),
    press: fn(&mut State, &mut Tx),
}

const EMPTY: Alone = Alone {
    key: "empty",
    title: strings::EMPTY_TITLE,
    words: strings::EMPTY_TEXT,
    action: ("add-first", strings::ADD_GAME, Mark::Add),
    press: |s, tx| s.open_add(tx),
};

/// The folder of the games does not open.
fn unreadable(why: &Error) -> Alone {
    Alone {
        key: "unreadable",
        title: strings::UNREADABLE_TITLE,
        words: strings::unreadable(why),
        action: ("open-again", strings::TRY_AGAIN, Mark::Restart),
        press: |s, tx| {
            if let Some(games) = &s.games {
                games.start_again();
                logo::ask_again(s, tx);
            }
        },
    }
}

fn alone(s: &State, window: &Window, said: &Alone) -> El {
    let (width, height) = window.layout.window;
    let palette = Palette::house();
    let frame = window.layout.page();
    let wanted = Wanted {
        game: Subject::ground(),
        room: Room::Frame(frame),
    };
    let look = s.looks.as_ref().and_then(|looks| looks.get(&wanted));
    let left = window.left();
    let room = (width - left - 22.0 - window.safe[1]).min(match window.layout.shape {
        Shape::Portrait => 560.0,
        // Up to the picture.
        Shape::Landscape => width * 0.44,
        Shape::Wide => 760.0,
    });
    let sizes: &[_] = match window.layout.shape {
        Shape::Portrait => &[(62.0, 2), (50.0, 3)],
        Shape::Landscape => &[(56.0, 1), (50.0, 2), (44.0, 2)],
        Shape::Wide => &[(112.0, 2), (93.0, 2), (75.0, 3)],
    };
    let brush = s.brush(palette);
    let (key, name_of, mark) = said.action;
    let main = Button::new(key, mark, name_of, said.press).main();
    // As the buttons of a game on the same window.
    let high = if window.is_wide() && width >= 1400.0 {
        76.0
    } else {
        60.0
    };
    let size = (brush.wanted(name_of), brush.grid.dots(high));
    let main = brush.button(main, size, (0.0, 0.0));
    let words = col()
        .key("words")
        .items_start()
        .pin(Some(left), None, None, Some(window.under()))
        .child(name(said.title, room, sizes, window))
        .child(
            text(said.words)
                .mt(10.0)
                .max_w(room)
                .font(brush.words())
                .color(colour::words_dim())
                .wrap(),
        )
        .child(main.mt(18.0))
        .child(
            row()
                .mt(12.0)
                .w(room)
                .gaps(6.0, 24.0)
                .flex_wrap()
                .items_start()
                .child(small(&brush, keys_button(CHANGE_KEYS)))
                .children(
                    s.updates
                        .as_ref()
                        .map(|u| about_updates(u, &brush, room, false)),
                ),
        );
    let (x, y) = icon_middle(frame.fade);
    let middle = (f32::from(frame.width) * x, f32::from(frame.height) * y);
    let unit = window.layout.cell();
    el().key(said.key)
        .absolute(0.0, 0.0)
        .size(width, height)
        .children(look.map(|look| image(&look, frame, unit)))
        .child(s.large_logo.on_ground(middle, unit))
        .child(words)
}

/// The switch of the betas, the look the player asks for, and the version that runs.
/// `version_first`: at the end of a list, what a press answers stays over the button, and is seen.
pub(crate) fn about_updates(
    updates: &Updates,
    brush: &Brush,
    room: f32,
    version_first: bool,
) -> El {
    let answer = updates.check().map(|check| match check {
        Check::Looking => strings::CHECK_LOOKING.to_owned(),
        Check::Latest => strings::CHECK_LATEST.to_owned(),
        // The line at the top may be off the screen.
        Check::Found(version) => strings::update_offered(version),
        Check::Unanswered => strings::CHECK_UNANSWERED.to_owned(),
    });
    let of = updates.clone();
    let check = Button::new(
        "check-updates",
        Mark::Restart,
        strings::CHECK_FOR_UPDATES,
        move |_, _| of.check_now(),
    );
    let said = |key: &'static str, words: String, color: Color| {
        text(words).key(key).font(brush.words()).color(color).wrap()
    };
    let version = strings::version(updates.installed());
    let version = col()
        .child(said("version", version, colour::words_dim()))
        .children(answer.map(|words| said("check-answer", words, colour::words())));
    let mut parts = vec![switch(updates, brush), small(brush, check)];
    parts.insert(if version_first { 0 } else { parts.len() }, version);
    // On one line where there is room: a phone on its side has little height.
    row()
        // Its width is known: what wraps takes its height with it.
        .w(room)
        .gaps(6.0, 24.0)
        .flex_wrap()
        .items_center()
        .children(parts)
}

fn switch(updates: &Updates, brush: &Brush) -> El {
    let on = updates.betas();
    let updates = updates.clone();
    let palette = Palette::house();
    let (track, knob) = if on {
        (palette.ink, palette.ground)
    } else {
        (palette.mid, palette.ink)
    };
    let dots = |count: f32| count * brush.grid.dot;
    let mut switch = row()
        .size(dots(24.0), dots(14.0))
        .px(dots(3.0))
        .items_center()
        .fill(colour::rgb(track));
    if on {
        switch = switch.justify_end();
    }
    row()
        .key("betas")
        .role("switch")
        .label(strings::GET_THE_BETAS)
        .checked(on)
        .focusable(true)
        .h(size::TOUCH)
        .gap(12.0)
        .items_center()
        .on_press(move |_: &mut State| updates.set_betas(!on))
        .child(
            switch.child(
                el().key("knob")
                    .size(dots(8.0), dots(8.0))
                    .fill(colour::rgb(knob)),
            ),
        )
        .child(
            text(strings::GET_THE_BETAS)
                .font(brush.words())
                .color(colour::words()),
        )
}

/// A line at the top of the home, with how high it is.
pub(crate) struct Line {
    pub row: El,
    pub height: f32,
}

/// What there is to say of the player's server, of the saves it does not have, and of a newer
/// version.
pub(crate) fn news(s: &State, brush: &Brush, room: f32) -> Vec<Line> {
    let updates = s.updates.as_ref();
    let update = updates.and_then(|updates| update_line(updates, &s.update_logo, brush, room));
    server_line(s, brush, room)
        .into_iter()
        .chain(update)
        .collect()
}

/// Words, and what can be done about them.
fn line(
    brush: &Brush,
    key: &'static str,
    (icon, wide): (El, f32),
    said: Vec<(&'static str, String, Rgb)>,
    action: Option<Button>,
    room: f32,
) -> Line {
    const GAP: f32 = 11.0;
    let taken = action.as_ref().map_or(0.0, |act| brush.needs(act) + GAP);
    let room = room - wide - GAP - taken;
    let high = said
        .iter()
        .map(|(_, words, _)| rune::text::measure(words, &[], brush.words(), Some(room)).1);
    let height = f32::max(size::TOUCH, high.sum::<f32>()) + 8.0;
    let row = row()
        .key(key)
        .w_full()
        .h(height)
        .gap(GAP)
        .items_center()
        .child(icon)
        .child(
            col()
                .w(room)
                .children(said.into_iter().map(|(key, words, ink)| {
                    text(words)
                        .key(key)
                        .w_full()
                        .font(brush.words())
                        .color(colour::rgb(ink))
                        .wrap()
                })),
        )
        .children(action.map(|action| small(brush, action)));
    Line { row, height }
}

fn server_line(s: &State, brush: &Brush, room: f32) -> Option<Line> {
    let look = s.games.as_ref()?.look();
    let of_server = match look.server {
        Server::SignedOut => Some((strings::SIGNED_OUT, strings::SIGN_IN)),
        _ if look.not_kept => Some((strings::NOT_KEPT, strings::OK)),
        Server::Unreachable => Some((strings::OFFLINE, strings::RETRY)),
        Server::Silent | Server::Reached => None,
    };
    if of_server.is_none() && look.saves.is_empty() {
        return None;
    }
    let (server, not_kept) = (look.server, look.not_kept);
    let action = of_server.map(|(_, name)| {
        Button::word("server-action", name, move |s, tx| {
            match (server, &s.games) {
                (Server::SignedOut, _) => s.sign_in_again(tx),
                (_, Some(games)) if not_kept => games.not_kept_is_read(),
                (_, Some(games)) => {
                    games.refresh();
                    logo::ask_again(s, tx);
                }
                _ => {}
            }
        })
    });
    let mark = match server {
        Server::Unreachable => Mark::Away,
        _ if of_server.is_none() => Mark::Export,
        _ => Mark::Server,
    };
    let of_server = of_server.map(|(words, _)| ("of-server", words.into(), WARNING));
    let of_saves = (!look.saves.is_empty()).then(|| {
        let words = strings::unshared(&look.saves);
        ("unshared-saves", words, DIM)
    });
    let said = of_server.into_iter().chain(of_saves).collect();
    let icon = (brush.icon(mark, WARNING), brush.icon_side());
    Some(line(brush, "server-line", icon, said, action, room))
}

/// What the player is told of a newer version, if there is one, with what they can do about it.
fn update_line(updates: &Updates, logo: &Logo, brush: &Brush, room: f32) -> Option<Line> {
    let step = updates.step();
    let (words, action) = match step {
        Step::UpToDate => return None,
        Step::Offered(version) => (
            strings::update_offered(version),
            Some(match updates.way() {
                Way::System => strings::UPDATE_INSTALL,
                Way::Itself => strings::UPDATE,
                Way::Page => strings::UPDATE_PAGE,
            }),
        ),
        Step::Downloading(_, percent) => (strings::update_downloading(percent), None),
        Step::Installing(version) => (strings::update_installing(version), None),
        Step::Ready(version) => (
            strings::update_ready(version),
            Some(strings::UPDATE_RESTART),
        ),
        Step::Failed(_) => (
            strings::UPDATE_FAILED.to_owned(),
            Some(strings::UPDATE_RETRY),
        ),
    };
    let updates = updates.clone();
    let action = action.map(|name| {
        Button::word(INSTALL, name, move |s, tx| match (&step, updates.way()) {
            (Step::Offered(version), Way::Page) => open_page(*version, tx),
            (Step::Ready(_), _) => {
                if updates.restart() {
                    tx.quit();
                }
            }
            _ => {
                if matches!(step, Step::Failed(_)) {
                    s.update_logo.blow(tx.clock());
                }
                updates.install();
            }
        })
    });
    let said = vec![("update-words", words, TEXT)];
    let icon = if logo.is_shown() {
        logo::in_line(brush, logo)
    } else {
        (brush.icon(Mark::Get, WARNING), brush.icon_side())
    };
    Some(line(brush, "update", icon, said, action, room))
}

fn open_page(version: Version, tx: &mut Tx) {
    let page = Updates::page(version);
    let unopened = strings::no_browser(&page);
    let asked = tx.open_url_then(&page, |s: &mut State, opened, tx| {
        if opened.is_err() {
            s.say(unopened, tx);
        }
    });
    debug_assert!(asked.is_ok(), "the address is ours");
}

/// A line at the top, for a moment, where no button is.
/// `top`: from the top of the window to it.
pub(crate) fn notice(words: &str, window: &Window, top: f32) -> El {
    let palette = Palette::house();
    let ink = colour::rgb(palette.ink);
    let (width, _) = window.layout.window;
    col()
        .key("notice-place")
        .absolute(0.0, window.safe[0] + top)
        .w(width)
        .items_center()
        .transition(motion::rise())
        .inert()
        .child(
            edged(window, ink)
                .key("notice")
                .min_h(48.0)
                .max_w(width - 44.0)
                .px(18.0)
                .py(12.0)
                .items_center()
                .child(
                    text(words)
                        .key("notice-words")
                        // It wraps at its own width, not at the one of the frame.
                        .max_w(width - 44.0 - 2.0 * 18.0)
                        .font(type_::words(window.layout.scale))
                        .color(colour::rgb(palette.ground))
                        .wrap(),
                ),
        )
}

/// Over the whole window, while files are held over it.
pub(crate) fn drop_here(window: &Window) -> El {
    let (width, height) = window.layout.window;
    let palette = Palette::house();
    el().key("drop-here")
        .absolute(0.0, 0.0)
        .size(width, height)
        .inert()
        .center()
        .fill(colour::rgb(palette.ground).alpha(0.9))
        .transition(motion::fade())
        .child(
            text(strings::DROP_HERE)
                .font(type_::name(50.0, window.layout.scale))
                .color(colour::words()),
        )
}

#[cfg(test)]
mod tests {
    use rune::Env;

    use crate::library::Library;
    use crate::{Source, app, strings};

    #[test]
    fn a_long_notice_stays_in_its_frame() {
        let long = "Your server no longer has this game, nor the other one.";
        for (window, scale) in [
            ((320.0, 640.0), 2.0),
            ((360.0, 800.0), 3.0),
            ((800.0, 360.0), 3.0),
            ((1280.0, 800.0), 1.0),
        ] {
            for words in [strings::NO_PLAY_YET, long] {
                let source = Source::Library(Library::new(Vec::new()));
                let mut shown = app(source).headless_runtime(window, Env::new(false, scale));
                shown.update(move |state, tx| state.say(words, tx));
                for _ in 0..40 {
                    shown.frame(1.0 / 60.0);
                }
                let place = |key: &str| shown.presented(key).expect(key).0;
                let (frame, text) = (place("notice"), place("notice-words"));
                let what = format!("{words} in {window:?}: {text:?} in {frame:?}");
                assert!(text[0] >= frame[0] + 17.0, "{what}");
                assert!(text[0] + text[2] <= frame[0] + frame[2] - 17.0, "{what}");
                assert!(text[1] >= frame[1] + 11.0, "{what}");
                assert!(text[1] + text[3] <= frame[1] + frame[3] - 11.0, "{what}");
                assert!(frame[0] >= 0.0 && frame[0] + frame[2] <= window.0, "{what}");
            }
        }
    }
}
