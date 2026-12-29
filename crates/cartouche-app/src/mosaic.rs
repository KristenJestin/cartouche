//! The home: a mosaic of the player's games. The last one played is the large card, with its last
//! picture, and Continue one press away; the others are smaller ones, sized by their rank.

mod places;

use std::time::SystemTime;

use cartouche_core::layout::{Button as Console, Rect};
use cartouche_input::{Action, Of};
use rune::{
    Align, BlendMode, Color, El, ImageFilter, PixelsWrap, ScrollPos, ScrollSpec, Tx, col, el, row,
    text,
};

pub(crate) use self::places::Card;
use self::places::{Other, Places, Room};
use crate::brush::{Brush, Button, lit, pressable};
use crate::card::{Cut, Kind};
use crate::controls::CHANGE_KEYS;
use crate::home::{HOME, State};
use crate::library::{Console as Made, Game, Place};
use crate::logo::{self, Logo};
use crate::looks::{self, Look, Subject, Wanted};
use crate::pages::{self, Line, Window};
use crate::palette::{DIM, Palette, Rgb, TEXT};
use crate::passage::{HomeSeen, Passage};
use crate::press::Pose;
use crate::saves;
use crate::sprites::{BASE, Mark, OUTLINE};
use crate::strings;
use crate::theme::{colour, motion, size};

/// The button that plays the last game.
pub(crate) const RESUME: &str = "resume";
/// The large card, and the button that opens all the games.
const FRONT: &str = "front";
pub(crate) const ALL: &str = "all-games";
/// What is said at the top of the home.
pub(crate) const BAND: &str = "band-lines";

/// How the names of the cards of the other games start.
pub(crate) const CARD: &str = "card-";

/// What the card of another game is named, by its rank.
fn card_key(rank: usize) -> String {
    format!("{CARD}{rank}")
}

/// The home, when there is a game to show.
pub(crate) fn mosaic(s: &State, window: &Window, games: &[Game], now: SystemTime) -> Vec<El> {
    let brush = s.brush(Palette::house());
    let band = Band::new(s, window);
    let places = places(s, window, games, band.height);
    let is_bare = s.passage.as_ref().map(Passage::home_seen) == Some(HomeSeen::Words);
    let front = front(s, &games[0], &places.front, is_bare, now);
    let mut inside: Vec<(El, Rect)> = Vec::new();
    let mut beside = Vec::new();
    if window.is_upright() {
        inside.push((front, places.front.place));
    } else {
        beside.push(at(front, places.front.place));
    }
    for (rank, card) in places.others.iter().enumerate() {
        let (rank, place) = (rank + 1, card.place);
        inside.push((other(s, rank, &games[rank], card, now), place));
    }
    if let Some(place) = places.free {
        inside.push((free(&brush, place, place.height > 90.0), place));
    }
    let list = places.list;
    let content = el()
        .key("content")
        .w_full()
        .h(places.long)
        .children(inside.into_iter().map(|(card, place)| {
            card.absolute(place.x - list.x, place.y - list.y)
                .size(place.width, place.height)
        }));
    let scroll = at(col().key(HOME), list)
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(|s: &mut State, at: ScrollPos, tx: &mut Tx| {
            s.home_scrolled(at, tx);
        })
        .child(content);
    let tools = at(tools(&brush, window, places.tools.width), places.tools);
    // In the order the keyboard goes through them.
    let mut all = vec![band.row(window)];
    all.extend(beside);
    if window.is_upright() {
        all.extend([scroll, tools]);
    } else {
        all.extend([tools, scroll]);
    }
    all.extend(places.hints.map(|place| at(hints(s, &brush), place)));
    all
}

fn at(what: El, place: Rect) -> El {
    what.absolute(place.x, place.y)
        .size(place.width, place.height)
}

