//! The game's sound, from the game's thread to the device.
//!
//! The game makes sound in bursts of a frame and the device takes it in bursts of its own size, up
//! to 80 ms at once over Bluetooth. [`Pipe`] is the store between them, [`Feed`] fills it, and
//! [`Keeper`] keeps a device pulling from it. None of the three ever waits for another.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Sound kept ready, in seconds, on top of two of the device's largest gulps.
const READY: f64 = 0.040;
/// How much the game's sound may be stretched when the store runs low, and squeezed when it is
/// too full. Small enough not to be heard.
const STRETCH: f64 = 0.02;
const SQUEEZE: f64 = 0.005;
/// A device that took nothing for this long is broken.
const SILENT: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(200);

/// Where the sound goes: one per system.
pub trait Speakers: Send + Sync + 'static {
    /// Opens the current output and starts it: from then on it takes its sound with
    /// [`Pipe::pull`]. `quick` asks for a short delay, which not every output can really do.
    fn open(&self, pipe: &Pipe, quick: bool) -> Result<Box<dyn Speaker>, String>;
}

/// An open output. Dropping it closes it.
pub trait Speaker {
    /// Pairs of samples per second.
    fn rate(&self) -> u32;
    /// How many pairs it says it takes at once.
    fn burst(&self) -> u32;
    /// It was unplugged, or the system plays elsewhere now.
    fn is_lost(&self) -> bool;
}

/// The store. Left and right in turn.
#[derive(Clone, Default)]
pub struct Pipe(Arc<Shared>);

#[derive(Default)]
struct Shared {
    store: Mutex<VecDeque<i16>>,
    /// The open device's; 0 without one.
    rate: AtomicU32,
    burst: AtomicU32,
    /// The most pairs a device took at once since it opened.
    gulp: AtomicU32,
    pulls: AtomicU64,
    /// Times the store ran dry while the game played.
    cuts: AtomicU32,
    /// The feed has put sound in since the last start: running dry is now a fault.
    fed: AtomicBool,
    lost: AtomicBool,
    playing: Mutex<Wanted>,
    wake: Condvar,
}

