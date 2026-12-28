//! What the running game hands over, on its own thread: pictures for the screen, sound for the
//! device, and how long each frame took.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::Duration;

use cartouche_emu::{Output, Picture};
use rune::native_surface::{ByteFrame, ColorInfo, Format, PlaneRecycler};
use rune::{NativeSurface, Waker};

use super::sound::Feed;
use crate::platform::GameThread;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The console's screens, each a texture of its own, written in place. A new picture redraws the
/// window without building the view again.
#[derive(Clone, Default)]
pub struct Screens(pub [NativeSurface; 2], Arc<AtomicU32>);

/// Pictures of one colour after which it is what the game shows.
const BLANK: u32 = 30;

impl Screens {
    /// Whether the game showed something. An emulator may give a black picture, or a few, before
    /// the first one of the game.
    pub fn has_come(&self) -> bool {
        self.1.load(Ordering::Acquire) >= BLANK
    }

    /// How many blank pictures there were with this one, or [`BLANK`] when it is not.
    fn blanks(&self, picture: &Picture) -> u32 {
        if self.has_come() {
            return BLANK;
        }
        let mut pixels = picture.rgba.as_chunks::<4>().0.iter();
        let first = pixels.next();
        if pixels.any(|pixel| Some(pixel) != first) {
            BLANK
        } else {
            self.1.load(Ordering::Relaxed) + 1
        }
    }

    pub fn set_waker(&self, waker: &Waker) {
        for surface in &self.0 {
            surface.set_waker(waker.clone());
        }
    }
}

/// The memory of the pictures already shown.
#[derive(Default)]
struct Shown(Mutex<Vec<Vec<u8>>>);

/// More than the textures and the coming pictures ever hold at once.
const KEPT: usize = 8;

impl PlaneRecycler for Shown {
    fn recycle(&self, [picture, _]: [Vec<u8>; 2]) {
        let mut free = lock(&self.0);
        if free.len() < KEPT {
            free.push(picture);
        }
    }
}

/// How long a frame took to compute, and whether it was drawn.
pub type Took = (Duration, bool);

/// What each frame took, while someone measures.
#[derive(Clone, Default)]
pub struct Computed(Arc<Mutex<Option<Vec<Took>>>>);

impl Computed {
    pub fn start(&self) {
        *lock(&self.0) = Some(Vec::new());
    }

    pub fn stop(&self) -> Vec<Took> {
        lock(&self.0).take().unwrap_or_default()
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        lock(&self.0).as_ref().map_or(0, Vec::len)
    }
}

pub struct ToDevice {
    screens: Screens,
    shown: Arc<Shown>,
    picture: u64,
    feed: Feed,
    computed: Computed,
    /// Made by the game's thread, which is another one each time the game goes back to a save.
    thread: Option<(ThreadId, GameThread)>,
    failed: Arc<Mutex<Option<String>>>,
}

impl ToDevice {
    pub fn new(
        screens: Screens,
        feed: Feed,
        computed: Computed,
        failed: Arc<Mutex<Option<String>>>,
    ) -> ToDevice {
        ToDevice {
            screens,
            shown: Arc::default(),
            picture: 0,
            feed,
            computed,
            thread: None,
            failed,
        }
    }
}

impl Output for ToDevice {
    fn frame(&mut self, screens: Vec<Picture>) {
        self.picture += 1;
        let blanks = screens.first().map(|top| self.screens.blanks(top));
        for (surface, picture) in self.screens.0.iter().zip(screens) {
            let frame = ByteFrame::new(
                picture.width,
                picture.height,
                Format::Rgbx,
                ColorInfo::default(),
                [picture.rgba, Vec::new()],
            );
            if let Err(error) =
                surface.push_bytes_with_recycler(frame, self.picture, self.shown.clone())
            {
                eprintln!("a picture was refused: {error}");
            }
        }
        // Once they are there to be shown.
        if let Some(blanks) = blanks {
            self.screens.1.store(blanks, Ordering::Release);
        }
    }

    fn sound(&mut self, samples: &[i16], rate: f64) {
        self.feed.push(samples, rate);
    }

    fn saved(&mut self, _: &[u8]) {}

    fn kept(&mut self, _: &Path) {}

    fn save_failed(&mut self, error: &std::io::Error) {
        *lock(&self.failed) = Some(error.to_string());
    }

    fn spare(&mut self) -> Vec<u8> {
        lock(&self.shown.0).pop().unwrap_or_default()
    }

    fn computed(&mut self, took: Duration, drawn: bool) {
        let here = std::thread::current().id();
        if self.thread.as_ref().is_none_or(|(known, _)| *known != here) {
            self.thread = Some((here, GameThread::here()));
        }
        if let Some((_, thread)) = &mut self.thread {
            thread.took(took);
        }
        if let Some(frames) = &mut *lock(&self.computed.0) {
            frames.push((took, drawn));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::sound::Pipe;

    #[test]
    fn a_black_picture_is_not_the_first_of_the_game_unless_it_stays() {
        let screens = Screens::default();
        let feed = Feed::new(Pipe::default());
        let mut output = ToDevice::new(screens.clone(), feed, Computed::default(), Arc::default());
        let mut show = |lit: u8| {
            let mut rgba = vec![0; 240 * 160 * 4];
            rgba[400] = lit;
            output.frame(vec![Picture {
                width: 240,
                height: 160,
                rgba,
            }]);
            screens.has_come()
        };
        assert!(!show(0) && !show(0));
        assert!(show(9));
        assert!(show(0), "a black one later is the game's");

        let screens = Screens::default();
        let mut stays = ToDevice::new(
            screens.clone(),
            Feed::new(Pipe::default()),
            Computed::default(),
            Arc::default(),
        );
        for _ in 0..BLANK {
            assert!(!screens.has_come());
            stays.frame(vec![Picture {
                width: 240,
                height: 160,
                rgba: vec![0; 240 * 160 * 4],
            }]);
        }
        assert!(screens.has_come());
    }

    #[test]
    fn the_memory_of_a_picture_that_was_replaced_is_used_again() {
        let mut output = ToDevice::new(
            Screens::default(),
            Feed::new(Pipe::default()),
            Computed::default(),
            Arc::default(),
        );
        let mut seen = Vec::new();
        for _ in 0..20 {
            let mut rgba = output.spare();
            rgba.clear();
            rgba.resize(240 * 160 * 4, 255);
            seen.push(rgba.as_ptr() as usize);
            output.frame(vec![Picture {
                width: 240,
                height: 160,
                rgba,
            }]);
        }
        seen.sort_unstable();
        seen.dedup();
        assert!(seen.len() <= 3, "{} allocations for 20 images", seen.len());
    }
}
