//! One game, one frame at a time, on the caller's thread and at the caller's time.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::libretro::{Core, Input, Picture};
use crate::pace::{Display, Next, Pacer};
use crate::player::Emulator;
use crate::save::{Cut, Keeper, Silence};
use crate::{Error, State, System, game};

/// Where a running game sends what it makes. Everything is called on the game's own thread: what
/// takes long here makes the game late, and the [`crate::Player`] answers nothing but
/// [`Error::FromOutput`] from here. A panic here ends the game, once its save is on the disk.
pub trait Output: Send + 'static {
    /// A new picture: one screen for the GBA, the top one then the bottom one for the DS. A frame
    /// that looks like the one before, or that was not drawn to catch up, is not announced.
    fn frame(&mut self, screens: Vec<Picture>);

    /// The sound of one frame, left and right in turn, and how many pairs of samples per second to
    /// play. The rate follows the speed of the game, so it changes a little with the display.
    fn sound(&mut self, samples: &[i16], rate: f64);

    /// The game finished a save, and it is on the disk. `save` is the whole of it.
    fn saved(&mut self, save: &[u8]);

    /// A save was put aside for good at `path`, because the game goes on from another one: it was
    /// closed in the middle of a save, was reset, or went back to a state. To be offered to the player: when
    /// the game says its save is corrupt, this is the good one. The same path may come again.
    fn kept(&mut self, path: &Path);

    /// A save could not be written. It is tried again a second later.
    fn save_failed(&mut self, error: &io::Error);

    /// Memory for a coming picture, what is in it does not matter: giving back that of a picture
    /// already shown spares an allocation per image.
    fn spare(&mut self) -> Vec<u8> {
        Vec::new()
    }

    /// The core computed a frame in `took`, and drew it or not. Called for each, to follow whether
    /// the device keeps up.
    fn computed(&mut self, took: Duration, drawn: bool) {
        let _ = (took, drawn);
    }
}

/// A game to play, and where everything it needs is.
#[derive(Debug, Clone)]
pub struct Setup {
    /// A `.gba`, a `.nds`, or a `.zip` that holds one of them.
    pub game: PathBuf,
    /// The save's file, made when the game first saves. [`crate::PREVIOUS`], [`crate::UNSETTLED`]
    /// and [`crate::KEPT`] name the ones beside it.
    pub save: PathBuf,
    /// The folder of the cores, as `tools/fetch-cores.sh` fills it. Empty on Android, whose
    /// packaged libraries are found by their name alone.
    pub cores: PathBuf,
    /// A folder for the emulators' own files, never the games' nor the saves'.
    pub folder: PathBuf,
}

/// Where a game begins.
#[derive(Default)]
pub enum Beginning {
    /// From its newest save.
    #[default]
    Newest,
    /// From the save this puts in place, with [`crate::replace_save`]. It is called on the game's
    /// thread once the emulator took the game, so that a game that does not start leaves its save
    /// as it was.
    Save(Box<dyn FnOnce() -> io::Result<()> + Send>),
    /// From a state, before anything is played.
    Snapshot(State),
}

/// How far the game may run on, at most, to finish a save: a DS game takes seconds to write one, and
/// it is only finished after a silence, the longest being `UNSEEN` in `save.rs`. They are computed
/// much faster than they are played.
const RUN_ON: Duration = Duration::from_secs(30);

/// How long the player may wait, at a start after the program was killed in the middle of a save,
/// for that save to be finished.
const AFTER_A_KILL: Duration = Duration::from_secs(5);

/// The program was killed in the middle of a save: from the state kept in its first silence, lets
/// the game run on until the save is whole, and gives it. The game must be loaded again after.
///
/// `None` when it cannot be: the save is as it was. What was in memory must be met on the way, or
/// this state does not lead to it, and what comes after is another save.
fn finish_cut(core: &mut Core, system: System, cut: &Cut) -> Option<Vec<u8>> {
    let started = Instant::now();
    cut.state.check(core).ok()?;
    core.load_state(&cut.state).ok()?;
    let mut last = core.save_memory()?.to_vec();
    let mut is_met = last == cut.memory;
    let mut ran = 0.0;
    let mut silence = Silence::default();
    while !silence.is_over(system) {
        if ran >= RUN_ON.as_secs_f64() || started.elapsed() >= AFTER_A_KILL {
            return None;
        }
        let frame = 1.0 / core.timing().fps;
        core.run(Input::default(), false, Vec::new);
        ran += frame;
        silence.lasts(frame);
        let memory = core.save_memory()?;
        if last != memory {
            last = memory.to_vec();
            is_met |= last == cut.memory;
            silence = Silence::default();
        }
        if silence.wants_look(system) {
            silence.looked(core.state().ok().and_then(|state| state.save_chip()));
        }
    }
    is_met.then_some(last)
}

