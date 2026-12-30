//! The save of a game on disk, and when to write it.
//!
//! A DS game writes its save over several seconds. A copy taken in between looks corrupt to the
//! game, so what is known to be whole and what may not be never share a file:
//!
//! - `<save>` is only ever replaced by a save the game had finished writing;
//! - `<save>.previous` is the one it replaced;
//! - `<save>.unsettled` is what was in memory when the game was paused or closed too soon to know.
//!   It is the newest, so it is what the game finds next time, and it goes away with the next
//!   finished save;
//! - `<save>.kept-1`, `.kept-2`... are saves put aside for good, because the game went on from
//!   another one: nothing here ever writes over them or removes them.
//!
//! When the disk refuses `<save>`, the finished save may be whole in `<save>.unsettled` alone. It is
//! then put aside before anything that may be a part takes its place.
//!
//! Why the game gets the unsettled save, which may be half of one, and not the finished one: a save
//! made just before leaving is whole and looks the same, and giving the older one would lose it
//! without a word. Should it be a half, the game says so, or starts anew; the finished save was put
//! aside before the game ran, so nothing the game then writes can reach it.
//!
//! `<save>.unsettled-in` is not a save: it names the state taken while the game was not known to have
//! finished `<save>.unsettled`. In that state the game goes on with what it was writing, so there,
//! and nowhere else, a silence still proves that the save is whole.
//!
//! `<save>.unsettled-state` is not one either: it is the state of the game in the first silence of a
//! save that may go on. Nothing tells that silence from the end, so should the program be killed
//! there, the next start lets the game run on from that state, unseen, until the save is whole
//! ([`Cut`]).
//!
//! How the end of a save is known: a [`Silence`], counted in time of the game. That the memory stays
//! the same is not enough: a DS game writes all of its save each time, and just after another one
//! most of it is the same bytes. So the save chip is looked at too, in the states of melonDS DS: the
//! address of the last page is there, and moves whatever is written.
//!
//! What this does not see: between two pages the game asks the chip whether it is ready, and then the
//! chip looks the same whichever page came before. The game measured never rests there for more than
//! 4 frames in a whole save. One that wrote the same bytes in bursts, and rested there at every look,
//! would still be called finished too early.
//!
//! This module alone writes the first three. Whoever wants the game to start from another save asks
//! [`replace_save`], while no game runs on it.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::{State, System};

/// Added to the save's name: the finished save before this one.
pub const PREVIOUS: &str = ".previous";
/// Added to the save's name: what a pause or a stop caught before the game had finished writing.
pub const UNSETTLED: &str = ".unsettled";
/// Added to the save's name, with a number from 1: a save put aside for good.
pub const KEPT: &str = ".kept-";
/// Added to the save's name: the sha256 of the state the unsettled save goes on in.
const UNSETTLED_IN: &str = ".unsettled-in";
/// Added to the save's name: the game in the first silence of the save it is writing.
const UNSETTLED_STATE: &str = ".unsettled-state";
/// Added to the save's name: the same, once a start has tried to finish the save from it.
const TRIED_STATE: &str = ".unsettled-state-tried";
const PART: &str = ".part";

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    PathBuf::from(name)
}

/// What is done to files, one step at a time, so that a test can stop at any of them.
pub trait Disk: Send {
    /// Creates the file or empties it, writes it, and waits until it is on the disk.
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Replaces `to` if it exists.
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove(&mut self, path: &Path) -> io::Result<()>;

    /// The new file is whole before it takes the old one's name. If it cannot be, nothing of it is
    /// left: half a file would take the space that may be just what is missing.
    fn write_atomic(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let part = beside(path, PART);
        let written = self
            .write(&part, bytes)
            .and_then(|()| self.rename(&part, path));
        if written.is_err() {
            let _ = self.remove(&part);
        }
        written
    }
}

/// The disk itself.
#[derive(Debug, Clone, Copy)]
pub struct RealDisk;

impl<D: Disk + ?Sized> Disk for &mut D {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        (**self).write(path, bytes)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        (**self).rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        (**self).remove(path)
    }
}

impl Disk for RealDisk {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = File::create(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)?;
        // The new name itself must survive a power cut. Windows cannot open a folder this way, and
        // needs no such thing.
        if let Some(Ok(folder)) = to.parent().map(File::open) {
            folder.sync_all()?;
        }
        Ok(())
    }

    fn remove(&mut self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    RealDisk.write_atomic(path, bytes)
}

/// `None` when there is no such file. Any other failure is one: taking an unreadable save for a
/// missing one would start the game anew over it.
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The three files of one game's save.
struct Files<D> {
    path: PathBuf,
    disk: D,
    /// The unsettled file holds a finished save that `<save>` does not: the only whole copy.
    is_only_whole: bool,
}

impl<D: Disk> Files<D> {
    /// The newest save, and whether the game is known to have finished writing it.
    fn load(&self) -> io::Result<Option<(Vec<u8>, bool)>> {
        let finished = read(&self.path)?;
        if let Some(bytes) = read(&beside(&self.path, UNSETTLED))? {
            let same = finished.as_ref() == Some(&bytes);
            return Ok(Some((bytes, same)));
        }
        Ok(finished.map(|bytes| (bytes, true)))
    }

    fn has_unsettled(&self) -> bool {
        beside(&self.path, UNSETTLED).exists()
    }

