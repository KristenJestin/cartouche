//! The covers in memory: read and scaled away from the interface's thread, sent to the graphics
//! card a few per image shown, and forgotten past a fixed size.
//!
//! Rune draws a small picture that is not on the card yet by copying it there itself, on the
//! interface's thread, into a sheet it shares with others and enlarges when it is full: that is
//! what a fast scroll must never meet. `Image::warm` sends each cover from another thread, into
//! a texture of its own, and a cover is only shown once it is there.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rune::{Image, ImageCache, SurfaceFit, Waker};

/// What the covers may take in memory, about 70 of them on a phone.
pub const MOST_BYTES: usize = 48 << 20;
/// Covers sent to the graphics card per image shown.
const SENT_PER_FRAME: usize = 2;
/// Without a graphics card (a test, a machine that draws in software) nothing says that a cover
/// arrived: it is shown after this long, in seconds.
const PATIENCE: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Reading,
    Sent {
        at: f64,
    },
    Shown {
        on_card: bool,
    },
    /// The file is missing or is not a picture.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    file: PathBuf,
    /// In pixels.
    size: [u32; 2],
}

struct Cover {
    image: Image,
    stage: Stage,
    bytes: usize,
    asked: u64,
}

#[derive(Default)]
struct Kept {
    covers: HashMap<Key, Cover>,
    /// Those that are neither shown nor failed.
    waiting: Vec<Key>,
    bytes: usize,
    /// Counts the requests: the cover asked for the longest ago goes first.
    asked: u64,
}

impl Kept {
    fn remove(&mut self, key: &Key) {
        if let Some(cover) = self.covers.remove(key) {
            self.bytes -= cover.bytes;
            self.waiting.retain(|other| other != key);
        }
    }

    fn make_room(&mut self, bytes: usize) {
        while self.bytes + bytes > MOST_BYTES
            && let Some(oldest) = self
                .covers
                .iter()
                .min_by_key(|(_, cover)| cover.asked)
                .map(|(key, _)| key.clone())
        {
            self.remove(&oldest);
        }
    }
}

/// The copies used when a picture is drawn smaller take a third more.
fn with_smaller_copies(bytes: usize) -> usize {
    bytes + bytes / 3
}

/// What a turn of `Covers::advance` came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// A cover can now be shown: the view is out of date.
    pub arrived: bool,
    /// Look again at the next image: covers wait for their turn, or are on their way.
    pub hurry: bool,
}

pub struct Covers {
    images: ImageCache,
    // The view asks for covers and only has `&State`.
    kept: RefCell<Kept>,
}

impl Covers {
    pub fn new(waker: Waker) -> Self {
        Covers {
            images: ImageCache::new(waker),
            kept: RefCell::default(),
        }
    }

    /// The cover at the size it is drawn, in points, or `None` while it is not ready. The first
    /// request starts the reading.
    pub fn get(&self, file: &Path, size: [f32; 2], scale: f32) -> Option<Image> {
        let pixels = size.map(|side| (side * scale).ceil().max(1.0) as u32);
        let key = Key {
            file: file.into(),
            size: pixels,
        };
        let mut kept = self.kept.borrow_mut();
        let kept = &mut *kept;
        kept.asked += 1;
        if let Some(cover) = kept.covers.get_mut(&key) {
            cover.asked = kept.asked;
            // The card forgets the covers it has not drawn for a while: send it again.
            if cover.stage == (Stage::Shown { on_card: true }) && !cover.image.is_resident() {
                cover.stage = Stage::Reading;
                kept.waiting.push(key);
                return None;
            }
            return matches!(cover.stage, Stage::Shown { .. }).then(|| cover.image.clone());
        }
        let bytes = with_smaller_copies(pixels[0] as usize * pixels[1] as usize * 4);
        kept.make_room(bytes);
        let image = self
            .images
            .file_resized(file, size, scale, SurfaceFit::Fill);
        kept.bytes += bytes;
        kept.waiting.push(key.clone());
        kept.covers.insert(
            key,
            Cover {
                image,
                stage: Stage::Reading,
                bytes,
                asked: kept.asked,
            },
        );
        None
    }

    /// Moves the waiting covers on. Called at each image, with its time in seconds.
    pub fn advance(&self, now: f64) -> Progress {
        let mut progress = Progress::default();
        let mut sent = 0;
        let mut kept = self.kept.borrow_mut();
        let Kept {
            covers,
            waiting,
            bytes,
            ..
        } = &mut *kept;
        // The last ones asked for are those on the screen.
        waiting.sort_by_key(|key| std::cmp::Reverse(covers[key].asked));
        waiting.retain(|key| {
            let Some(cover) = covers.get_mut(key) else {
                return false;
            };
            match cover.stage {
                Stage::Reading if cover.image.error().is_some() => {
                    cover.stage = Stage::Failed;
                    return false;
                }
                Stage::Reading if cover.image.is_ready() => {
                    progress.hurry = true;
                    if sent < SENT_PER_FRAME {
                        sent += 1;
                        // A picture that is not 3 by 4 is larger than what is shown of it.
                        *bytes -= cover.bytes;
                        cover.bytes = with_smaller_copies(cover.image.decoded_bytes());
                        *bytes += cover.bytes;
                        cover.image.warm();
                        cover.stage = Stage::Sent { at: now };
                    }
                }
                Stage::Sent { at } => {
                    let on_card = cover.image.is_resident();
                    if on_card || now - at >= PATIENCE {
                        cover.stage = Stage::Shown { on_card };
                        progress.arrived = true;
                        return false;
                    }
                    progress.hurry = true;
                }
                _ => {}
            }
            true
        });
        kept.make_room(0);
        progress
    }

    /// Whether every cover asked for is shown, or cannot be.
    pub fn is_settled(&self) -> bool {
        self.kept.borrow().waiting.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.kept.borrow().bytes
    }

    pub fn len(&self) -> usize {
        self.kept.borrow().covers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets everything: the measure starts as the app does.
    pub fn clear(&self) {
        *self.kept.borrow_mut() = Kept::default();
    }
}