fn places(s: &State, window: &Window, games: &[Game], band: f32) -> Places {
    let layout = window.layout;
    let brush = s.brush(Palette::house());
    let room = Room {
        shape: layout.shape,
        window: layout.window,
        safe: window.safe,
        band,
        tools: width_of(&brush, &tools_named()),
        grid: brush.grid,
    };
    let shown = places::shown(layout.shape, games.len() - 1);
    let others = games[1..=shown].iter().map(|game| Other {
        console: game.console,
        has_image: game.picture.is_some() || game.cover.is_some(),
    });
    room.places(&others.collect::<Vec<_>>())
}

/// What is beside a card for the arrows: the one of its line on that side, or the large one at the
/// left of all. `None`: there is nothing. `on`: the key of the card.
pub(crate) fn beside(s: &State, on: &str, is_right: bool) -> Option<String> {
    let window = s.window()?;
    let games = s.library.as_ref()?.games();
    let rank: usize = on.strip_prefix(CARD)?.parse().ok()?;
    let places = places(s, &window, games, Band::new(s, &window).height);
    let line = |rank: usize| {
        let card = places.others.get(rank.checked_sub(1)?)?;
        Some(card.place.y)
    };
    let other = if is_right { rank + 1 } else { rank - 1 };
    if line(rank).is_some() && line(other) == line(rank) {
        Some(card_key(other))
    } else {
        (!is_right && !window.is_upright()).then(|| RESUME.to_owned())
    }
}

/// What a game is pressed by on the home, and what of it takes the keyboard: its card, or the button
/// that leads to it.
pub(crate) fn door_to(s: &State, game: &Game) -> (String, String) {
    let games = s.library.as_ref().map(|library| library.games());
    let games = games.unwrap_or_default();
    let rank = games.iter().position(|one| one.is(game));
    let shown = s.window().map_or(0, |window| {
        places::shown(window.layout.shape, games.len().saturating_sub(1))
    });
    match rank {
        Some(0) => (FRONT.into(), RESUME.into()),
        Some(rank) if rank <= shown => (card_key(rank), card_key(rank)),
        _ => (ALL.into(), ALL.into()),
    }
}

/// Where a picture of this size is on the large card, as long as nothing scrolled.
pub(crate) fn picture_place(s: &State, window: &Window, size: (usize, usize)) -> Option<[f32; 4]> {
    let games = s.library.as_ref()?.games();
    let front = (!games.is_empty()).then(|| places(s, window, games, Band::new(s, window).height));
    let front = front?.front;
    let [x, y, width, height] = front
        .cut
        .picture_at(size)
        .map(|side| side as f32 / window.layout.scale);
    Some([front.place.x + x, front.place.y + y, width, height])
}

/// The middle of the picture of the large card.
pub(crate) fn middle(s: &State, window: &Window) -> Option<(f32, f32)> {
    let games = s.library.as_ref()?.games();
    let front = (!games.is_empty()).then(|| places(s, window, games, Band::new(s, window).height));
    let front = front?.front;
    let gone = if window.is_upright() { s.home_y } else { 0.0 };
    let high = f32::from(front.cut.picture[3]) * s.brush(Palette::house()).grid.dot;
    let Rect { x, y, width, .. } = front.place;
    Some((x + width / 2.0, y + high / 2.0 - gone))
}

pub(crate) fn wanted(game: &Game, cut: Cut) -> Wanted {
    Wanted {
        game: Subject::of(game),
        room: looks::Room::Card(cut),
    }
}

/// How the game that is shown large is asked for.
pub(crate) fn front_look(s: &State, window: &Window) -> Option<Wanted> {
    let games = s.library.as_ref()?.games();
    let game = games.first()?;
    let places = places(s, window, games, Band::new(s, window).height);
    Some(wanted(game, places.front.cut))
}

/// How a game looks on its card, and its colours, which are known before.
pub(crate) fn look(s: &State, game: &Game, cut: Cut) -> (Option<Look>, Palette) {
    let look = s
        .looks
        .as_ref()
        .and_then(|looks| looks.get(&wanted(game, cut)));
    let palette = look.as_ref().map(|look| look.palette);
    (look, palette.unwrap_or_else(|| s.palette_of(game)))
}