    fn write_unsettled(&mut self, bytes: &[u8]) -> io::Result<()> {
        let path = beside(&self.path, UNSETTLED);
        self.disk.write_atomic(&path, bytes)
    }

    /// Copies what may be only a part of a save. The only whole one is put aside first: if it cannot
    /// be, it stays where it is.
    fn copy(&mut self, memory: &[u8]) -> io::Result<()> {
        if self.is_only_whole
            && let Some(whole) = read(&beside(&self.path, UNSETTLED))?
        {
            if whole == memory {
                return Ok(());
            }
            self.keep(&whole)?;
        }
        self.write_unsettled(memory)?;
        self.is_only_whole = false;
        Ok(())
    }

    fn forget_unsettled(&mut self) -> io::Result<()> {
        if self.has_unsettled() {
            self.disk.remove(&beside(&self.path, UNSETTLED))?;
        }
        self.is_only_whole = false;
        Ok(())
    }

    /// Puts `bytes` aside under a name of their own, and says which. The same bytes are never put
    /// aside twice.
    fn keep(&mut self, bytes: &[u8]) -> io::Result<PathBuf> {
        let mut number = 1;
        loop {
            let path = beside(&self.path, &format!("{KEPT}{number}"));
            match read(&path)? {
                Some(kept) if kept == bytes => return Ok(path),
                Some(_) => number += 1,
                None => {
                    self.disk.write_atomic(&path, bytes)?;
                    return Ok(path);
                }
            }
        }
    }

    /// Whatever step this stops at, [`Files::load`] gives the save before or this one, whole, and
    /// a finished save is still there. `keep` puts the replaced one aside, and says where.
    fn write_finished(&mut self, bytes: &[u8], keep: bool) -> io::Result<Option<PathBuf>> {
        // `load` prefers the unsettled file: it must not be older than the finished one.
        if self.has_unsettled() {
            let there = read(&beside(&self.path, UNSETTLED));
            if !there.is_ok_and(|there| there.as_deref() == Some(bytes)) {
                self.write_unsettled(bytes)?;
            }
            self.is_only_whole = true;
        }
        let old = read(&self.path)?;
        let mut kept = None;
        // Already there when only the last step failed: the previous save must not become this one.
        if old.as_deref() != Some(bytes) {
            if let Some(old) = old {
                if keep {
                    kept = Some(self.keep(&old)?);
                }
                let previous = beside(&self.path, PREVIOUS);
                self.disk.write_atomic(&previous, &old)?;
            }
            self.disk.write_atomic(&self.path, bytes)?;
        }
        self.forget_unsettled()?;
        Ok(kept)
    }
}

/// Makes `bytes` the save the game finds next time, whole or not at all: whatever step this stops
/// at, the game finds the save it would have found before, or this one. After an error it finds the
/// one from before. What was there is dropped, the unsettled save included, so whoever calls this
/// has kept it all.
///
/// Never while a game runs on this save: it would write its own over it. To start a game with
/// another save, see [`crate::Beginning::Save`].
pub fn replace_save(disk: &mut dyn Disk, save: &Path, bytes: &[u8]) -> io::Result<()> {
    let unsettled = beside(save, UNSETTLED);
    let (part, unsettled_part) = (beside(save, PART), beside(&unsettled, PART));
    let holds = |path: &Path| read(path).is_ok_and(|found| found.as_deref() == Some(bytes));
    let has_unsettled = unsettled.exists();
    if holds(save) {
        return if has_unsettled {
            disk.remove(&unsettled)
        } else {
            Ok(())
        };
    }
    // All that takes space comes first. Then one rename changes what the game finds: the unsettled
    // file goes before the other. A rename may be done and still say it failed.
    let mut change = || {
        disk.write(&part, bytes)?;
        if has_unsettled {
            disk.write(&unsettled_part, bytes)?;
            let renamed = disk.rename(&unsettled_part, &unsettled);
            renamed.or_else(|e| holds(&unsettled).then_some(()).ok_or(e))
        } else {
            let renamed = disk.rename(&part, save);
            renamed.or_else(|e| holds(save).then_some(()).ok_or(e))
        }
    };
    if let Err(e) = change() {
        let _ = disk.remove(&part);
        let _ = disk.remove(&unsettled_part);
        return Err(e);
    }
    // From here on the game finds the right save, even if this fails.
    if has_unsettled && disk.rename(&part, save).is_ok() {
        let _ = disk.remove(&unsettled);
    }
    Ok(())
}

/// After how many seconds of the game without a write the game has finished its save.
///
/// Of the game, not of the clock: a game that runs slowly also writes slowly, and a device that
/// slept wrote nothing at all.
///
/// A real DS game wrote one save in four parts, at most 3.3 seconds apart: this is half as much
/// again. No GBA game was seen to stop in the middle.
fn quiet(system: System) -> f64 {
    match system {
        System::Gba => 1.0,
        System::Ds => 5.0,
    }
}

/// When a DS game's save chip is looked at in a silence. It takes a state, which is too long to be
/// done at each frame. Two looks alike are not enough: between two pages the game asks the chip
/// whether it is ready, always the same way, and that is what one look in thirty falls on.
const LOOKS: [f64; 3] = [1.0, 3.0, 5.0];

/// How many seconds of the game the memory must stay the same when the chip says nothing: it cannot
/// be seen, or the game never leaves it alone. A real game took 7.3 seconds to write a whole save,
/// each time: this is twice as much.
const UNSEEN: f64 = 15.0;

