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

use rune::{ImageCache, Pixels, Waker};

use crate::library::Game;
use crate::palette::Palette;
use crate::pixel::{Art, Fade, Frame, Image, compose, edge, first_letter};
use crate::play::Lent;

/// What they may take in memory: more than two hundred tiles of a phone, which weigh little.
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
    name: String,
    cover: Option<PathBuf>,
    picture: Option<PathBuf>,
    /// Its picture is another one after each time.
    played: Option<SystemTime>,
}

impl Subject {
    pub fn of(game: &Game) -> Subject {
        Subject {
            is_game: true,
            name: game.title.clone(),
            cover: game.cover.clone(),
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

    /// Without where the player left it: with its cover, or its letter.
    pub fn without_picture(self) -> Subject {
        Subject {
            picture: None,
            ..self
        }
    }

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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Wanted {
    pub game: Subject,
    /// The one that shows at the right.
    pub next: Option<Subject>,
    pub frame: Frame,
}

/// A game ready to be shown.
#[derive(Clone)]
pub struct Look {
    pub image: rune::Image,
    pub palette: Palette,
    pub next: Option<Palette>,
    /// The game's own screen, whole, when that is what it is shown with.
    pub picture: Option<Picture>,
}

/// The screen of a game where the player left it.
#[derive(Clone)]
pub struct Picture {
    pub image: rune::Image,
    pub size: (usize, usize),
}

struct Made {
    art: Art,
    picture: Option<Art>,
    palette: Palette,
    next: Option<Palette>,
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
    /// Under a band of the ground: see [`edge`].
    edge: Pixels,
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
            edge: Pixels::from_rgba(8, 8, edge()),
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
                if *stage == (Stage::Shown { on_card: true }) && !look.image.is_resident() {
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
            .filter(|(other, _)| {
                other.frame == wanted.frame && other.game.is_same_game(&wanted.game)
            })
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
        let mut looks = shelf.looks.iter();
        looks.find_map(|(wanted, kept)| {
            let (look, _) = kept.look.as_ref()?;
            wanted.game.is_same_game(game).then_some(look.palette)
        })
    }

    pub(crate) fn edge(&self) -> &Pixels {
        &self.edge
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
            let mut image = |art: Art| {
                let size = (art.width, art.height);
                // With the smaller copies Rune makes of it.
                bytes += size.0 * size.1 * 4 * 4 / 3;
                let image = self
                    .images
                    .rgba(size.0 as u32, size.1 as u32, art.into_rgba());
                Picture { image, size }
            };
            let (look, picture) = (image(made.art), made.picture.map(image));
            let before = std::mem::replace(&mut kept.bytes, bytes);
            kept.look = Some((
                Look {
                    image: look.image,
                    palette: made.palette,
                    next: made.next,
                    picture,
                },
                Stage::Decoding,
            ));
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
                Stage::Decoding if look.image.is_ready() => {
                    progress.hurry = true;
                    if sent < SENT_PER_FRAME {
                        sent += 1;
                        look.image.warm();
                        *stage = Stage::Sent { at: now };
                    }
                }
                Stage::Decoding => progress.hurry = true,
                Stage::Sent { at } => {
                    let on_card = look.image.is_resident();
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
        // A tile is the cover of the game; the last game, where the player left it.
        let (image, palette) = see(&wanted.game, wanted.frame.fade != Fade::Tile);
        let next = wanted.next.as_ref().map(|next| see(next, false));
        let beside = next.as_ref().map(|(image, palette)| (image, palette));
        let made = Made {
            art: compose(wanted.frame, (&image, &palette), beside),
            picture: match image {
                Image::Picture(art) if wanted.frame.fade != Fade::Tile => Some(art),
                _ => None,
            },
            palette,
            next: next.map(|(_, palette)| palette),
        };
        shared.desk().made.push((wanted, made));
        waker();
    }
}

/// The image of a game and its colours, which are those of its cover if it has one. A file that is
/// missing or is not a picture is as none.
fn see(game: &Subject, as_left: bool) -> (Image, Palette) {
    if !game.is_game {
        return (Image::Cartridge, Palette::house());
    }
    let read = |file: &Path| Art::read(&std::fs::read(file).ok()?).ok();
    let cover = game.cover.as_deref().and_then(read);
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
    let colours = |art: &Art| {
        // Ten thousand pixels say as much as all of them.
        let step = (art.pixels.len() / 10_000).max(1);
        let some: Vec<_> = art.pixels.iter().step_by(step).copied().collect();
        Palette::of(&some)
    };
    let palette = match (&cover, &picture) {
        (Some(art), _) | (None, Some(art)) => colours(art),
        (None, None) => Palette::named(&game.name),
    };
    let image = match (picture, cover) {
        (Some(art), _) => Image::Picture(art),
        (None, Some(art)) => Image::Cover(art),
        (None, None) => Image::Letter(first_letter(&game.name)),
    };
    (image, palette)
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
            next: None,
            frame: Layout::new((360.0, 800.0), 0.0, 3.0).tile().0,
        };
        let deliver = || {
            let made = Made {
                art: Art::new(12, 9, [0; 3]),
                picture: Some(Art::new(12, 9, [0; 3])),
                palette: Palette::house(),
                next: None,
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
}