/// The card of the last game played.
fn front(s: &State, game: &Game, card: &Card, is_bare: bool, now: SystemTime) -> El {
    let (look, palette) = look(s, game, card.cut);
    let brush = s.brush(palette);
    let mut said = Said::of(game, now);
    if matches!(
        s.passage.as_ref().and_then(Passage::starting),
        Some((true, _))
    ) {
        said.lines = vec![strings::STARTING.into()];
    }
    // What is drawn on it is a picture for who does not see it.
    let label = said.whole(game);
    let logo = Some(&s.front_logo);
    let mut face = face(&brush, game, card, look.as_ref(), &said, is_bare, logo);
    // Pressed five times in a row, its name opens the hidden measure.
    let [x, y, width, height] = card.cut.sign.map(|dots| f32::from(dots) * brush.grid.dot);
    face = face.child(
        el().key("title")
            .absolute(x, y)
            .size(width, height)
            .on_press(|s: &mut State, tx: &mut Tx| s.name_pressed(tx)),
    );
    if let Some(place) = card.buttons {
        face = face
            .children(said.percent.map(|percent| {
                let y = place.y - 3.0 * brush.grid.dot;
                bar(&brush, percent, Rect::new(place.x, y, place.width, 0.0))
            }))
            .child(at(buttons(s, &brush, game, &said, place), place));
    }
    stood(el().key(FRONT), &brush, card, Pose::Rest, face)
        .role("group")
        .label(label)
}

/// The card of another one, on the home.
fn other(s: &State, rank: usize, game: &Game, card: &Card, now: SystemTime) -> El {
    pressed_card(s, card_key(rank), game, card, now)
}

/// A card that is pressed whole, here and in the grid of all the games.
pub(crate) fn pressed_card(
    s: &State,
    key: String,
    game: &Game,
    card: &Card,
    now: SystemTime,
) -> El {
    let (look, palette) = look(s, game, card.cut);
    let brush = s.brush(palette);
    let mut said = Said::of(game, now);
    let label = said.whole(game);
    if card.cut.is_named_below {
        said.lines = vec![game.title.clone()];
    }
    let pose = brush.pose_of(&key);
    let mut face = face(&brush, game, card, look.as_ref(), &said, false, None);
    let dot = brush.grid.dot;
    let (wide, high) = (
        f32::from(card.cut.width) * dot,
        f32::from(card.cut.height) * dot,
    );
    if let Some(percent) = said.percent {
        let place = Rect::new(4.0 * dot, high - 4.0 * dot, wide - 8.0 * dot, 0.0);
        face = face.child(bar(&brush, percent, place));
    }
    let game = game.clone();
    let card = stood(
        lit(el().key(key.clone()), key.clone()),
        &brush,
        card,
        pose,
        face,
    )
    .role("button")
    .label(label);
    // Over those around it: its ring needs the room.
    let card = if pose == Pose::Focus {
        card.paint_order(1)
    } else {
        card
    };
    pressable(
        card,
        key,
        std::rc::Rc::new(move |s: &mut State, tx: &mut Tx| s.open_card(&game, tx)),
    )
}

/// A face on what it stands on.
fn stood(what: El, brush: &Brush, card: &Card, pose: Pose, face: El) -> El {
    let dot = brush.grid.dot;
    let (width, height) = (usize::from(card.cut.width), usize::from(card.cut.height));
    what.child(brush.stand((width, height + BASE), brush.palette.card.base, pose))
        .child(
            face.absolute(0.0, pose.lower() as f32 * dot)
                .size(width as f32 * dot, height as f32 * dot),
        )
}

