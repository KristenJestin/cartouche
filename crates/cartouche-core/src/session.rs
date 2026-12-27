//! A game being played, and what it adds to its timeline.
//!
//! Three threads meet here. The game's own hands over its saves and goes on at once: it never waits
//! for an entry. A writer turns them into entries, one after another. The caller's does what was
//! asked, and waits until it is on the disk.

use std::cell::Cell;
use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError, RwLock, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use cartouche_emu::{Buttons, Emulator, Output, Picture, Player, Setup, State};

use crate::timeline::{Content, Found, New, Playing, lock};
use crate::{Cause, Entry, EntryId, Error, Timeline};

#[cfg(test)]
mod tests;

/// What to play, and where what it needs is. The save is the timeline's.
#[derive(Debug, Clone)]
pub struct Place {
    /// A `.gba`, a `.nds`, or a `.zip` that holds one of them.
    pub game: PathBuf,
    /// See [`Setup::cores`].
    pub cores: PathBuf,
    /// See [`Setup::folder`].
    pub folder: PathBuf,
}

/// What happened to the timeline while the game ran, without anybody asking.
#[derive(Debug)]
pub enum News {
    /// A save of the game is now in the list.
    Added(Entry),
    /// A save of the game could not be added. It is in memory, and tried again every few seconds;
    /// this is said once until one works.
    Failed(Error),
}

/// How long until an entry that could not be written is tried again.
const RETRY: Duration = Duration::from_secs(5);

enum Job {
    Found(Found),
    /// The emulation put a save aside there.
    Kept(PathBuf),
    /// Answered once everything before it was tried.
    Drain(Sender<()>),
}

