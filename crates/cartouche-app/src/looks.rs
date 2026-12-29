//! What each game looks like, ready to be shown: made away from the interface's thread, sent to the
//! graphics card a few per image shown, and forgotten past a fixed size.
//!
//! Rune draws a small picture that is not on the card yet by copying it there itself, on the
//! interface's thread, into a sheet it shares with others and enlarges when it is full: that is
//! what a fast scroll must never meet. `Image::warm` sends each from another thread, into a texture
//! of its own, and it is only shown once it is there.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use rune::{ImageCache, ImageLimits, Waker, raster_rgba_contain};

use crate::card::{self, Cut, Has, Kind};
use crate::library::Game;
use crate::palette::{Palette, Rgb};
use crate::pixel::{Art, Frame, Image, compose, first_letter};
use crate::play::Lent;
use crate::sprites::Sprite;

/// What they may take in memory: more than two hundred cards of the grid on a phone, which weigh little.
pub const MOST_BYTES: usize = 16 << 20;
/// Sent to the graphics card per image shown.
const SENT_PER_FRAME: usize = 2;
/// Without a graphics card (a test, a machine that draws in software) nothing says that one
/// arrived: it is shown after this long, in seconds.
const PATIENCE: f64 = 0.25;
/// Those asked for before were scrolled past.
const MOST_AWAITED: usize = 64;
/// How long the last picture of a game just left is awaited: it is being written.
const LETTING_GO: Duration = Duration::from_secs(1);

/// What says how a game looks. When it changes, the game has to be drawn again. The default one is
/// the app itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Subject {
    is_game: bool,
    /// Of the app itself: its ground alone, for the logo that moves over it.
    is_ground: bool,
    name: String,
    cover: Option<PathBuf>,
    logo: Option<PathBuf>,
    picture: Option<PathBuf>,
    /// Its picture is another one after each time.
    played: Option<SystemTime>,
}

impl Subject {
    pub fn of(game: &Game) -> Subject {
        Subject {
            is_game: true,
            is_ground: false,
            name: game.title.clone(),
            cover: game.cover.clone(),
            logo: game.logo.clone(),
            picture: game.picture.clone(),
            played: game.last_played,
        }
    }

    /// A game the library does not know.
    pub fn named(title: &str) -> Subject {
        Subject {
            is_game: true,
            name: title.to_owned(),
            ..Subject::default()
        }
    }

    /// What is behind the logo of the app.
    pub(crate) fn ground() -> Subject {
        Subject {
            is_ground: true,
            ..Subject::default()
        }
    }

    /// Without where the player left it: with its cover, or its letter.
    pub fn without_picture(self) -> Subject {
        Subject {
            picture: None,
            ..self
        }
    }

    /// Its logo comes after it: until it is drawn the name stays.
    fn is_same_game(&self, other: &Subject) -> bool {
        (&self.name, &self.cover) == (&other.name, &other.cover)
    }

    /// The colours it has before anything is read: right for a game without an image, a guess
    /// otherwise.
    pub fn first_palette(&self) -> Palette {
        if self.is_game && self.cover.is_none() && self.picture.is_none() {
            Palette::named(&self.name)
        } else {
            Palette::house()
        }
    }
}

/// What a game is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Room {
    /// An image that fills it.
    Frame(Frame),
    /// A card of the home.
    Card(Cut),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Wanted {
    pub game: Subject,
    pub room: Room,
}

/// A game ready to be shown.
#[derive(Clone)]
pub struct Look {
    pub image: rune::Image,
    pub palette: Palette,
    /// Under the image of a card, which has holes.
    pub picture: Option<Picture>,
    /// Whether a card says which game it is: our letters are not those of every name.
    pub is_named: bool,
}

impl Look {
    fn images(&self) -> impl Iterator<Item = &rune::Image> {
        let picture = self.picture.as_ref().map(|picture| &picture.image);
        std::iter::once(&self.image).chain(picture)
    }
}

#[derive(Clone)]
pub struct Picture {
    pub image: rune::Image,
    pub size: (usize, usize),
    /// The game's own screen, whole, where the player left it.
    pub is_last: bool,
}

struct Made {
    image: Sprite,
    /// And whether it is the last one of the game.
    picture: Option<(Art, bool)>,
    palette: Palette,
    is_named: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Decoding,
    Sent { at: f64 },
    Shown { on_card: bool },
}