/// What a card shows of its game. `is_bare`: its picture is under the whole home, on its way to the
/// game or back. `logo`: what is before its line, of the large one.
fn face(
    brush: &Brush,
    game: &Game,
    card: &Card,
    look: Option<&Look>,
    said: &Said,
    is_bare: bool,
    logo: Option<&Logo>,
) -> El {
    let (cut, dot) = (card.cut, brush.grid.dot);
    let wide = f32::from(cut.width) * dot;
    let mut face = el()
        .children(drawn(brush, game, cut, look, is_bare))
        .child(console(brush, game.console).absolute(0.0, 0.0));
    if let Some(mark) = said.elsewhere {
        let side = 17.0 * dot;
        let place = Rect::new(0.0, 0.0, side, side);
        face = face.child(
            el().key("elsewhere")
                .absolute(wide - side, 0.0)
                .size(side, side)
                .inert()
                .fill(colour::rgb(OUTLINE))
                .child(brush.small_mark(mark, TEXT, (0.0, 0.0), place)),
        );
    }
    face.children(card.line.map(|place| {
        let words = said.line(brush, place.width);
        let needs = rune::text::measure(words, &[], brush.words(), None).0;
        let logo = logo.and_then(|logo| logo::before_line(brush, logo, needs, place.width));
        let line = text(words)
            .key("line")
            .font(brush.words())
            .color(colour::words())
            .truncate();
        let line = at(row(), place).inert().children(logo).child(line);
        if cut.kind == Kind::Small {
            line.justify_center()
        } else {
            line
        }
    }))
}

/// A game in its cut: its picture, what is drawn over it, and its name when that is not drawn.
pub(crate) fn drawn(
    brush: &Brush,
    game: &Game,
    cut: Cut,
    look: Option<&Look>,
    is_bare: bool,
) -> Vec<El> {
    let (dot, scale) = (brush.grid.dot, brush.grid.scale);
    let (wide, high) = (f32::from(cut.width) * dot, f32::from(cut.height) * dot);
    let mut all = Vec::new();
    let whole = |what: El| what.absolute(0.0, 0.0).size(wide, high).inert();
    let [x, y, width, height] = cut.picture.map(|dots| f32::from(dots) * dot);
    if let Some(look) = look {
        if let Some(picture) = look.picture.as_ref().filter(|_| !is_bare) {
            let [left, top, w, h] = cut.picture_at(picture.size).map(|side| side as f32 / scale);
            all.push(
                el().key("picture")
                    .absolute(x, y)
                    .size(width, height)
                    .inert()
                    .pixels_wrap(
                        picture.image.pixels(),
                        [left - x, top - y, w, h],
                        PixelsWrap::Extend,
                    )
                    .image_filter(ImageFilter::Nearest),
            );
        }
        if is_bare {
            // Through all that is under: the home is drawn apart, see `Passage::over_home`.
            all.push(
                el().key("hole")
                    .absolute(x, y)
                    .size(width, height)
                    .inert()
                    .fill(Color::BLACK)
                    .blend_mode(BlendMode::DstOut),
            );
        }
        all.push(
            whole(el().key("look"))
                .pixels(look.image.pixels())
                .image_filter(ImageFilter::Nearest),
        );
    } else {
        // For a moment, while it is drawn.
        let ground = if matches!(cut.kind, Kind::Page { .. }) {
            el().absolute(x, y).size(width, height).inert()
        } else {
            whole(el())
        };
        all.push(
            ground
                .key("ground")
                .fill(colour::rgb(brush.palette.card.tones[1])),
        );
    }
    if !cut.is_named_below && look.is_some_and(|look| !look.is_named) {
        let [x, y, width, height] = cut.sign.map(|dots| f32::from(dots) * dot);
        let lines = (height / (16.0 * dot)).floor().max(1.0) as usize;
        let name = text(&game.title)
            .font(brush.words())
            .color(colour::words())
            .max_lines(lines);
        let name = row()
            .absolute(x + 2.0 * dot, y)
            .size(width - 4.0 * dot, height)
            .inert()
            .child(name);
        all.push(match cut.kind {
            Kind::Small => name.center(),
            Kind::Page {
                is_centred: true, ..
            } => name.items_end().justify_center(),
            _ => name.items_end(),
        });
    }
    all
}
/// Of which console a game is.
pub(crate) fn console(brush: &Brush, console: Made) -> El {
    let dot = brush.grid.dot;
    let (mark, icon) = match console {
        Made::Gba => (Mark::Gba, 19.0 * dot),
        Made::Ds => (Mark::Ds, 11.0 * dot),
    };
    let high = 17.0 * dot;
    row()
        .key("console")
        .h(high)
        .pl(4.0 * dot)
        .pr(3.0 * dot)
        .gap(3.0 * dot)
        .items_center()
        .inert()
        .fill(colour::rgb(OUTLINE))
        .child(el().size(icon, high).child(brush.small_mark(
            mark,
            TEXT,
            (0.0, 0.0),
            Rect::new(0.0, 0.0, icon, high),
        )))
        .child(
            text(console.short_name())
                .font(brush.words())
                .color(colour::words()),
        )
}