#[derive(Default)]
struct Wanted {
    playing: bool,
    over: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pipe {
    /// The device takes its sound, on its own thread: silence where there is none.
    pub fn pull<T>(&self, out: &mut [T], convert: impl Fn(i16) -> T) {
        let shared = &*self.0;
        shared.pulls.fetch_add(1, Ordering::Relaxed);
        shared
            .gulp
            .fetch_max(out.len() as u32 / 2, Ordering::Relaxed);
        let mut store = lock(&shared.store);
        let ready = store.len().min(out.len());
        for (to, sample) in out.iter_mut().zip(store.drain(..ready)) {
            *to = convert(sample);
        }
        drop(store);
        for to in &mut out[ready..] {
            *to = convert(0);
        }
        if ready < out.len() && shared.fed.swap(false, Ordering::Relaxed) {
            shared.cuts.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The device says it is gone. It may be called from the device's own thread, where opening
    /// another is forbidden: the keeper does it.
    pub fn lost(&self) {
        self.0.lost.store(true, Ordering::Release);
        self.0.wake.notify_all();
    }

    pub fn cuts(&self) -> u32 {
        self.0.cuts.load(Ordering::Relaxed)
    }

    fn silence(&self) {
        self.0.fed.store(false, Ordering::Relaxed);
        lock(&self.0.store).clear();
    }

    /// Pairs to keep in the store.
    fn target(&self, rate: u32) -> usize {
        let gulp = self.0.gulp.load(Ordering::Relaxed);
        let gulp = gulp.max(self.0.burst.load(Ordering::Relaxed));
        (f64::from(rate) * READY) as usize + 2 * gulp as usize
    }
}

/// The game's side: turns its sound to the device's rate, a little faster or slower to keep the
/// store at its level.
pub struct Feed {
    pipe: Pipe,
    /// Where the next sample falls between the last pair and the coming one.
    at: f64,
    last: [f64; 2],
    /// The store's level, smoothed: it jumps by a burst at each side's turn.
    level: Option<f64>,
}

impl Feed {
    pub fn new(pipe: Pipe) -> Feed {
        Feed {
            pipe,
            at: 0.0,
            last: [0.0; 2],
            level: None,
        }
    }

    /// `rate`: pairs per second, as the game plays now.
    pub fn push(&mut self, samples: &[i16], rate: f64) {
        let shared = &*self.pipe.0;
        let device = shared.rate.load(Ordering::Acquire);
        if device == 0 {
            return;
        }
        let target = self.pipe.target(device);
        let mut store = lock(&shared.store);
        if !shared.fed.swap(true, Ordering::Relaxed) {
            // A start, or the end of a cut: one silence long enough, not many short ones.
            let missing = (2 * target).saturating_sub(store.len());
            for _ in 0..missing {
                store.push_front(0);
            }
            self.level = None;
        }
        let ready = store.len() / 2;
        if ready > 4 * target {
            // The device took nothing for a while: what waits is too old to be heard.
            store.drain(..2 * (ready - target));
            self.level = None;
        }
        let ready = (store.len() / 2) as f64;
        let level = self.level.map_or(ready, |l| l + (ready - l) * 0.1);
        self.level = Some(level);
        let off = level / target as f64 - 1.0;
        let correction = if off > 0.0 {
            off.min(1.0) * SQUEEZE
        } else {
            off * STRETCH
        };
        let step = rate / f64::from(device) * (1.0 + correction);
        for pair in samples.as_chunks::<2>().0 {
            let pair = pair.map(f64::from);
            while self.at < 1.0 {
                for (last, next) in self.last.iter().zip(pair) {
                    store.push_back((last + (next - last) * self.at) as i16);
                }
                self.at += step;
            }
            self.at -= 1.0;
            self.last = pair;
        }
    }
}

/// Keeps a device open while the game plays, on a thread of its own, and none otherwise.
pub struct Keeper {
    pipe: Pipe,
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    pub fn new(speakers: Arc<dyn Speakers>) -> Keeper {
        let pipe = Pipe::default();
        let theirs = pipe.clone();
        let thread = std::thread::Builder::new()
            .name("sound".into())
            .spawn(move || {
                let mut watch = Watch::new(speakers, theirs.clone());
                let mut wanted = lock(&theirs.0.playing);
                while !wanted.over {
                    let playing = wanted.playing;
                    drop(wanted);
                    watch.look(playing, Instant::now());
                    wanted = lock(&theirs.0.playing);
                    if wanted.playing == playing && !wanted.over {
                        let wait = theirs.0.wake.wait_timeout(wanted, LOOK);
                        wanted = wait.unwrap_or_else(PoisonError::into_inner).0;
                    }
                }
            });
        Keeper {
            pipe,
            // Without a thread the game plays without sound.
            thread: thread.ok(),
        }
    }

    pub fn pipe(&self) -> &Pipe {
        &self.pipe
    }

    /// Silent as soon as this returns, when it is `false`.
    pub fn play(&self, playing: bool) {
        lock(&self.pipe.0.playing).playing = playing;
        if !playing {
            self.pipe.silence();
        }
        self.pipe.0.wake.notify_all();
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        lock(&self.pipe.0.playing).over = true;
        self.pipe.silence();
        self.pipe.0.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Opens, watches and reopens the device.
struct Watch {
    speakers: Arc<dyn Speakers>,
    pipe: Pipe,
    speaker: Option<Box<dyn Speaker>>,
    /// Until a device opened this way took nothing.
    quick: bool,
    /// How many pulls there were, and since when.
    pulls: (u64, Instant),
    tried: Option<Instant>,
}

impl Watch {
    fn new(speakers: Arc<dyn Speakers>, pipe: Pipe) -> Watch {
        Watch {
            speakers,
            pipe,
            speaker: None,
            quick: true,
            pulls: (0, Instant::now()),
            tried: None,
        }
    }

    fn look(&mut self, playing: bool, now: Instant) {
        if !playing {
            self.close();
            return;
        }
        if let Some(speaker) = &self.speaker {
            let pulls = self.pipe.0.pulls.load(Ordering::Relaxed);
            if pulls != self.pulls.0 {
                self.pulls = (pulls, now);
            }
            if self.pipe.0.lost.load(Ordering::Acquire) || speaker.is_lost() {
                self.close();
            } else if now.duration_since(self.pulls.1) >= SILENT {
                // Some outputs open for a short delay, Bluetooth ones above all, and never play.
                self.quick = false;
                self.close();
            }
        }
        let waits = |tried| now.duration_since(tried) < SILENT;
        if self.speaker.is_none() && !self.tried.is_some_and(waits) {
            self.open(now);
        }
    }

    fn close(&mut self) {
        if self.speaker.take().is_some() {
            self.pipe.0.rate.store(0, Ordering::Release);
            self.pipe.silence();
        }
        self.tried = None;
    }

    fn open(&mut self, now: Instant) {
        self.tried = Some(now);
        let shared = &self.pipe.0;
        shared.gulp.store(0, Ordering::Relaxed);
        shared.lost.store(false, Ordering::Release);
        let mut opened = self.speakers.open(&self.pipe, self.quick);
        if opened.is_err() && self.quick {
            self.quick = false;
            opened = self.speakers.open(&self.pipe, false);
        }
        match opened {
            Ok(speaker) => {
                shared.burst.store(speaker.burst(), Ordering::Relaxed);
                shared.rate.store(speaker.rate(), Ordering::Release);
                self.pulls = (shared.pulls.load(Ordering::Relaxed), now);
                self.speaker = Some(speaker);
            }
            Err(error) => eprintln!("no sound: {error}"),
        }
    }
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;