/// How long a game has written nothing for, in seconds of the game.
#[derive(Default)]
pub(crate) struct Silence {
    /// Since the memory changed.
    same: f64,
    /// Since the memory changed or the save chip was seen to have moved.
    still: f64,
    /// The save chip when it was last looked at.
    chip: Option<Vec<u8>>,
    /// How many looks at it were alike since then.
    alike: usize,
}

impl Silence {
    /// One more frame did not change the memory. After one that did, a silence begins anew.
    pub fn lasts(&mut self, frame: f64) {
        self.same += frame;
        self.still += frame;
    }

    /// Whether the game has finished what it was writing.
    pub fn is_over(&self, system: System) -> bool {
        let is_seen = system == System::Gba || self.alike == LOOKS.len();
        self.still >= quiet(system) && is_seen || self.same >= UNSEEN
    }

    /// Whether [`Silence::looked`] is to be told of the save chip now.
    pub fn wants_look(&self, system: System) -> bool {
        let next = LOOKS.get(self.alike);
        system == System::Ds && next.is_some_and(|next| self.still >= *next)
    }

    /// `chip` is what the game's state says of it, if anything.
    pub fn looked(&mut self, chip: Option<Vec<u8>>) {
        if chip.is_some() && (self.chip.is_none() || self.chip == chip) {
            self.alike += 1;
        } else {
            // The game wrote what was there already.
            self.still = 0.0;
            self.alike = 0;
        }
        self.chip = chip;
    }

    /// What was to be done at the end of it failed: it is over again in [`STILL`].
    fn try_again(&mut self, system: System) {
        self.still = quiet(system) - STILL;
        self.same = self.same.min(UNSEEN - STILL);
    }
}

/// How many seconds of the game the memory must stay the same to be copied, finished or not: the
/// program may be killed before anybody knows. Also how long until a write that failed is tried
/// again.
const STILL: f64 = 1.0;
/// How often a GBA game that never stops writing gets its memory copied all the same.
const RESTLESS: Duration = Duration::from_secs(10);

/// A change of the memory that `<save>` does not hold yet.
struct Pending {
    silence: Silence,
    /// When the memory was last copied to the disk, or first changed.
    copied_at: Instant,
    /// Whether the unsettled file holds the memory as it is, or the whole save it led to.
    copied: bool,
    /// Whether a state of the game was asked for since the first change, and did not give way.
    has_state: bool,
}

/// A save the program was killed in the middle of: what was in memory, and the game a little before.
pub(crate) struct Cut {
    pub state: State,
    pub memory: Vec<u8>,
}

impl Cut {
    /// What the last run left beside the save at `path`. A state is given twice at most: the program
    /// may be closed while it is tried, but one that brings it down must not do so at every start.
    /// Once it was tried, whatever came out of it, [`Cut::forget`] is to be called.
    pub fn take(path: &Path) -> Option<Cut> {
        let (state, tried) = (beside(path, UNSETTLED_STATE), beside(path, TRIED_STATE));
        let found = if state.exists() {
            RealDisk.rename(&state, &tried).ok()?;
            State::read(&tried)
        } else {
            let found = State::read(&tried);
            if tried.exists() {
                std::fs::remove_file(&tried).ok()?;
            }
            found
        };
        let memory = read(&beside(path, UNSETTLED)).ok().flatten();
        let cut = found.ok().zip(memory);
        if cut.is_none() {
            Cut::forget(path);
        }
        cut.map(|(state, memory)| Cut { state, memory })
    }

    pub fn forget(path: &Path) {
        Help::new(path).forget();
    }

    /// The game ran on, and `whole` is its save. Says where the one it replaces was put aside, as it
    /// is whenever the game starts after an unfinished save.
    pub fn finish(path: &Path, whole: &[u8]) -> io::Result<Option<PathBuf>> {
        let mut files = Files {
            path: path.to_owned(),
            disk: RealDisk,
            is_only_whole: false,
        };
        let mut help = Help::new(path);
        help.give_way(|| files.write_finished(whole, true))
    }
}

/// The state kept beside a save, in case the program is killed. It is large, and only a help: it
/// never costs a save.
struct Help {
    /// The save's.
    path: PathBuf,
    /// It is written while the game goes on.
    writing: Option<JoinHandle<()>>,
}

impl Help {
    fn new(path: &Path) -> Help {
        Help {
            path: path.to_owned(),
            writing: None,
        }
    }

    fn write(&mut self, state: State) {
        self.wait();
        let path = beside(&self.path, UNSETTLED_STATE);
        let write = move || drop(state.write(&path));
        self.writing = std::thread::Builder::new().spawn(write).ok();
    }

    /// Says whether there was anything.
    fn forget(&mut self) -> bool {
        self.wait();
        let state = beside(&self.path, UNSETTLED_STATE);
        // A kill in the middle of its writing leaves the part.
        let files = [beside(&state, PART), state, beside(&self.path, TRIED_STATE)];
        files.iter().fold(false, |any, file| {
            // Most often there is none.
            std::fs::remove_file(file).is_ok() | any
        })
    }

    /// Writes a save. Should that fail, the space the state takes may be all that is missing.
    fn give_way<T>(&mut self, mut write: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        write().or_else(|e| if self.forget() { write() } else { Err(e) })
    }

    fn wait(&mut self) {
        if let Some(writing) = self.writing.take() {
            let _ = writing.join();
        }
    }
}

impl Drop for Help {
    /// The next game may be on the same save.
    fn drop(&mut self) {
        self.wait();
    }
}