/// How much of a game came, in whole squares.
pub(crate) fn bar(brush: &Brush, percent: u64, place: Rect) -> El {
    let dot = brush.grid.dot;
    let here = brush.grid.dots(place.width * percent as f32 / 100.0);
    el().key("progress")
        .absolute(place.x, place.y)
        .size(place.width, 2.0 * dot)
        .inert()
        .fill(colour::rgb(brush.palette.card.deep))
        .child(
            el().size(if percent == 0 { 0.0 } else { here }, 2.0 * dot)
                .fill(colour::rgb(brush.palette.card.main.face)),
        )
}

/// What the last game is played with, and its saves.
fn buttons(s: &State, brush: &Brush, game: &Game, said: &Said, place: Rect) -> El {
    const GAP: f32 = 10.0;
    let grid = brush.grid;
    let of = game.clone();
    let main = main_button(s, RESUME, game, said);
    let saves = Button {
        label: Some(strings::EARLIER_SAVES.into()),
        colours: Some(brush.palette.card.second),
        ..Button::new(saves::SAVES, Mark::Saves, strings::SAVES, move |s, tx| {
            s.open_saves_of(&of, tx);
        })
    };
    let high = grid.dots(place.height);
    // The name of the main one is always whole. The other one has its own as long as it can.
    let free = place.width - GAP - brush.needs(&main);
    let named = Button {
        mark: None,
        ..saves.clone()
    };
    let (saves, beside) = [saves.clone(), named]
        .into_iter()
        .map(|saves| (brush.needs(&saves), saves))
        .find(|(needed, _)| *needed <= free)
        .map_or(
            (saves.alone(), grid.dots(size::TOUCH)),
            |(needed, saves)| (saves, needed),
        );
    let most = if s.window().is_some_and(|window| window.is_wide()) {
        380.0
    } else {
        300.0
    };
    let wide = grid.dots((place.width - beside - GAP).min(most));
    row()
        .key("buttons")
        .gap(GAP)
        .child(brush.button(main, (wide, high), (0.0, 0.0)))
        .child(brush.button(saves, (beside, high), (0.0, 0.0)))
}

/// Continue, Play, Get this game, Get the rest or Stop: whatever the game is ready for.
pub(crate) fn main_button(s: &State, key: &str, game: &Game, said: &Said) -> Button {
    let pressed = game.clone();
    Button {
        label: Some(format!("{}, {}", said.action, game.title)),
        is_held: s.passage.as_ref().is_some_and(Passage::is_pressed),
        ..Button::new(key, said.mark, said.action, move |s, tx| {
            s.press_game(&pressed, tx);
        })
    }
    .main()
}

/// Between two of the buttons that are always there.
const TOOL_GAP: f32 = 10.0;

/// All games, Add and Keys.
fn tools_marked() -> [Button; 3] {
    [
        pages::all_button(ALL),
        pages::add_button("add"),
        pages::keys_button(CHANGE_KEYS),
    ]
}