thread_local! {
    /// Whether this thread is inside the app's own output or news: what a session would wait for
    /// is then waiting for it.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// What the game's thread leaves for the others.
#[derive(Default)]
struct Live {
    screens: Mutex<Vec<Picture>>,
    /// Goes up whenever the game moves on.
    moves: AtomicU64,
}

/// Stands between the game and the app's output.
struct Recorder<O> {
    output: Arc<Mutex<O>>,
    live: Arc<Live>,
    jobs: Sender<Job>,
}

impl<O> Recorder<O> {
    fn tell(&self, what: impl FnOnce(&mut O)) {
        INSIDE.set(true);
        what(&mut lock(&self.output));
        INSIDE.set(false);
    }
}

impl<O: Output> Output for Recorder<O> {
    fn frame(&mut self, screens: Vec<Picture>) {
        lock(&self.live.screens).clone_from(&screens);
        self.live.moves.fetch_add(1, Ordering::Release);
        self.tell(|output| output.frame(screens));
    }

    fn sound(&mut self, samples: &[i16], rate: f64) {
        self.live.moves.fetch_add(1, Ordering::Release);
        self.tell(|output| output.sound(samples, rate));
    }

    fn saved(&mut self, save: &[u8]) {
        let _ = self.jobs.send(Job::Found(Found {
            save: save.to_vec(),
            cause: Cause::Saved,
            time: SystemTime::now(),
            pictures: lock(&self.live.screens).clone(),
            new: true,
        }));
        self.tell(|output| output.saved(save));
    }

    fn kept(&mut self, path: &Path) {
        let _ = self.jobs.send(Job::Kept(path.to_owned()));
        self.tell(|output| output.kept(path));
    }

    fn save_failed(&mut self, error: &io::Error) {
        self.tell(|output| output.save_failed(error));
    }
}

/// The writer's thread. What is still `late` at its end was refused by the disk again and again: the
/// last two saves are in the game's own files, where they are adopted later, and those before are
/// lost.
fn write(
    timeline: &Timeline,
    emulator: &Emulator,
    jobs: &Receiver<Job>,
    mut late: VecDeque<Found>,
    mut news: impl FnMut(News),
) {
    INSIDE.set(true);
    let mut told = false;
    let mut ended = false;
    while !ended {
        let job = if late.is_empty() {
            jobs.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            jobs.recv_timeout(RETRY)
        };
        let mut drained = None;
        match job {
            Ok(Job::Found(found)) => late.push_back(found),
            Ok(Job::Kept(path)) => {
                // Unreadable, it stays there and is adopted later.
                if let Ok(save) = std::fs::read(path) {
                    late.push_back(Found {
                        save,
                        cause: Cause::Unfinished,
                        time: SystemTime::now(),
                        pictures: Vec::new(),
                        new: false,
                    });
                }
            }
            Ok(Job::Drain(reply)) => drained = Some(reply),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => ended = true,
        }
        while let Some(found) = late.front() {
            match timeline.add_found(found, Some(emulator)) {
                Ok(added) => {
                    late.pop_front();
                    told = false;
                    if let Some(entry) = added {
                        news(News::Added(entry));
                    }
                }
                Err(e) => {
                    if !told {
                        news(News::Failed(e));
                    }
                    told = true;
                    break;
                }
            }
        }
        if let Some(reply) = drained {
            let _ = reply.send(());
        }
    }
}

type Launch = Box<dyn Fn() -> Result<Player, cartouche_emu::Error> + Send + Sync>;

/// A running game that fills its timeline.
///
/// Except [`Session::input`] and [`Session::display`], everything here waits for the disk, and
/// going back to a save restarts the game: call it from a thread that may wait. From inside the
/// app's [`Output`] or news, everything is refused with [`cartouche_emu::Error::FromOutput`].
///
/// Dropping it is [`Session::leave`] without the answer.
pub struct Session {
    timeline: Timeline,
    /// `None` once it ended, or when it could not start again.
    player: RwLock<Option<Player>>,
    launch: Option<Launch>,
    emulator: Emulator,
    live: Arc<Live>,
    jobs: Option<Sender<Job>>,
    writer: Option<JoinHandle<()>>,
    paused: AtomicBool,
    /// One request at a time. Holds what [`Live::moves`] was when the present moment was last in
    /// the timeline: a game that did not move since has nothing more to keep.
    kept_at: Mutex<u64>,
    /// The last field: the timeline is free once all the rest is gone.
    _playing: Playing,
}

fn stopped() -> Error {
    Error::Game(cartouche_emu::Error::Stopped)
}

fn from_output() -> Error {
    Error::Game(cartouche_emu::Error::FromOutput)
}

impl Session {
    /// Starts the game: from its own save, or from the entry `from`. A snapshot never loads unless
    /// it is asked for here, so starting from the game's save is always possible.
    ///
    /// `news` is called from a thread of its own.
    pub fn start(
        timeline: &Timeline,
        place: Place,
        from: Option<&EntryId>,
        output: impl Output,
        news: impl FnMut(News) + Send + 'static,
    ) -> Result<Session, Error> {
        let playing = timeline.play()?;
        let content = from.map(|id| timeline.content(id)).transpose()?;
        // The game is about to write over its files: what has no entry yet gets one first.
        let (late, trouble) = timeline.adopt(None, &[]);
        if let Some(Content::Save(save)) = &content {
            if let Some(e) = trouble {
                return Err(e);
            }
            timeline.replace(save)?;
        }

        let live = Arc::new(Live::default());
        let output = Arc::new(Mutex::new(output));
        let (jobs, inbox) = mpsc::channel();
        let launch: Launch = {
            let (live, jobs) = (live.clone(), jobs.clone());
            let setup = Setup {
                game: place.game,
                save: timeline.save_path(),
                cores: place.cores,
                folder: place.folder,
            };
            Box::new(move || {
                let recorder = Recorder {
                    output: output.clone(),
                    live: live.clone(),
                    jobs: jobs.clone(),
                };
                Player::start(setup.clone(), recorder)
            })
        };
        let player = launch()?;
        let emulator = player.emulator().clone();
        let writer = {
            let (timeline, emulator) = (timeline.clone(), emulator.clone());
            std::thread::Builder::new()
                .name("timeline".into())
                .spawn(move || write(&timeline, &emulator, &inbox, late.into(), news))?
        };
        let mut session = Session {
            timeline: timeline.clone(),
            player: RwLock::new(Some(player)),
            launch: Some(launch),
            emulator,
            live,
            jobs: Some(jobs),
            writer: Some(writer),
            paused: AtomicBool::new(false),
            kept_at: Mutex::new(0),
            _playing: playing,
        };
        if let (Some(id), Some(Content::Snapshot(state))) = (from, content) {
            if let Err(e) = session.with_player(|player| player.load_state(state)) {
                // Nothing was played: there is no place to keep.
                let _ = session.end(false);
                return Err(e);
            }
            *lock(&session.kept_at) = session.live.moves.load(Ordering::Acquire);
            timeline.loaded(id);
        }
        Ok(session)
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// See [`Player::input`]. Never waits: while the game restarts there is nothing to press.
    pub fn input(&self, buttons: Buttons, stylus: Option<(u8, u8)>) {
        self.try_player(|player| player.input(buttons, stylus));
    }

    /// See [`Player::display`]. Never waits.
    pub fn display(&self, hz: f64, refreshed: Instant) {
        self.try_player(|player| player.display(hz, refreshed));
    }

    /// Stops time. What the game had saved is on the disk when this returns.
    pub fn pause(&self) -> Result<(), Error> {
        let _turn = self.turn()?;
        self.stop_time()
    }

    pub fn resume(&self) -> Result<(), Error> {
        let _turn = self.turn()?;
        self.paused.store(false, Ordering::Release);
        self.with_player(|player| {
            player.resume();
            Ok(())
        })
    }

    /// The program goes to the background, where it may be killed without a word: stops time, and
    /// keeps the present moment as leaving does.
    pub fn away(&self) -> Result<(), Error> {
        let mut turn = self.turn()?;
        let paused = self.stop_time();
        let kept = self.keep(&mut turn, Cause::Leaving);
        self.drain();
        self.timeline.thin();
        paused.and(kept.map(drop))
    }

    /// Keeps the present moment because the player asked. It is never thinned.
    pub fn snapshot(&self) -> Result<EntryId, Error> {
        let mut turn = self.turn()?;
        let moves = self.live.moves.load(Ordering::Acquire);
        let state = self.with_player(Player::state)?;
        let entry = self.write_snapshot(Cause::Asked, &state)?;
        *turn = moves;
        Ok(entry.id)
    }

    /// Restarts the console, once the present moment is kept. If it cannot be, nothing happens.
    pub fn reset(&self) -> Result<(), Error> {
        let mut turn = self.turn()?;
        self.keep(&mut turn, Cause::BeforeReset)?;
        self.with_player(Player::reset)?;
        self.timeline.thin();
        Ok(())
    }

    /// Goes back to an entry, once the present moment is kept. If anything fails, the game goes on
    /// from where it was, and the error says why.
    ///
    /// Going back to a snapshot leaves the game's save alone, until the game saves. Going back to
    /// a save restarts the game with it.
    pub fn go_back(&self, id: &EntryId) -> Result<(), Error> {
        let mut turn = self.turn()?;
        // Read before anything else changes.
        let content = self.timeline.content(id)?;
        let present = self.keep(&mut turn, Cause::BeforeGoingBack)?;
        match content {
            Content::Save(save) => self.restart(Some(&save), present)?,
            Content::Snapshot(state) => {
                if let Err(e) = self.with_player(|player| player.load_state(state)) {
                    // The emulator may have loaded half of it.
                    if matches!(e, Error::Game(cartouche_emu::Error::State)) {
                        let _ = self.with_player(|player| player.load_state(present));
                    }
                    return Err(e);
                }
                self.timeline.loaded(id);
            }
        }
        self.timeline.thin();
        Ok(())
    }

    /// Restarts the game from its own newest save, once the present moment is kept. To do it even
    /// when that fails, leave and start again.
    pub fn start_from_save(&self) -> Result<(), Error> {
        let mut turn = self.turn()?;
        let present = self.keep(&mut turn, Cause::BeforeGoingBack)?;
        self.restart(None, present)?;
        self.timeline.thin();
        Ok(())
    }

    /// Ends the game, once the present moment is kept. The game ends whatever happens; the error
    /// says what could not be kept.
    pub fn leave(mut self) -> Result<(), Error> {
        self.end(true)
    }

    fn turn(&self) -> Result<std::sync::MutexGuard<'_, u64>, Error> {
        if INSIDE.get() {
            return Err(from_output());
        }
        Ok(lock(&self.kept_at))
    }

    fn with_player<T>(
        &self,
        ask: impl FnOnce(&Player) -> Result<T, cartouche_emu::Error>,
    ) -> Result<T, Error> {
        let player = self.player.read().unwrap_or_else(PoisonError::into_inner);
        Ok(ask(player.as_ref().ok_or_else(stopped)?)?)
    }

    fn try_player(&self, tell: impl FnOnce(&Player)) {
        let player = match self.player.try_read() {
            Ok(player) => player,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        if let Some(player) = &*player {
            tell(player);
        }
    }

    fn stop_time(&self) -> Result<(), Error> {
        self.paused.store(true, Ordering::Release);
        self.with_player(Player::pause)
    }

    /// Waits until the writer has tried everything the game gave it.
    fn drain(&self) {
        if let Some(jobs) = &self.jobs {
            let (reply, done) = mpsc::channel();
            let _ = jobs.send(Job::Drain(reply));
            let _ = done.recv();
        }
    }

    fn write_snapshot(&self, cause: Cause, state: &State) -> Result<Entry, Error> {
        let pictures = lock(&self.live.screens).clone();
        let mut new = New::snapshot(cause, &self.emulator, state);
        new.pictures = &pictures;
        self.timeline.add(new)
    }

    /// Puts the present moment in the timeline, unless it is there already, and gives it.
    fn keep(&self, kept_at: &mut u64, cause: Cause) -> Result<State, Error> {
        // Before the state: should the game move in between, the moment is kept again next time.
        let moves = self.live.moves.load(Ordering::Acquire);
        let state = self.with_player(Player::state)?;
        if *kept_at != moves {
            self.write_snapshot(cause, &state)?;
            *kept_at = moves;
        }
        Ok(state)
    }

    /// Restarts the game from `save`, or from its newest one. If that cannot be, brings the game
    /// back to `present`.
    fn restart(&self, save: Option<&[u8]>, present: State) -> Result<(), Error> {
        if let Err(e) = self.with_player(Player::pause) {
            if !self.paused.load(Ordering::Acquire) {
                let _ = self.with_player(|player| {
                    player.resume();
                    Ok(())
                });
            }
            return Err(e);
        }
        let mut player = self.player.write().unwrap_or_else(PoisonError::into_inner);
        // The pause wrote all there was to write.
        let _ = player.take().ok_or_else(stopped)?.stop();
        self.drain();
        let replaced = match save {
            Some(save) => {
                let pictures = lock(&self.live.screens).clone();
                match self.timeline.adopt(Some(&self.emulator), &pictures) {
                    (_, Some(e)) => Err(e),
                    (_, None) => self.timeline.replace(save),
                }
            }
            None => Ok(()),
        };
        let launch = self.launch.as_ref().ok_or_else(stopped)?;
        let again = launch()?;
        if replaced.is_err() {
            let _ = again.load_state(present);
        }
        if self.paused.load(Ordering::Acquire) {
            // It has just started: there is nothing to write that could fail.
            let _ = again.pause();
        }
        *player = Some(again);
        replaced
    }

    fn end(&mut self, keep: bool) -> Result<(), Error> {
        let Some(jobs) = self.jobs.take() else {
            return Ok(());
        };
        // Dropped by the app's own output: nobody can be waited for from here.
        let inside = INSIDE.get();
        let kept = if keep && !inside {
            let mut kept_at = *lock(&self.kept_at);
            self.keep(&mut kept_at, Cause::Leaving).map(drop)
        } else {
            Ok(())
        };
        let player = self
            .player
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        let saved = match player.take() {
            Some(player) => player.stop().map_err(Error::from),
            None => Ok(()),
        };
        // The writer ends once nobody can give it work.
        drop(jobs);
        self.launch = None;
        let writer = self.writer.take();
        if inside {
            return Err(from_output());
        }
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        let pictures = lock(&self.live.screens).clone();
        let (_, trouble) = self.timeline.adopt(Some(&self.emulator), &pictures);
        self.timeline.thin();
        saved.and(trouble.map_or(Ok(()), Err)).and(kept)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.end(true);
    }
}