struct Kept {
    /// `None` while it is being made.
    look: Option<(Look, Stage)>,
    bytes: usize,
    asked: u64,
}

#[derive(Default)]
struct Shelf {
    looks: HashMap<Arc<Wanted>, Kept>,
    /// Those that are not shown yet.
    waiting: Vec<Arc<Wanted>>,
    bytes: usize,
    /// Counts the requests: the one asked for the longest ago goes first.
    asked: u64,
}

impl Shelf {
    fn remove(&mut self, wanted: &Arc<Wanted>) {
        if let Some(kept) = self.looks.remove(wanted) {
            self.bytes -= kept.bytes;
            self.waiting.retain(|other| other != wanted);
        }
    }

    fn make_room(&mut self) {
        while self.bytes > MOST_BYTES
            && let Some(oldest) = self
                .looks
                .iter()
                .min_by_key(|(_, kept)| kept.asked)
                .map(|(wanted, _)| wanted.clone())
        {
            self.remove(&oldest);
        }
    }
}

/// What a turn of `Looks::advance` came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// One can now be shown: the view is out of date.
    pub arrived: bool,
    /// Look again at the next image: some wait for their turn, or are on their way.
    pub hurry: bool,
}

#[derive(Default)]
struct Desk {
    /// The last one asked for is on the screen: it is made first.
    asked: Vec<Arc<Wanted>>,
    made: Vec<(Arc<Wanted>, Made)>,
    ended: bool,
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    told: Condvar,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Looks {
    images: ImageCache,
    shared: Arc<Shared>,
    // The view asks for them and only has `&State`.
    shelf: RefCell<Shelf>,
}

impl Looks {
    pub fn new(waker: Waker) -> Self {
        let shared = Arc::new(Shared::default());
        // One reads and draws while the other waits for the disk.
        for _ in 0..2 {
            let (theirs, waker) = (shared.clone(), waker.clone());
            // Without them the games have no image, and all the rest.
            let _ = std::thread::Builder::new()
                .name("looks".into())
                .spawn(move || make(&theirs, &waker));
        }
        Looks {
            images: ImageCache::new(waker),
            shared,
            shelf: RefCell::default(),
        }
    }

    /// How a game looks, or `None` while that is not ready. The first request starts the work;
    /// meanwhile, the same game as it was before.
    pub fn get(&self, wanted: &Wanted) -> Option<Look> {
        let mut shelf = self.shelf.borrow_mut();
        let shelf = &mut *shelf;
        shelf.asked += 1;
        if let Some((name, _)) = shelf.looks.get_key_value(wanted) {
            let name = name.clone();
            let kept = shelf.looks.get_mut(&name)?;
            kept.asked = shelf.asked;
            if let Some((look, stage)) = &mut kept.look {
                // The card forgets what it has not drawn for a while: send it again.
                if *stage == (Stage::Shown { on_card: true })
                    && !look.images().all(rune::Image::is_resident)
                {
                    *stage = Stage::Decoding;
                    shelf.waiting.push(name);
                } else if matches!(stage, Stage::Shown { .. }) {
                    return Some(look.clone());
                }
            }
        } else {
            let wanted = Arc::new(wanted.clone());
            shelf.waiting.push(wanted.clone());
            let kept = Kept {
                look: None,
                bytes: 0,
                asked: shelf.asked,
            };
            shelf.looks.insert(wanted.clone(), kept);
            let mut desk = self.shared.desk();
            desk.asked.push(wanted);
            let passed = (desk.asked.len() > MOST_AWAITED).then(|| desk.asked.remove(0));
            drop(desk);
            if let Some(passed) = passed {
                shelf.remove(&passed);
            }
            self.shared.told.notify_one();
        }
        shelf
            .looks
            .iter()
            .filter(|(other, _)| other.room == wanted.room && other.game.is_same_game(&wanted.game))
            .filter_map(|(_, kept)| match &kept.look {
                Some((look, Stage::Shown { .. })) => Some((kept.asked, look)),
                _ => None,
            })
            .max_by_key(|(asked, _)| *asked)
            .map(|(_, look)| look.clone())
    }