/// Without their icons, which say less than their names.
fn tools_named() -> [Button; 3] {
    tools_marked().map(|one| Button { mark: None, ..one })
}

fn width_of(brush: &Brush, all: &[Button]) -> f32 {
    let needed: f32 = all.iter().map(|one| brush.needs(one) + TOOL_GAP).sum();
    needed - TOOL_GAP
}

/// They are always there with their names.
fn tools(brush: &Brush, window: &Window, room: f32) -> El {
    let grid = brush.grid;
    let mut all = tools_marked();
    if width_of(brush, &all) > room {
        all = tools_named();
    }
    let more = if window.is_upright() {
        ((room - width_of(brush, &all)) / 3.0).max(0.0)
    } else {
        0.0
    };
    let high = grid.dots(places::TOOLS);
    let [first, second, third] = all.map(|one| {
        let wide = grid.dots(brush.needs(&one) + more);
        brush.button(one, (wide, high), (0.0, 0.0))
    });
    row()
        .key("tools")
        .justify_between()
        .child(first)
        .child(row().gap(TOOL_GAP).child(second).child(third))
}

/// Where the next game will be. `says_from`: it has the room to say where from.
pub(crate) fn free(brush: &Brush, place: Rect, says_from: bool) -> El {
    const KEY: &str = "add-card";
    let dot = brush.grid.dot;
    let pose = brush.pose_of(KEY);
    let count = |side: f32| (side / dot).round() as usize;
    let ink = if pose == Pose::Focus { TEXT } else { DIM };
    let words = |words: &'static str, ink: Rgb| {
        text(words)
            .font(brush.words())
            .color(colour::rgb(ink))
            .align(Align::Center)
            .wrap()
    };
    let inside = col()
        .absolute(0.0, pose.lower().max(0) as f32 * dot)
        .size(place.width, place.height)
        .px(8.0 * dot)
        .gap(4.0 * dot)
        .center()
        .inert()
        .child(brush.icon(Mark::Add, ink))
        .child(words(strings::ADD_GAME, TEXT))
        .children(says_from.then(|| words(strings::FROM_WHERE, DIM)));
    let what = lit(el().key(KEY), KEY.into())
        .role("button")
        .label(strings::ADD_GAME)
        .child(brush.dashes((count(place.width), count(place.height))))
        .children((pose == Pose::Focus).then(|| {
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .inert()
                .border(2.0 * dot, colour::words())
        }))
        .child(inside);
    pressable(what, KEY.into(), std::rc::Rc::new(State::open_add))
}

/// The keys of a computer's keyboard, or those of the gamepad when that is what is used.
fn hints(s: &State, brush: &Brush) -> El {
    let on_pad = |button: Console| -> Option<String> {
        let of = Of::pad(s.controls.pads.in_hands()?);
        let mut all = s.controls.store.keys(&of).all();
        let (_, keys) = all.find(|(each, _)| *each == Action::Button(button))?;
        Some(s.controls.key_name(&of, keys.first()?))
    };
    let dot = brush.grid.dot;
    let hint = |key: &str, pad: Option<Console>, does: &'static str| {
        let cap = if s.controls.by_pad {
            pad.and_then(on_pad)?
        } else {
            key.to_owned()
        };
        let cap = row()
            .h(16.0 * dot)
            .px(4.0 * dot)
            .items_center()
            .fill(colour::words())
            .child(text(cap).font(brush.words()).color(colour::rgb(OUTLINE)));
        let does = text(does).font(brush.words()).color(colour::words_dim());
        Some(row().gap(5.0 * dot).items_center().child(cap).child(does))
    };
    let is_on_card = s.focused.as_deref().is_some_and(|on| on.starts_with(CARD));
    let enter = if is_on_card {
        strings::OPEN
    } else {
        strings::PLAY
    };
    let all = [
        hint(strings::ENTER, Some(Console::A), enter),
        hint("S", Some(Console::X), strings::SAVES),
        hint("G", Some(Console::Y), strings::ALL_GAMES),
        hint(strings::ARROWS, None, strings::MOVE),
    ];
    row()
        .key("hints")
        .gap(16.0 * dot)
        .center()
        .inert()
        .a11y_hidden()
        .children(all.into_iter().flatten())
}

