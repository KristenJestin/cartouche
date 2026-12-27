//! One game, one frame at a time, on the caller's thread and at the caller's time.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::libretro::{Core, Input, Picture};
use crate::pace::{Display, Next, Pacer};
use crate::save::Keeper;
use crate::{Error, State, game};

/// Where a running game sends what it makes. Everything is called on the game's own thread: what
/// takes long here makes the game late.
pub trait Output: Send + 'static {
    /// A new picture: one screen for the GBA, the top one then the bottom one for the DS. A frame
    /// that looks like the one before, or that was not drawn to catch up, is not announced.
    fn frame(&mut self, screens: Vec<Picture>);

    /// The sound of one frame, left and right in turn, and how many pairs of samples per second to
    /// play. The rate follows the speed of the game, so it changes a little with the display.
    fn sound(&mut self, samples: &[i16], rate: f64);

    /// The game finished a save, and it is on the disk. `save` is the whole of it.
    fn saved(&mut self, save: &[u8]);

    /// A save could not be written. It is tried again a second later.
    fn save_failed(&mut self, error: &io::Error);
}

/// A game to play, and where everything it needs is.
#[derive(Debug, Clone)]
pub struct Setup {
    /// A `.gba`, a `.nds`, or a `.zip` that holds one of them.
    pub game: PathBuf,
    /// The save's file, made when the game first saves. [`crate::PREVIOUS`] and
    /// [`crate::UNSETTLED`] name the ones kept beside it.
    pub save: PathBuf,
    /// The folder of the cores, as `tools/fetch-cores.sh` fills it. Empty on Android, whose
    /// packaged libraries are found by their name alone.
    pub cores: PathBuf,
    /// A folder for the emulators' own files, never the games' nor the saves'.
    pub folder: PathBuf,
}

pub(crate) struct Engine<O> {
    core: Core,
    pacer: Pacer,
    keeper: Keeper,
    output: O,
}

impl<O: Output> Engine<O> {
    pub fn load(setup: Setup, output: O) -> Result<Engine<O>, Error> {
        let game = game::open(&setup.game)?;
        let system = game.system;
        let mut core = Core::load(&setup.cores, &setup.folder, game)?;
        let keeper = Keeper::load(setup.save, system, core.save_memory()).map_err(Error::Save)?;
        Ok(Engine {
            core,
            pacer: Pacer::default(),
            keeper,
            output,
        })
    }

    /// Computes the frame that is due, or says how long until it is. `input` is asked for only
    /// when a frame is computed.
    pub fn step(
        &mut self,
        now: Instant,
        display: Option<Display>,
        input: impl FnOnce() -> Input,
    ) -> Option<Duration> {
        let timing = self.core.timing();
        let draw = match self.pacer.next(now, timing.fps, display) {
            Next::Wait(wait) => return Some(wait),
            Next::Run { draw } => draw,
        };
        let played = self.core.run(input(), draw);
        if !played.screens.is_empty() {
            self.output.frame(played.screens);
        }
        if !played.sound.is_empty() {
            let rate = timing.sample_rate * Pacer::speed(timing.fps, display);
            self.output.sound(&played.sound, rate);
        }
        if let Some(memory) = self.core.save_memory() {
            match self.keeper.watch(memory, now, 1.0 / timing.fps) {
                Ok(true) => self.output.saved(memory),
                Ok(false) => {}
                Err(e) => self.output.save_failed(&e),
            }
        }
        None
    }

    /// Whatever the game wrote is on the disk when this returns.
    pub fn flush(&mut self, now: Instant) -> Result<(), Error> {
        match self.core.save_memory() {
            Some(memory) => self.keeper.flush(memory, now).map_err(Error::Save),
            None => Ok(()),
        }
    }

    pub fn resume(&mut self, now: Instant) {
        self.keeper.resume(now);
        self.pacer.restart();
    }

    pub fn reset(&mut self, now: Instant) -> Result<(), Error> {
        self.flush(now)?;
        self.core.reset();
        Ok(())
    }

    pub fn state(&mut self) -> Result<State, Error> {
        self.core.state()
    }

    pub fn load_state(&mut self, state: &State, now: Instant) -> Result<(), Error> {
        state.check(&self.core.name, &self.core.version)?;
        // A DS state brings its own save memory back with it.
        self.flush(now)?;
        self.core.load_state(state)
    }
}

#[cfg(test)]
mod real_cores;
#[cfg(test)]
mod tests;