    /// Whether this one is what is shown, and not the same game as it was before.
    pub(crate) fn is_shown(&self, wanted: &Wanted) -> bool {
        let shelf = self.shelf.borrow();
        let kept = shelf.looks.get(wanted);
        kept.is_some_and(|kept| matches!(kept.look, Some((_, Stage::Shown { .. }))))
    }

    /// The colours of a game, if one of its images was made.
    pub fn palette(&self, game: &Subject) -> Option<Palette> {
        let shelf = self.shelf.borrow();
        let looks = shelf.looks.iter().filter_map(|(wanted, kept)| {
            let (look, _) = kept.look.as_ref()?;
            let is_it = wanted.game.is_same_game(game);
            let rank = (wanted.game.logo == game.logo, kept.asked);
            is_it.then_some((rank, look.palette))
        });
        // Its logo says more of its colours than its cover, and what is on the screen more than
        // what was there before it.
        let best = looks.max_by_key(|(rank, _)| *rank);
        best.map(|(_, palette)| palette)
    }

    /// Moves the waiting ones on. Called at each image, with its time in seconds.
    pub fn advance(&self, now: f64) -> Progress {
        let mut progress = Progress::default();
        let mut shelf = self.shelf.borrow_mut();
        let made = std::mem::take(&mut self.shared.desk().made);
        for (wanted, made) in made {
            // It may have been scrolled past meanwhile.
            let Some(kept) = shelf.looks.get_mut(&wanted) else {
                continue;
            };
            let mut bytes = 0;
            let mut image = |(width, height): (usize, usize), rgba: Vec<u8>| {
                // With the smaller copies Rune makes of it.
                bytes += width * height * 4 * 4 / 3;
                self.images.rgba(width as u32, height as u32, rgba)
            };
            let Sprite {
                width,
                height,
                rgba,
            } = made.image;
            let look = Look {
                image: image((width, height), rgba),
                palette: made.palette,
                picture: made.picture.map(|(art, is_last)| {
                    let size = (art.width, art.height);
                    Picture {
                        image: image(size, art.into_rgba()),
                        size,
                        is_last,
                    }
                }),
                is_named: made.is_named,
            };
            let before = std::mem::replace(&mut kept.bytes, bytes);
            kept.look = Some((look, Stage::Decoding));
            // Forgotten while it was being made, then asked for again, it is made twice.
            shelf.bytes = shelf.bytes - before + bytes;
        }
        let mut sent = 0;
        let Shelf { looks, waiting, .. } = &mut *shelf;
        // The last ones asked for are those on the screen.
        waiting.sort_by_key(|wanted| std::cmp::Reverse(looks[wanted].asked));
        waiting.retain(|wanted| {
            let Some(Some((look, stage))) = looks.get_mut(wanted).map(|kept| &mut kept.look) else {
                return true;
            };
            match *stage {
                Stage::Decoding if look.images().all(rune::Image::is_ready) => {
                    progress.hurry = true;
                    if sent < SENT_PER_FRAME {
                        sent += 1;
                        look.images().for_each(|image| {
                            image.warm();
                        });
                        *stage = Stage::Sent { at: now };
                    }
                }
                Stage::Decoding => progress.hurry = true,
                Stage::Sent { at } => {
                    let on_card = look.images().all(rune::Image::is_resident);
                    if on_card || now - at >= PATIENCE {
                        *stage = Stage::Shown { on_card };
                        progress.arrived = true;
                        return false;
                    }
                    progress.hurry = true;
                }
                Stage::Shown { .. } => {}
            }
            true
        });
        shelf.make_room();
        progress
    }

    /// Whether everything asked for is shown.
    pub fn is_settled(&self) -> bool {
        self.shelf.borrow().waiting.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.shelf.borrow().bytes
    }