/// What is said of a game, and what pressing it does.
pub(crate) struct Said {
    /// The same in fewer and fewer words: a card has the room it has.
    pub lines: Vec<String>,
    action: &'static str,
    mark: Mark,
    /// Of it that came to the device.
    pub percent: Option<u64>,
    /// The game is not here, or not whole.
    elsewhere: Option<Mark>,
}

impl Said {
    pub(crate) fn of(game: &Game, now: SystemTime) -> Said {
        let here = |lines: Vec<String>, action| Said {
            lines,
            action,
            mark: Mark::Play,
            percent: None,
            elsewhere: None,
        };
        let (done, total, downloading) = match (&game.place, game.last_played) {
            (Place::OnDevice(_), Some(at)) => {
                return here(saves::list::when_played(at, now), strings::CONTINUE);
            }
            (Place::OnDevice(_), None) => {
                let never = [strings::NEVER_PLAYED, strings::NEW];
                return here(never.map(str::to_owned).into(), strings::PLAY);
            }
            (
                Place::Elsewhere {
                    done,
                    total,
                    downloading,
                },
                _,
            ) => (*done, *total, *downloading),
        };
        let percent = pages::percent(done, total);
        let (lines, action, mark, percent) = if downloading {
            let lines = strings::coming_down(percent);
            (lines, strings::STOP, Mark::Stop, Some(percent))
        } else if done > 0 {
            let lines = strings::partly_here(percent);
            (lines, strings::GET_REST, Mark::Get, Some(percent))
        } else {
            (
                strings::not_here_yet(total),
                strings::GET_GAME,
                Mark::Get,
                None,
            )
        };
        Said {
            lines,
            action,
            mark,
            percent,
            elsewhere: Some(mark),
        }
    }

    /// All a card says, for a screen reader.
    pub(crate) fn whole(&self, game: &Game) -> String {
        format!("{}, {}, {}", game.title, game.console.name(), self.lines[0])
    }

    /// The most that is said in so much room.
    pub(crate) fn line(&self, brush: &Brush, room: f32) -> &str {
        let fits = |line: &&String| rune::text::measure(line, &[], brush.words(), None).0 <= room;
        let line = self.lines.iter().find(fits).or(self.lines.last());
        line.map_or("", String::as_str)
    }
}

/// What is said at the top, of the player's server, of the saves it does not have, or of a newer
/// version: the cards are under it.
struct Band {
    lines: Vec<Line>,
    height: f32,
}

impl Band {
    fn new(s: &State, window: &Window) -> Band {
        let (left, right) = Band::sides(window);
        let room = window.layout.window.0 - left - right;
        let lines = pages::news(s, &s.brush(Palette::house()), room);
        let high: f32 = lines.iter().map(|line| line.height).sum();
        Band {
            height: if lines.is_empty() { 0.0 } else { high + 4.0 },
            lines,
        }
    }

    fn sides(window: &Window) -> (f32, f32) {
        let [_, right, _, left] = window.safe;
        let margin = if window.is_upright() { 16.0 } else { 28.0 };
        (left + margin, right + margin)
    }

    fn row(self, window: &Window) -> El {
        let (left, right) = Band::sides(window);
        let place = Rect::new(
            left,
            window.safe[0] + 4.0,
            window.layout.window.0 - left - right,
            self.height,
        );
        if self.lines.is_empty() {
            return el().key("no-band");
        }
        at(col().key("band"), place)
            .transition(motion::fade())
            .child(
                col()
                    .key(BAND)
                    .w_full()
                    .children(self.lines.into_iter().map(|line| line.row)),
            )
    }
}