pub(crate) struct Engine<O> {
    core: Core,
    pacer: Pacer,
    keeper: Keeper,
    output: O,
}

impl<O: Output> Engine<O> {
    #[cfg(test)]
    pub fn load(setup: Setup, output: O) -> Result<Engine<O>, Error> {
        Engine::load_from(setup, Beginning::Newest, output)
    }

    pub fn load_from(
        setup: Setup,
        beginning: Beginning,
        mut output: O,
    ) -> Result<Engine<O>, Error> {
        let game = game::open(&setup.game)?;
        let system = game.system;
        let mut core = Core::load(&setup.cores, &setup.folder, game)?;
        let mut state = None;
        match beginning {
            Beginning::Newest => {
                if let Some(cut) = Cut::take(&setup.save) {
                    let whole = finish_cut(&mut core, system, &cut);
                    // On the disk before anything else can fail.
                    if let Some(whole) = whole {
                        match Cut::finish(&setup.save, &whole) {
                            Ok(kept) => {
                                if let Some(path) = kept {
                                    output.kept(&path);
                                }
                                output.saved(&whole);
                            }
                            Err(e) => output.save_failed(&e),
                        }
                    }
                    Cut::forget(&setup.save);
                    // Whatever became of it, the player's own game begins anew.
                    drop(core);
                    core = Core::load(&setup.cores, &setup.folder, game::open(&setup.game)?)?;
                }
            }
            Beginning::Save(replace) => {
                if core.save_memory().is_none() {
                    return Err(Error::Save(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "this game does not save",
                    )));
                }
                replace().map_err(Error::Save)?;
            }
            Beginning::Snapshot(from) => state = Some(from),
        }
        let (keeper, kept) =
            Keeper::load(setup.save, system, core.save_memory()).map_err(Error::Save)?;
        if let Some(path) = kept {
            output.kept(&path);
        }
        let mut engine = Engine {
            core,
            pacer: Pacer::default(),
            keeper,
            output,
        };
        if let Some(state) = state {
            let now = Instant::now();
            engine.load_state(&state, now)?;
            if let Some(memory) = engine.core.save_memory() {
                engine.keeper.go_on(memory, &state.data, now);
            }
        }
        Ok(engine)
    }

    pub fn emulator(&self) -> Emulator {
        Emulator {
            name: self.core.name.clone(),
            version: self.core.version.clone(),
        }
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
        let started = Instant::now();
        let played = self.core.run(input(), draw, || self.output.spare());
        self.output.computed(started.elapsed(), draw);
        if !played.screens.is_empty() {
            self.output.frame(played.screens);
        }
        if !played.sound.is_empty() {
            let rate = timing.sample_rate * Pacer::speed(timing.fps, display);
            self.output.sound(&played.sound, rate);
        }
        if let Err(e) = self.watch(now, 1.0 / timing.fps) {
            self.output.save_failed(&e);
        }
        None
    }

    /// After each frame, `frame` seconds long.
    fn watch(&mut self, now: Instant, frame: f64) -> io::Result<()> {
        if let Some(memory) = self.core.save_memory()
            && let Some(finished) = self.keeper.watch(memory, now, frame)?
        {
            if let Some(path) = finished.kept {
                self.output.kept(&path);
            }
            self.output.saved(memory);
        }
        let (looks, keeps) = (self.keeper.wants_look(), self.keeper.wants_state());
        if looks || keeps {
            let state = self.core.state().ok();
            if looks {
                self.keeper
                    .looked(state.as_ref().and_then(State::save_chip));
            }
            if keeps && let Some(state) = state {
                self.keeper.keep_state(state);
            }
        }
        Ok(())
    }

    /// When the game stopped before its save was known to be whole, lets it run on until it is,
    /// for as long as `may_go_on` says, as fast as it can and with nothing held: neither seen nor
    /// heard. The game is then back where it was, and only its finished save remains of what it did.
    /// Says whether there was a save to finish.
    ///
    /// [`Error::State`]: the game could not be brought back, and is further than the player left it.
    ///
    /// What [`Engine::flush`] writes is on the disk before anything runs.
    pub fn finish_save(
        &mut self,
        now: Instant,
        mut may_go_on: impl FnMut() -> bool,
    ) -> Result<bool, Error> {
        self.flush(now)?;
        if !self.keeper.is_worth_running_on() {
            return Ok(false);
        }
        // This also writes the note beside the save again: the disk may have refused it with the state
        // the player was given, which is of this very moment.
        let left = self.state()?;
        self.keeper.runs_on();
        let mut ran = Duration::ZERO;
        let mut done = Ok(());
        while done.is_ok() && self.keeper.is_pending() && ran < RUN_ON && may_go_on() {
            let frame = 1.0 / self.core.timing().fps;
            self.core.run(Input::default(), false, Vec::new);
            ran += Duration::from_secs_f64(frame);
            done = self.watch(now + ran, frame);
        }
        self.bring_back(&left)?;
        if let Some(memory) = self.core.save_memory() {
            self.keeper.is_back(memory);
        }
        done.map(|()| true).map_err(Error::Save)
    }

    /// Whatever the game wrote is on the disk when this returns.
    pub fn flush(&mut self, now: Instant) -> Result<(), Error> {
        match self.core.save_memory() {
            Some(memory) => self.keeper.flush(memory, now).map_err(Error::Save),
            None => Ok(()),
        }
    }

    /// See [`crate::Player::give_way`].
    pub fn give_way(&mut self) -> bool {
        self.keeper.forget_state()
    }

    pub fn resume(&mut self) {
        self.pacer.restart();
    }

    /// See [`crate::Player::reset`].
    pub fn reset(&mut self, now: Instant) -> Result<bool, Error> {
        self.flush(now)?;
        if let Some(memory) = self.core.save_memory()
            && self.keeper.is_part_of_finished(memory)
        {
            return Ok(false);
        }
        self.keep()?;
        self.core.reset();
        self.stray();
        Ok(true)
    }

    /// Before the game leaves the present moment: what it saved and `<save>` does not hold yet is put
    /// aside, or the next save would replace the only copy.
    fn keep(&mut self) -> Result<(), Error> {
        if let Some(memory) = self.core.save_memory()
            && let Some(path) = self.keeper.keep(memory).map_err(Error::Save)?
        {
            self.output.kept(&path);
        }
        Ok(())
    }

    fn stray(&mut self) {
        if let Some(memory) = self.core.save_memory() {
            self.keeper.stray(memory);
        }
    }

    pub fn state(&mut self) -> Result<State, Error> {
        let state = self.core.state()?;
        self.keeper.taken(&state.data);
        Ok(state)
    }

    pub fn load_state(&mut self, state: &State, now: Instant) -> Result<(), Error> {
        state.check(&self.core)?;
        self.flush(now)?;
        // A state brings its own save memory back with it.
        self.keep()?;
        let loaded = self.bring_back(state);
        self.stray();
        loaded
    }

    /// Loads `state`, or leaves the save memory as it is.
    fn bring_back(&mut self, state: &State) -> Result<(), Error> {
        let before = self.core.save_memory().map(|memory| memory.to_vec());
        let loaded = self.core.load_state(state);
        if loaded.is_err()
            && let (Some(memory), Some(before)) = (self.core.save_memory(), before)
        {
            // Half of the state may be there: it is nobody's save.
            let n = memory.len().min(before.len());
            memory[..n].copy_from_slice(&before[..n]);
        }
        loaded
    }
}

impl<O> Drop for Engine<O> {
    /// However the game ends, a panic of the output included, what it wrote is on the disk.
    fn drop(&mut self) {
        if let Some(memory) = self.core.save_memory() {
            let _ = self.keeper.flush(memory, Instant::now());
        }
    }
}

#[cfg(test)]
mod real_cores;
#[cfg(test)]
mod tests;