/// Watches the save memory of the running game and writes it when it is time.
pub(crate) struct Keeper<D = RealDisk> {
    files: Files<D>,
    system: System,
    /// What `<save>` holds, as the memory looks. Empty when it holds nothing.
    finished: Vec<u8>,
    seen: Vec<u8>,
    /// The save the game was given, for as long as it changed nothing: until mGBA knows the size of
    /// the memory, the memory is longer than the save.
    given: Option<Vec<u8>>,
    pending: Option<Pending>,
    /// The memory does not come from `<save>`: a reset or a state cut the story in two. The next
    /// finished save puts `<save>` aside instead of only pushing it to `.previous`.
    strayed: bool,
    /// The game runs on ahead of the player: the files stay what they were when they left, until
    /// the save is finished.
    ahead: bool,
    /// The game ran on ahead from the memory as it is, and `<save>` is where that led: what is in
    /// memory may be only a part of it. This is the silence since the player plays on. Once it is
    /// over, it says the game will not go on writing here: the memory is a save.
    led_to_finished: Option<Silence>,
    /// The first silence of a save has just lasted long enough: see [`Keeper::wants_state`].
    wants_state: bool,
    help: Help,
}

/// A finished save was written. `kept` is where the one it replaced was put aside, if it was.
#[derive(Debug, PartialEq)]
pub(crate) struct Finished {
    pub kept: Option<PathBuf>,
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// mGBA only learns the real size of the memory while the game runs, and then gives a shorter one:
/// that is not a change.
fn changed(memory: &[u8], old: &[u8]) -> bool {
    old.get(..memory.len()) != Some(memory)
}

impl Keeper {
    /// Puts the newest save into the memory of a game that has not run yet. When that is not the
    /// finished one, says where the finished one was put aside.
    pub fn load(
        path: PathBuf,
        system: System,
        memory: Option<&mut [u8]>,
    ) -> io::Result<(Keeper, Option<PathBuf>)> {
        Keeper::load_on(RealDisk, path, system, memory)
    }
}

impl<D: Disk> Keeper<D> {
    fn load_on(
        disk: D,
        path: PathBuf,
        system: System,
        memory: Option<&mut [u8]>,
    ) -> io::Result<(Keeper<D>, Option<PathBuf>)> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let help = Help::new(&path);
        let mut files = Files {
            path,
            disk,
            is_only_whole: false,
        };
        let loaded = files.load()?;
        let settled = loaded.as_ref().is_none_or(|(_, settled)| *settled);
        let mut seen = Vec::new();
        if let Some(memory) = memory {
            if let Some((bytes, _)) = &loaded {
                let n = bytes.len().min(memory.len());
                memory[..n].copy_from_slice(&bytes[..n]);
            }
            seen = memory.to_vec();
        } else if loaded.is_some() {
            // Playing on would sooner or later write over a save the game never saw.
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the game has no memory to put it in",
            ));
        }
        let mut kept = None;
        let mut strayed = false;
        if !settled && let Some(finished) = read(&files.path)? {
            // Without space the game starts all the same: `<save>` stays, and nothing replaces it
            // before it is put aside.
            match files.keep(&finished) {
                Ok(path) => kept = Some(path),
                Err(_) => strayed = true,
            }
        }
        let keeper = Keeper {
            files,
            system,
            finished: if settled { seen.clone() } else { Vec::new() },
            seen,
            given: loaded.map(|(bytes, _)| bytes),
            pending: None,
            strayed,
            ahead: false,
            led_to_finished: None,
            wants_state: false,
            help,
        };
        Ok((keeper, kept))
    }

    /// After each frame. `frame` is the length of one. Says when a finished save was written.
    pub fn watch(
        &mut self,
        memory: &[u8],
        now: Instant,
        frame: f64,
    ) -> io::Result<Option<Finished>> {
        self.look(memory, now);
        if let Some(silence) = &mut self.led_to_finished {
            silence.lasts(frame);
            if silence.is_over(self.system) {
                let silence = self.led_to_finished.take().unwrap_or_default();
                if changed(memory, &self.finished) {
                    // Written just below. What the game did while nobody played is put aside.
                    self.strayed = true;
                    self.pending = Some(Pending {
                        silence,
                        copied_at: now,
                        copied: false,
                        has_state: true,
                    });
                }
            }
        }
        let Some(pending) = &mut self.pending else {
            return Ok(None);
        };
        pending.silence.lasts(frame);
        if pending.silence.is_over(self.system) {
            // Should the write fail.
            pending.silence.try_again(self.system);
            if !changed(memory, &self.finished) {
                // It changed, then came back to what `<save>` holds: nothing new to keep.
                self.files.forget_unsettled()?;
                self.pending = None;
                self.forget_state();
                return Ok(None);
            }
            let (files, strayed) = (&mut self.files, self.strayed);
            let write = || files.write_finished(memory, strayed);
            let kept = match self.help.give_way(write) {
                Ok(kept) => kept,
                Err(e) => {
                    self.forget_state();
                    return Err(e);
                }
            };
            self.finished = memory.to_vec();
            self.pending = None;
            self.strayed = false;
            self.led_to_finished = self.ahead.then(Silence::default);
            self.forget_state();
            return Ok(Some(Finished { kept }));
        }
        if self.ahead {
            return Ok(None);
        }
        // Once per silence, even if it fails.
        let same = pending.silence.same;
        if same >= STILL && same - frame < STILL {
            // A pause may have copied it already.
            if !pending.copied {
                let files = &mut self.files;
                self.help.give_way(|| files.copy(memory))?;
                pending.copied = true;
            }
            self.wants_state = !std::mem::replace(&mut pending.has_state, true);
        }
        if self.system == System::Gba && now - pending.copied_at >= RESTLESS {
            pending.copied_at = now;
            self.files.copy(memory)?;
            pending.copied = true;
        }
        Ok(None)
    }

    /// Before the game stops running for a while or for good: whatever it wrote is on the disk.
    pub fn flush(&mut self, memory: &[u8], now: Instant) -> io::Result<()> {
        self.look(memory, now);
        if let Some(pending) = &mut self.pending
            && !pending.copied
            && (changed(memory, &self.finished) || self.files.has_unsettled())
        {
            let files = &mut self.files;
            self.help.give_way(|| files.copy(memory))?;
            pending.copied = true;
        }
        Ok(())
    }

    /// Before a state or a reset replaces the present moment: puts the memory aside if `<save>` does not hold
    /// it, nor the whole of what it is a part of, and says where.
    pub fn keep(&mut self, memory: &[u8]) -> io::Result<Option<PathBuf>> {
        if !changed(memory, &self.finished) || self.led_to_finished.is_some() {
            return Ok(None);
        }
        let save = self.given.as_deref().unwrap_or(memory);
        self.files.keep(save).map(Some)
    }

    /// Whether `<save>` holds the whole of a save that `memory` has only a part of.
    pub fn is_part_of_finished(&self, memory: &[u8]) -> bool {
        self.led_to_finished.is_some() && changed(memory, &self.finished)
    }

    /// After a reset or a state, `memory` is not what the game was writing any more, and nobody
    /// will finish it: only what the game writes from now on can make a finished save.
    pub fn stray(&mut self, memory: &[u8]) {
        if changed(memory, &self.seen) {
            self.given = None;
            self.led_to_finished = None;
        }
        self.seen = memory.to_vec();
        self.pending = None;
        self.strayed |= changed(memory, &self.finished);
        self.forget_state();
    }

    /// Whether the state of the game is to be given to [`Keeper::keep_state`] now. Once per save:
    /// from its first silence, the game goes through all the others.
    pub fn wants_state(&mut self) -> bool {
        std::mem::take(&mut self.wants_state)
    }

    /// Whether the save chip is to be given to [`Keeper::looked`] now.
    pub fn wants_look(&self) -> bool {
        let pending = self.pending.as_ref().map(|p| &p.silence);
        let silence = pending.or(self.led_to_finished.as_ref());
        silence.is_some_and(|silence| silence.wants_look(self.system))
    }

    /// See [`Silence::looked`].
    pub fn looked(&mut self, chip: Option<Vec<u8>>) {
        let pending = self.pending.as_mut().map(|p| &mut p.silence);
        if let Some(silence) = pending.or(self.led_to_finished.as_mut()) {
            silence.looked(chip);
        }
    }

    /// Without it, a save cut by a kill only stays unfinished.
    pub fn keep_state(&mut self, state: State) {
        self.help.write(state);
    }

    #[cfg(test)]
    pub fn wait_for_the_disk(&mut self) {
        self.help.wait();
    }

    /// The save it was in the middle of is whole, or nobody goes on with it. Or its space is wanted
    /// for more than a help: a save still pending then gets another in its next silence. Says
    /// whether there was a state.
    pub fn forget_state(&mut self) -> bool {
        self.wants_state = false;
        if let Some(pending) = &mut self.pending {
            pending.has_state = false;
        }
        self.help.forget()
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// `state` was just taken. If it is of a moment whose save is in the unsettled file, the game
    /// can finish that save when it starts from there.
    pub fn taken(&mut self, state: &[u8]) {
        if self.pending.as_ref().is_some_and(|p| p.copied) {
            let path = beside(&self.files.path, UNSETTLED_IN);
            // Without it the save only stays unfinished.
            let _ = self
                .files
                .disk
                .write_atomic(&path, sha256(state).as_bytes());
        }
    }

    /// The game has just begun from `state`, which gave `memory`: when that is the unsettled save,
    /// and the game was still at it in that state, the change is pending again.
    pub fn go_on(&mut self, memory: &[u8], state: &[u8], now: Instant) {
        let holds = |suffix: &str, bytes: &[u8]| {
            read(&beside(&self.files.path, suffix)).is_ok_and(|f| f.as_deref() == Some(bytes))
        };
        if holds(UNSETTLED, memory) && holds(UNSETTLED_IN, sha256(state).as_bytes()) {
            self.pending = Some(Pending {
                silence: Silence::default(),
                copied_at: now,
                copied: true,
                has_state: false,
            });
        }
    }

    /// Whether the last [`Keeper::flush`] left a change on the disk that is worth running on for.
    pub fn is_worth_running_on(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.copied)
    }

    /// The game is about to run on, until [`Keeper::is_back`].
    pub fn runs_on(&mut self) {
        self.ahead = true;
    }

    /// The game ran on, then went back to where the player left it, and `memory` with it. A save
    /// it was in the middle of there, it goes on writing. The quiet it had meanwhile counts for
    /// nothing any more: the same frames would be counted again next time.
    pub fn is_back(&mut self, memory: &[u8]) {
        self.ahead = false;
        self.seen = memory.to_vec();
        if let Some(pending) = &mut self.pending {
            pending.silence = Silence::default();
            // What was copied before it ran on, or the whole save if `<save>` was refused: this may
            // be only a part of it, and must not replace it.
            pending.copied = true;
        }
    }

    fn look(&mut self, memory: &[u8], now: Instant) {
        if !changed(memory, &self.seen) {
            return;
        }
        self.given = None;
        self.led_to_finished = None;
        self.seen.clear();
        self.seen.extend_from_slice(memory);
        let before = self.pending.as_ref();
        self.pending = Some(Pending {
            silence: Silence::default(),
            copied_at: before.map_or(now, |p| p.copied_at),
            copied: false,
            has_state: before.is_some_and(|p| p.has_state),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disk whose program dies at step `left`. A write that dies has written half.
    struct Dying {
        left: usize,
    }

    impl Dying {
        fn step(&mut self) -> io::Result<()> {
            self.left = self
                .left
                .checked_sub(1)
                .ok_or_else(|| io::Error::other("stopped here"))?;
            Ok(())
        }
    }

    impl Disk for Dying {
        fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            if let Err(stopped) = self.step() {
                std::fs::write(path, &bytes[..bytes.len() / 2])?;
                return Err(stopped);
            }
            RealDisk.write(path, bytes)
        }
        fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
            self.step()?;
            RealDisk.rename(from, to)
        }
        fn remove(&mut self, path: &Path) -> io::Result<()> {
            self.step()?;
            RealDisk.remove(path)
        }
    }

    const OLDER: &[u8] = b"the save before the last";
    const OLD: &[u8] = b"the last finished save";
    const CAUGHT: &[u8] = b"half of the n";
    const NEW: &[u8] = b"the new save, finished";

    /// Runs `write` with a stop at each of its steps in turn, and `check` on what each one left.
    /// Says how many steps there are.
    fn stopped_everywhere(
        unsettled: bool,
        write: impl Fn(&mut Files<Dying>) -> io::Result<()>,
        check: impl Fn(&Files<RealDisk>, usize),
    ) -> usize {
        for left in 0.. {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("a.sav");
            std::fs::write(&path, OLD).unwrap();
            std::fs::write(beside(&path, PREVIOUS), OLDER).unwrap();
            if unsettled {
                std::fs::write(beside(&path, UNSETTLED), CAUGHT).unwrap();
            }
            let mut files = Files {
                path: path.clone(),
                disk: Dying { left },
                is_only_whole: false,
            };
            let done = write(&mut files).is_ok();
            let files = Files {
                path,
                disk: RealDisk,
                is_only_whole: false,
            };
            check(&files, left);
            if done {
                return left;
            }
        }
        unreachable!()
    }

    #[test]
    fn a_write_cut_in_the_middle_leaves_the_previous_save_whole() {
        for unsettled in [false, true] {
            let before = if unsettled { CAUGHT } else { OLD };
            let steps = stopped_everywhere(
                unsettled,
                |files| files.write_finished(NEW, false).map(drop),
                |files, step| {
                    let (newest, _) = files.load().unwrap().unwrap();
                    assert!(newest == before || newest == NEW, "step {step}");
                    // The last finished save is still there under one of the two names.
                    let main = read(&files.path).unwrap().unwrap();
                    let previous = read(&beside(&files.path, PREVIOUS)).unwrap().unwrap();
                    assert!(main == OLD || main == NEW, "step {step}");
                    assert!(previous == OLD || previous == OLDER, "step {step}");
                    assert!(main == OLD || previous == OLD, "step {step}");
                },
            );
            assert_eq!(steps, if unsettled { 7 } else { 4 });
        }
    }

    #[test]
    fn a_retry_after_a_failed_last_step_leaves_the_previous_save() {
        let last_step = 6;
        stopped_everywhere(
            true,
            |files| files.write_finished(NEW, false).map(drop),
            |files, step| {
                if step == last_step {
                    let mut files = Files {
                        path: files.path.clone(),
                        disk: RealDisk,
                        is_only_whole: false,
                    };
                    assert!(files.has_unsettled());
                    files.write_finished(NEW, false).unwrap();
                    let previous = read(&beside(&files.path, PREVIOUS)).unwrap();
                    assert_eq!(previous.as_deref(), Some(OLD));
                    assert_eq!(files.load().unwrap(), Some((NEW.to_vec(), true)));
                }
            },
        );
    }

    #[test]
    fn a_pause_cut_in_the_middle_leaves_the_previous_save_whole() {
        let steps = stopped_everywhere(
            false,
            |files| files.write_unsettled(CAUGHT),
            |files, step| {
                let (newest, _) = files.load().unwrap().unwrap();
                assert!(newest == OLD || newest == CAUGHT, "step {step}");
                assert_eq!(read(&files.path).unwrap().unwrap(), OLD);
            },
        );
        assert_eq!(steps, 2);
    }

    #[test]
    fn a_finished_save_replaces_the_unsettled_one() {
        let folder = tempfile::tempdir().unwrap();
        let mut files = Files {
            path: folder.path().join("a.sav"),
            disk: RealDisk,
            is_only_whole: false,
        };
        assert!(files.load().unwrap().is_none());
        files.write_finished(OLD, false).unwrap();
        files.write_unsettled(CAUGHT).unwrap();
        assert_eq!(files.load().unwrap(), Some((CAUGHT.to_vec(), false)));
        files.write_finished(NEW, false).unwrap();
        assert_eq!(files.load().unwrap(), Some((NEW.to_vec(), true)));
        assert!(!files.has_unsettled());
        let previous = read(&beside(&files.path, PREVIOUS)).unwrap();
        assert_eq!(previous.as_deref(), Some(OLD));
    }

    #[test]
    fn a_save_that_cannot_be_read_is_not_a_missing_save() {
        let folder = tempfile::tempdir().unwrap();
        // A folder where the save should be: there, and unreadable on every system.
        let path = folder.path().join("a.sav");
        std::fs::create_dir(&path).unwrap();
        assert!(Keeper::load(path, System::Ds, Some(&mut [0; 4])).is_err());
    }

    #[test]
    fn a_save_the_game_has_no_memory_for_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.sav");
        assert!(Keeper::load(path.clone(), System::Ds, None).is_ok());
        std::fs::write(&path, OLD).unwrap();
        assert!(Keeper::load(path.clone(), System::Ds, None).is_err());
        assert_eq!(std::fs::read(path).unwrap(), OLD);
    }

    #[test]
    fn a_finished_save_that_cannot_be_put_aside_at_the_start_is_before_it_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.sav");
        std::fs::write(&path, OLD).unwrap();
        std::fs::write(beside(&path, UNSETTLED), CAUGHT).unwrap();
        // A folder in the way: nothing can be put aside.
        let way = beside(&path, ".kept-1.part");
        std::fs::create_dir(&way).unwrap();
        let mut memory = [0; 8];
        let (mut keeper, kept) = Keeper::load(path.clone(), System::Ds, Some(&mut memory)).unwrap();
        assert_eq!((kept, &memory[..]), (None, &CAUGHT[..8]));
        let start = Instant::now();
        let mut finish = |frames| {
            (0..frames).try_for_each(|_| keeper.frame(b"finished", start, 1.0, 0).map(drop))
        };
        assert!(finish(6).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), OLD);
        std::fs::remove_dir(&way).unwrap();
        finish(1).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"finished");
        assert_eq!(std::fs::read(beside(&path, ".kept-1")).unwrap(), OLD);
    }

    #[test]
    fn a_save_is_put_aside_as_it_was_given_while_the_memory_is_larger() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.sav");
        std::fs::write(beside(&path, UNSETTLED), b"half").unwrap();
        let mut memory = [0xff; 8];
        let (mut keeper, _) = Keeper::load(path.clone(), System::Gba, Some(&mut memory)).unwrap();
        assert_eq!(&memory, b"half\xff\xff\xff\xff");
        // A reset leaves the memory as it was: the same save again.
        for _ in 0..2 {
            let kept = keeper.keep(&memory).unwrap().unwrap();
            assert_eq!(std::fs::read(&kept).unwrap(), b"half");
            assert_eq!(kept, beside(&path, ".kept-1"));
            keeper.stray(&memory);
        }
        // From the first change on, the memory is what counts.
        memory[4] = b'!';
        keeper.flush(&memory, Instant::now()).unwrap();
        let kept = keeper.keep(&memory).unwrap().unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), memory);
    }

    /// A disk with room for so many bytes, all in one folder. What does not fit is cut.
    struct Small {
        folder: PathBuf,
        room: usize,
    }

    impl Small {
        fn taken(&self) -> usize {
            let files = std::fs::read_dir(&self.folder).unwrap();
            files
                .map(|f| f.unwrap().metadata().unwrap().len() as usize)
                .sum()
        }
    }

    impl Disk for Small {
        fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            RealDisk.write(path, &[])?;
            let left = self.room - self.taken();
            RealDisk.write(path, &bytes[..bytes.len().min(left)])?;
            if bytes.len() > left {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        }
        fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
            RealDisk.rename(from, to)
        }
        fn remove(&mut self, path: &Path) -> io::Result<()> {
            RealDisk.remove(path)
        }
    }

    #[test]
    fn a_file_that_does_not_fit_takes_no_space() {
        let folder = tempfile::tempdir().unwrap();
        let mut disk = Small {
            folder: folder.path().to_owned(),
            room: 700,
        };
        let path = folder.path().join("a.state");
        assert!(disk.write_atomic(&path, &[0; 1000]).is_err());
        assert_eq!(disk.taken(), 0);
    }

    #[test]
    fn a_state_never_takes_the_space_a_save_needs() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.sav");
        std::fs::write(&path, [1; 100]).unwrap();
        let disk = Small {
            folder: folder.path().to_owned(),
            room: 700,
        };
        let mut memory = [0; 100];
        let loaded = Keeper::load_on(disk, path.clone(), System::Ds, Some(&mut memory));
        let mut keeper = loaded.unwrap().0;
        let now = Instant::now();
        for _ in 0..2 {
            assert_eq!(keeper.frame(&[2; 100], now, 0.6, 0).unwrap(), None);
        }
        assert!(keeper.wants_state());
        // It fits, and leaves too little for another copy of the save.
        let state = beside(&path, UNSETTLED_STATE);
        std::fs::write(&state, [0; 450]).unwrap();
        for _ in 0..2 {
            assert_eq!(keeper.frame(&[3; 100], now, 0.6, 0).unwrap(), None);
        }
        assert_eq!(read(&beside(&path, UNSETTLED)).unwrap().unwrap(), [3; 100]);
        assert!(!state.exists());
        // The same when the save is finished.
        std::fs::write(&state, [0; 450]).unwrap();
        let done = (0..8).any(|_| keeper.frame(&[3; 100], now, 0.6, 0).unwrap().is_some());
        assert!(done);
        assert_eq!(read(&path).unwrap().unwrap(), [3; 100]);
        assert!(!state.exists());
    }

    impl<D: Disk> Keeper<D> {
        /// One frame, as the engine does it, of a game whose save chip shows `chip`.
        fn frame(
            &mut self,
            memory: &[u8],
            now: Instant,
            frame: f64,
            chip: u8,
        ) -> io::Result<Option<Finished>> {
            let done = self.watch(memory, now, frame);
            if self.wants_look() {
                self.looked(Some(vec![chip]));
            }
            done
        }
    }

    /// A save of 8 bytes, watched at 60 frames per second.
    struct Watched {
        _folder: tempfile::TempDir,
        path: PathBuf,
        keeper: Keeper,
        now: Instant,
    }

    const FRAME: f64 = 1.0 / 60.0;

    impl Watched {
        fn new(system: System) -> Watched {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("a.sav");
            std::fs::write(&path, OLD).unwrap();
            let mut memory = [0; 8];
            let (keeper, kept) = Keeper::load(path.clone(), system, Some(&mut memory)).unwrap();
            assert_eq!(kept, None);
            assert_eq!(memory, OLD[..8]);
            Watched {
                _folder: folder,
                path,
                keeper,
                now: Instant::now(),
            }
        }

        fn frames(&mut self, n: u32, memory: impl Fn(u32) -> Vec<u8>) -> bool {
            (0..n).fold(false, |saved, i| {
                self.now += Duration::from_secs_f64(FRAME);
                let wrote = self.keeper.frame(&memory(i), self.now, FRAME, 0).unwrap();
                saved | wrote.is_some()
            })
        }

        fn on_disk(&self) -> Vec<u8> {
            std::fs::read(&self.path).unwrap()
        }
    }

    #[test]
    fn a_pause_is_not_a_silence_of_the_game() {
        let mut w = Watched::new(System::Ds);
        w.frames(1, |_| b"halfway ".to_vec());
        w.keeper.flush(b"halfway ", w.now).unwrap();
        assert_eq!(w.on_disk(), OLD);
        let caught = std::fs::read(beside(&w.path, UNSETTLED)).unwrap();
        assert_eq!(caught, b"halfway ");

        w.now += Duration::from_secs(3600);
        assert!(!w.frames(270, |_| b"halfway ".to_vec()));
        assert!(w.frames(310, |_| b"finished".to_vec()));
        assert_eq!(w.on_disk(), b"finished");
    }

    #[test]
    fn a_device_that_slept_without_a_pause_is_not_a_silence_of_the_game() {
        let mut w = Watched::new(System::Ds);
        w.frames(1, |_| b"halfway ".to_vec());
        w.now += Duration::from_secs(3600);
        assert!(!w.frames(270, |_| b"halfway ".to_vec()));
        assert_eq!(w.on_disk(), OLD);
    }

    #[test]
    fn a_save_the_game_goes_no_further_with_is_not_a_part_of_what_it_did_unseen() {
        let mut w = Watched::new(System::Ds);
        w.frames(1, |_| b"the save".to_vec());
        w.keeper.flush(b"the save", w.now).unwrap();
        w.keeper.runs_on();
        while w.keeper.is_pending() {
            w.frames(1, |_| b"and more".to_vec());
        }
        w.keeper.is_back(b"the save");
        assert_eq!(w.on_disk(), b"and more");

        // The game may still be about to write the rest.
        assert!(!w.frames(290, |_| b"the save".to_vec()));
        assert!(w.keeper.is_part_of_finished(b"the save"));
        // The player did something else.
        assert!(w.frames(20, |_| b"the save".to_vec()));
        assert!(!w.keeper.is_part_of_finished(b"the save"));
        assert_eq!(w.on_disk(), b"the save");
        let aside = std::fs::read(beside(&w.path, ".kept-1")).unwrap();
        assert_eq!(aside, b"and more");
        assert!(!w.frames(400, |_| b"the save".to_vec()), "only once");
    }

    #[test]
    fn a_memory_that_comes_back_to_the_finished_save_is_not_a_new_save() {
        let mut w = Watched::new(System::Ds);
        w.frames(1, |_| b"halfway ".to_vec());
        w.keeper.flush(b"halfway ", w.now).unwrap();
        assert!(!w.frames(310, |_| OLD[..8].to_vec()));
        assert_eq!(w.on_disk(), OLD);
        assert!(!beside(&w.path, UNSETTLED).exists());
        assert!(!beside(&w.path, PREVIOUS).exists());
    }

    #[test]
    fn a_shorter_memory_is_not_a_change() {
        let mut w = Watched::new(System::Gba);
        assert!(!w.frames(200, |_| OLD[..4].to_vec()));
        w.keeper.flush(&OLD[..4], w.now).unwrap();
        assert_eq!(w.on_disk(), OLD);
        assert!(!beside(&w.path, UNSETTLED).exists());
    }

    #[test]
    fn a_gba_game_that_never_stops_writing_is_copied_every_ten_seconds() {
        for (system, copied) in [(System::Gba, true), (System::Ds, false)] {
            let mut w = Watched::new(system);
            assert!(!w.frames(630, |i| (u64::from(i) + 1).to_le_bytes().to_vec()));
            assert_eq!(w.on_disk(), OLD);
            assert_eq!(beside(&w.path, UNSETTLED).exists(), copied);
        }
    }
}