    pub fn len(&self) -> usize {
        self.shelf.borrow().looks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets everything: the measure starts as the app does.
    pub fn clear(&self) {
        self.shared.desk().asked.clear();
        *self.shelf.borrow_mut() = Shelf::default();
    }
}

impl Drop for Looks {
    fn drop(&mut self) {
        self.shared.desk().ended = true;
        self.shared.told.notify_all();
    }
}

fn make(shared: &Shared, waker: &Waker) {
    loop {
        let waits = |desk: &mut Desk| desk.asked.is_empty() && !desk.ended;
        let desk = shared.told.wait_while(shared.desk(), waits);
        let mut desk = desk.unwrap_or_else(PoisonError::into_inner);
        if desk.ended {
            return;
        }
        let Some(wanted) = desk.asked.pop() else {
            continue;
        };
        drop(desk);
        let made = match &wanted.room {
            Room::Frame(frame) => framed(&wanted.game, *frame),
            Room::Card(cut) => carded(&wanted.game, cut),
        };
        shared.desk().made.push((wanted, made));
        waker();
    }
}

fn framed(game: &Subject, frame: Frame) -> Made {
    let (image, palette) = if game.is_game {
        let seen = see(game, true);
        let image = match (seen.picture, seen.cover) {
            (Some(art), _) => Image::Picture(art),
            (None, Some(art)) => Image::Cover(art),
            (None, None) => Image::Letter(first_letter(&game.name)),
        };
        (image, seen.palette)
    } else if game.is_ground {
        (Image::Ground, Palette::house())
    } else {
        (Image::Cartridge, Palette::house())
    };
    let art = compose(frame, &image, &palette);
    Made {
        image: Sprite {
            width: art.width,
            height: art.height,
            rgba: art.into_rgba(),
        },
        picture: None,
        palette,
        is_named: true,
    }
}

fn carded(game: &Subject, cut: &Cut) -> Made {
    let seen = see(game, cut.kind != Kind::Small);
    let (picture, cover) = match (cut.kind, seen.picture, seen.cover) {
        (Kind::Small, picture, cover) => (None, cover.or(picture)),
        (_, Some(picture), _) => (Some((picture, true)), None),
        (_, None, Some(cover)) => {
            let (width, height) = cut.cover_size();
            (Some((cover.as_pixels(width, height), false)), None)
        }
        (_, None, None) => (None, None),
    };
    let has = Has {
        has_picture: picture.is_some(),
        cover,
        logo: seen.logo,
        name: game.name.clone(),
    };
    let (image, is_named) = card::draw(cut, &has, &seen.palette.card);
    Made {
        image,
        picture,
        palette: seen.palette,
        is_named,
    }
}

struct Seen {
    picture: Option<Art>,
    cover: Option<Art>,
    logo: Option<Sprite>,
    palette: Palette,
}

/// The most a logo is read at: it is brought to a few dots.
const LOGO: u32 = 640;

/// The images of a game and its colours, which are those of its logo and of its cover if it has
/// them. A file that is missing or is not a picture is as none.
fn see(game: &Subject, as_left: bool) -> Seen {
    let bytes = |file: &Path| std::fs::read(file).ok();
    let read = |file: &Path| Art::read(&bytes(file)?).ok();
    let cover = game.cover.as_deref().and_then(read);
    let logo = game.logo.as_deref().and_then(|file| {
        let read = raster_rgba_contain(&bytes(file)?, LOGO, LOGO, ImageLimits::default());
        let (width, height, rgba) = read.ok()?;
        Some(Sprite {
            width: width as usize,
            height: height as usize,
            rgba,
        })
    });
    let picture = || {
        let from = game.picture.as_deref()?;
        if !from.is_dir() {
            return read(from).map(Art::main_screen);
        }
        let limit = Instant::now() + LETTING_GO;
        while Lent::is_lent(from) && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
        let picture = cartouche_core::last_picture(from).ok()??;
        let art = Art::from_rgba(picture.width, picture.height, &picture.rgba);
        (!art.pixels.is_empty()).then(|| art.main_screen())
    };
    let picture = (as_left || cover.is_none()).then(picture).flatten();
    // Ten thousand pixels say as much as all of them.
    let some = |all: Vec<Rgb>| -> Vec<Rgb> {
        let step = (all.len() / 10_000).max(1);
        all.into_iter().step_by(step).collect()
    };
    let palette = match (&cover, &picture) {
        (Some(art), _) | (None, Some(art)) => Palette::of(&some(art.pixels.clone())),
        (None, None) => Palette::named(&game.name),
    };
    let drawn = logo.as_ref().map(|logo| {
        let pixels = logo.rgba.as_chunks::<4>().0.iter();
        let drawn = pixels.filter(|pixel| pixel[3] > 120);
        some(drawn.map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect())
    });
    let palette = match drawn {
        Some(pixels) if !pixels.is_empty() => palette.with_logo(&pixels),
        _ => palette,
    };
    Seen {
        picture,
        cover,
        logo,
        palette,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Layout;

    #[test]
    fn an_image_made_twice_is_counted_once() {
        let looks = Looks::new(Arc::new(|| {}));
        let wanted = Wanted {
            game: Subject::default(),
            room: Room::Frame(Layout::new((360.0, 800.0), 0.0, 3.0).part((120.0, 130.0)).0),
        };
        let deliver = || {
            let made = Made {
                image: Sprite::new(12, 9),
                picture: Some((Art::new(12, 9, [0; 3]), true)),
                palette: Palette::house(),
                is_named: true,
            };
            let name = Arc::new(wanted.clone());
            looks.shared.desk().made.push((name, made));
            looks.advance(0.0);
        };
        // Nobody else makes it.
        looks.shared.desk().ended = true;
        looks.shared.told.notify_all();
        looks.get(&wanted);
        deliver();
        let once = looks.bytes();
        assert!(once > 0);
        deliver();
        assert_eq!(looks.bytes(), once);
    }

    /// Turns the images over until this one is there.
    fn shown(looks: &Looks, wanted: &Wanted) -> Look {
        let limit = Instant::now() + Duration::from_secs(60);
        let mut now = 0.0;
        loop {
            looks.get(wanted);
            looks.advance(now);
            now += PATIENCE;
            if looks.is_shown(wanted) {
                return looks.get(wanted).unwrap();
            }
            assert!(Instant::now() < limit, "{wanted:?} never came");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_logo_comes_after_the_name_and_nothing_moves() {
        let folder = tempfile::tempdir().unwrap();
        let few = crate::invented::few(folder.path()).unwrap();
        let game = few.games().iter().find(|game| game.logo.is_some());
        let with = Subject::of(game.unwrap());
        for kind in [Kind::Large, Kind::Side, Kind::Small] {
            let card = |game: Subject| Wanted {
                game,
                room: Room::Card(Cut {
                    kind,
                    width: 200,
                    height: 160,
                    picture: [0, 0, 200, 90],
                    sign: [9, 60, 150, 50],
                    foot: 0,
                    is_named_below: false,
                    dot: 2,
                }),
            };
            let looks = Looks::new(Arc::new(|| {}));
            let (named, drawn) = (
                card(Subject {
                    logo: None,
                    ..with.clone()
                }),
                card(with.clone()),
            );
            let before = shown(&looks, &named);
            // Until the logo is drawn, the card stays as it was.
            let meanwhile = looks.get(&drawn).expect("the card with its name");
            assert_eq!(meanwhile.image.size(), before.image.size());
            assert_eq!(meanwhile.palette, before.palette);
            let after = shown(&looks, &drawn);
            assert_ne!(after.palette.card, before.palette.card, "{kind:?}");
            assert_eq!(after.image.size(), before.image.size());
            let size = |look: &Look| look.picture.as_ref().map(|picture| picture.size);
            assert_eq!(size(&after), size(&before));
            assert_eq!(looks.palette(&with), Some(after.palette));
        }
    }

    #[test]
    fn a_game_has_the_colours_it_was_last_drawn_with() {
        let folder = tempfile::tempdir().unwrap();
        let few = crate::invented::few(folder.path()).unwrap();
        let game = few.games().iter().find(|game| game.picture.is_some());
        let played = Subject {
            cover: None,
            logo: None,
            ..Subject::of(game.unwrap())
        };
        let new = Subject {
            played: None,
            ..played.clone().without_picture()
        };
        let looks = Looks::new(Arc::new(|| {}));
        let wanted = |game: &Subject, width| Wanted {
            game: game.clone(),
            room: Room::Card(Cut {
                kind: Kind::Small,
                width,
                height: 160,
                picture: [0, 0, width, 90],
                sign: [9, 60, 150, 50],
                foot: 0,
                is_named_below: false,
                dot: 2,
            }),
        };
        // It was seen in several places before it was played.
        let before = [200, 210, 220, 230].map(|width| shown(&looks, &wanted(&new, width)).palette);
        let after = shown(&looks, &wanted(&played, 200)).palette;
        assert_ne!(after, before[0]);
        assert_eq!(looks.palette(&played), Some(after));
    }
}
