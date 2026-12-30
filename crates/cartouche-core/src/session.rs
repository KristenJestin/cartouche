//! A game being played, and what it adds to its timeline.
//!
//! Three threads meet here. The game's own hands over its saves and goes on at once: it never waits
//! for an entry. A writer turns them into entries, one after another. The caller's does what was
//! asked, and waits until it is on the disk.

use std::cell::Cell;
use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use cartouche_emu::{Beginning, Buttons, Emulator, Output, Picture, Player, Setup, State};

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
    Added(Box<Entry>),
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

    fn spare(&mut self) -> Vec<u8> {
        lock(&self.output).spare()
    }

    fn computed(&mut self, took: Duration, drawn: bool) {
        self.tell(|output| output.computed(took, drawn));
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
                        news(News::Added(Box::new(entry)));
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

type Launch = Box<dyn Fn(Beginning) -> Result<Player, cartouche_emu::Error> + Send + Sync>;

/// Where the game restarts.
enum To<'a> {
    Newest,
    Save(&'a EntryId, Vec<u8>),
    /// Made elsewhere.
    Moment(&'a EntryId, State),
}

/// Where the game is, as the timeline knows it.
struct Present {
    /// What [`Live::moves`] was when the present moment was last in the timeline: a game that did
    /// not move since has nothing more to keep.
    kept_at: u64,
    /// The same, for its last entry that says the player left there. Another cause does not say it.
    /// `None` once the game is taken elsewhere.
    left_at: Option<u64>,
    /// Names what is played without going back, resetting, or starting from elsewhere. Written
    /// with each snapshot: the last one of a line is the only copy of where it led.
    line: String,
}

fn new_line() -> String {
    // Two of these never have the same keys.
    let part = || RandomState::new().hash_one(SystemTime::now());
    format!("{:016x}{:016x}", part(), part())
}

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
    /// One request at a time.
    present: Mutex<Present>,
    /// The last field: the timeline is free once all the rest is gone.
    _playing: Playing,
}

/// Everything the game's files hold must have an entry.
fn with_save(timeline: &Timeline, id: &EntryId, save: Vec<u8>) -> Beginning {
    let (timeline, id) = (timeline.clone(), id.clone());
    Beginning::Save(Box::new(move || {
        timeline.replace(&save)?;
        timeline.chose(&id);
        Ok(())
    }))
}

/// Starts the game from a snapshot. One made elsewhere may hold a newer save than the game's own files:
/// it is put in place first, and what was there comes back if the game does not start. Everything the
/// files hold must have an entry.
fn launch_moment(timeline: &Timeline, launch: &Launch, moment: Moved) -> Result<Player, Error> {
    let Moved { state, save } = moment;
    let Some(save) = save else {
        return Ok(launch(Beginning::Snapshot(state))?);
    };
    let before = timeline.game_save()?;
    timeline.replace(&save)?;
    launch(Beginning::Snapshot(state)).map_err(|e| {
        let _ = match before {
            Some(before) => timeline.replace(&before),
            None => timeline.remove_save(),
        };
        e.into()
    })
}

/// A snapshot to start from.
struct Moved {
    state: State,
    /// The save to put in place with it. `None`: that of the game's files stays.
    save: Option<Vec<u8>>,
}

impl Moved {
    fn new(timeline: &Timeline, id: &EntryId, state: State) -> Result<Moved, Error> {
        let save = if timeline.is_from_elsewhere(id) {
            let held = timeline.save_within(&state.data).map(|(_, save)| save);
            let there = timeline.game_save()?;
            held.filter(|held| there.as_ref() != Some(held))
        } else {
            None
        };
        Ok(Moved { state, save })
    }
}

fn pictures_of(timeline: &Timeline, id: &EntryId) -> Vec<Picture> {
    timeline.picture(id).unwrap_or_default()
}

fn stopped() -> Error {
    Error::Game(cartouche_emu::Error::Stopped)
}

fn from_output() -> Error {
    Error::Game(cartouche_emu::Error::FromOutput)
}

impl Session {
    /// Starts the game: from its own save, or from the entry `from`. A snapshot never loads unless
    /// it is asked for here, so starting from the game's save is always possible. If the game does
    /// not start, its save is as it was.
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
        let mut line = None;
        let mut moved = None;
        let mut beginning = Beginning::Newest;
        match from.zip(content) {
            None => {}
            Some((id, Content::Save(save))) => match trouble {
                Some(e) => return Err(e),
                None => beginning = with_save(timeline, id, save),
            },
            Some((id, Content::Snapshot(state))) => {
                line = timeline.line_after(id);
                let from = Moved::new(timeline, id, state)?;
                if let (Some(e), Some(_)) = (trouble, &from.save) {
                    return Err(e);
                }
                moved = Some(from);
            }
        }
        let loaded = from.filter(|_| moved.is_some());
        let is_left = loaded.is_some_and(|id| timeline.newest_left().as_ref() == Some(id));

        let live = Arc::new(Live::default());
        // What is seen until the first frame.
        *lock(&live.screens) = loaded.map_or_else(Vec::new, |id| pictures_of(timeline, id));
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
            Box::new(move |beginning| {
                let recorder = Recorder {
                    output: output.clone(),
                    live: live.clone(),
                    jobs: jobs.clone(),
                };
                Player::start_from(setup.clone(), beginning, recorder)
            })
        };
        let player = match moved {
            Some(moment) => launch_moment(timeline, &launch, moment)?,
            None => launch(beginning)?,
        };
        let emulator = player.emulator().clone();
        let writer = {
            let (timeline, emulator) = (timeline.clone(), emulator.clone());
            std::thread::Builder::new()
                .name("timeline".into())
                .spawn(move || write(&timeline, &emulator, &inbox, late.into(), news))?
        };
        if let Some(id) = loaded {
            timeline.loaded(id);
            timeline.chose(id);
        }
        Ok(Session {
            timeline: timeline.clone(),
            player: RwLock::new(Some(player)),
            launch: Some(launch),
            emulator,
            live,
            jobs: Some(jobs),
            writer: Some(writer),
            paused: AtomicBool::new(false),
            present: Mutex::new(Present {
                // Until the first frame, the game is at an entry.
                kept_at: 0,
                left_at: is_left.then_some(0),
                line: line.unwrap_or_else(new_line),
            }),
            _playing: playing,
        })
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
    /// keeps the present moment as leaving does. A save made just before is finished after that,
    /// which may take a second more; the game stays where the player left it.
    pub fn away(&self) -> Result<(), Error> {
        let mut turn = self.turn()?;
        let paused = self.stop_time();
        let left = self.leave_there(&mut turn);
        self.timeline.thin();
        left.and(paused)
    }

    /// Keeps the present moment of a paused game as the one the player left, then finishes a save
    /// made just before.
    fn leave_there(&self, present: &mut Present) -> Result<(), Error> {
        let before = present.left_at;
        let kept = self.keep(present, Cause::Leaving);
        let finished = self.finish_save();
        // Nothing else holds the moment then: whatever became of the save, the game stays.
        let state = kept?;
        if let Err(Error::Game(e @ cartouche_emu::Error::State)) = finished {
            return Err(self.cannot_be_brought_back(e));
        }
        // The moment was kept another time, maybe long ago, and its save has just been written.
        // The newest of the two says where the game starts: it is where the player is.
        let again = if present.left_at == before && !matches!(finished, Ok(false)) {
            self.write_snapshot(Cause::Leaving, &state, &present.line)
                .map(drop)
        } else {
            Ok(())
        };
        finished.map(drop).and(again)
    }

    /// Finishes a save the paused game made just before, once what was put aside until now has its
    /// entry. The entry of the save is written when this returns, unless the disk refused it.
    fn finish_save(&self) -> Result<bool, Error> {
        self.drain();
        let finished = self.with_player(Player::finish_save);
        self.drain();
        finished
    }

    /// The game is further than where the player left it, and cannot go back there. Another one can
    /// start from there: the moment is kept.
    fn cannot_be_brought_back(&self, why: cartouche_emu::Error) -> Error {
        let mut player = self.player.write().unwrap_or_else(PoisonError::into_inner);
        drop(player.take());
        Error::Ended(Box::new(why.into()))
    }

    /// Takes the player elsewhere with `go`, which is given the present moment. That moment is kept
    /// first, then a save made just before is finished, as when leaving: it may take a second. If the
    /// disk refuses either, the game stays where it is: it still has the save, and tries again.
    fn go_elsewhere(
        &self,
        present: &mut Present,
        cause: Cause,
        go: impl FnOnce(State) -> Result<(), Error>,
    ) -> Result<(), Error> {
        // All of it is about one moment, that of the press. What cannot be written now is said by
        // whatever would lose it.
        let _ = self.with_player(Player::pause);
        let done = self.keep(present, cause).and_then(|state| {
            match self.finish_save() {
                Err(Error::Game(e @ cartouche_emu::Error::State)) => {
                    // Where the player is, should this be the last that is written.
                    let _ = self.write_snapshot(Cause::Leaving, &state, &present.line);
                    return Err(self.cannot_be_brought_back(e));
                }
                Ok(false) => {}
                // The save is newer in the list than where the player was left. Should they stay
                // after all, leaving says it again.
                finished => {
                    present.left_at = None;
                    finished?;
                }
            }
            // A save that is still not whole is put aside as such.
            present.line = new_line();
            go(state)?;
            present.left_at = None;
            Ok(())
        });
        if !self.paused.load(Ordering::Acquire) {
            let _ = self.with_player(|player| {
                player.resume();
                Ok(())
            });
        }
        if done.is_ok() {
            self.timeline.thin();
        }
        done
    }

    /// Keeps the present moment because the player asked. It is never thinned.
    pub fn snapshot(&self) -> Result<EntryId, Error> {
        let mut turn = self.turn()?;
        let moves = self.live.moves.load(Ordering::Acquire);
        let state = self.with_player(Player::state)?;
        let entry = self.write_snapshot(Cause::Asked, &state, &turn.line)?;
        turn.kept_at = moves;
        Ok(entry.id)
    }

    /// Restarts the console, once the present moment is kept and a save made just before is
    /// finished, which may take a second. If the disk refuses either, the game goes on from where it
    /// was, and the error says why.
    pub fn reset(&self) -> Result<(), Error> {
        let mut turn = self.turn()?;
        self.go_elsewhere(&mut turn, Cause::BeforeReset, |present| {
            if !self.with_player(Player::reset)? {
                return self.restart(To::Newest, present);
            }
            lock(&self.live.screens).clear();
            Ok(())
        })
    }

    /// Goes back to an entry, once the present moment is kept and a save made just before is
    /// finished, which may take a second. If anything fails, the game goes on from where it was, and
    /// the error says why. Only when the game cannot even start again from where it was does it end:
    /// [`Error::Ended`].
    ///
    /// Going back to a snapshot leaves the game's save alone, until the game saves. Going back to
    /// a save restarts the game with it, and so does going to a snapshot made elsewhere that holds
    /// another save than the game's.
    pub fn go_back(&self, id: &EntryId) -> Result<(), Error> {
        let mut turn = self.turn()?;
        // Read before anything else changes.
        let content = self.timeline.content(id)?;
        self.go_elsewhere(&mut turn, Cause::BeforeGoingBack, |present| {
            match content {
                Content::Save(save) => self.restart(To::Save(id, save), present)?,
                Content::Snapshot(state) if self.brings_a_save(id, &state)? => {
                    self.restart(To::Moment(id, state), present)?;
                    *lock(&self.live.screens) = pictures_of(&self.timeline, id);
                    self.timeline.loaded(id);
                    self.drain();
                    self.timeline.chose(id);
                }
                Content::Snapshot(state) => {
                    if let Err(e) = self.with_player(|player| player.load_state(state)) {
                        // The emulator may have loaded half of it.
                        if matches!(e, Error::Game(cartouche_emu::Error::State)) {
                            let _ = self.with_player(|player| player.load_state(present));
                        }
                        return Err(e);
                    }
                    *lock(&self.live.screens) = pictures_of(&self.timeline, id);
                    self.timeline.loaded(id);
                    // What was put aside is of before the choice: an entry after it would be a save the
                    // game made since.
                    self.drain();
                    self.timeline.chose(id);
                }
            }
            Ok(())
        })
    }

    /// Restarts the game from its own newest save, once the present moment is kept and a save made
    /// just before is finished. If anything fails, as [`Session::go_back`]; leaving and starting
    /// again is then always possible.
    pub fn start_from_save(&self) -> Result<(), Error> {
        let mut turn = self.turn()?;
        self.go_elsewhere(&mut turn, Cause::BeforeGoingBack, |present| {
            self.restart(To::Newest, present)
        })
    }

    /// Ends the game, once the present moment is kept and a save made just before is finished, which
    /// may take a second. The game ends whatever happens; the error says what could not be kept.
    pub fn leave(mut self) -> Result<(), Error> {
        self.end()
    }

    fn turn(&self) -> Result<MutexGuard<'_, Present>, Error> {
        if INSIDE.get() {
            return Err(from_output());
        }
        Ok(lock(&self.present))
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

    fn write_snapshot(&self, cause: Cause, state: &State, line: &str) -> Result<Entry, Error> {
        let pictures = lock(&self.live.screens).clone();
        let mut new = New::snapshot(cause, &self.emulator, state, line);
        new.pictures = &pictures;
        self.timeline.add(new)
    }

    /// Puts the present moment in the timeline, unless it is there already, and gives it. For
    /// [`Cause::Leaving`], unless it is there as such: that is how one knows where the player is.
    fn keep(&self, present: &mut Present, cause: Cause) -> Result<State, Error> {
        // Before the state: should the game move in between, the moment is kept again next time.
        let moves = self.live.moves.load(Ordering::Acquire);
        let mut state = self.with_player(Player::state)?;
        let is_leaving = cause == Cause::Leaving;
        let is_there = if is_leaving {
            present.left_at == Some(moves)
        } else {
            present.kept_at == moves
        };
        if !is_there {
            if let Err(e) = self.write_snapshot(cause, &state, &present.line) {
                // As for a save: the state kept for a kill may take just the space that is missing.
                if !matches!(self.with_player(Player::give_way), Ok(true)) {
                    return Err(e);
                }
                // Taken again: that also writes the note beside the save, which may not have fitted
                // either, and without which a start from here does not finish the save.
                state = self.with_player(Player::state)?;
                self.write_snapshot(cause, &state, &present.line)?;
            }
            present.kept_at = moves;
            if is_leaving {
                present.left_at = Some(moves);
            }
        }
        Ok(state)
    }

    /// Whether going to this snapshot, made elsewhere, changes the save the game starts from.
    fn brings_a_save(&self, id: &EntryId, state: &State) -> Result<bool, Error> {
        if !self.timeline.is_from_elsewhere(id) {
            return Ok(false);
        }
        self.drain();
        Ok(Moved::new(&self.timeline, id, state.clone())?
            .save
            .is_some())
    }

    /// Restarts the game, which is paused, from there. If that cannot be, brings the game back to
    /// `present`.
    fn restart(&self, to: To, present: State) -> Result<(), Error> {
        // Whatever was saved gets its entry while the game only waits: without space for it, the
        // game just goes on.
        let ready = self.with_player(Player::pause).and_then(|()| {
            self.drain();
            let pictures = lock(&self.live.screens).clone();
            let (_, trouble) = self.timeline.adopt(Some(&self.emulator), &pictures);
            trouble.map_or(Ok(()), Err)
        });
        ready?;
        let launch = self.launch.as_ref().ok_or_else(stopped)?;
        let mut player = self.player.write().unwrap_or_else(PoisonError::into_inner);
        // The pause wrote all there was to write.
        let _ = player.take().ok_or_else(stopped)?.stop();
        // They are of the moment that is left.
        let screens = std::mem::take(&mut *lock(&self.live.screens));
        let started = match to {
            To::Newest => launch(Beginning::Newest).map_err(Error::from),
            To::Save(id, save) => launch(with_save(&self.timeline, id, save)).map_err(Error::from),
            To::Moment(id, state) => Moved::new(&self.timeline, id, state)
                .and_then(|moment| launch_moment(&self.timeline, launch, moment)),
        };
        let (again, done) = match started {
            Ok(again) => (again, Ok(())),
            Err(e) => {
                *lock(&self.live.screens) = screens;
                match launch(Beginning::Snapshot(present.clone())) {
                    Ok(again) => (again, Err(e)),
                    Err(_) => {
                        // Nobody can ask the game any more. Should this fail, the moment is still
                        // in the list, as what was kept before.
                        let _ = self.write_snapshot(Cause::Leaving, &present, &new_line());
                        return Err(Error::Ended(Box::new(e)));
                    }
                }
            }
        };
        if self.paused.load(Ordering::Acquire) {
            // It has just started: there is nothing to write that could fail.
            let _ = again.pause();
        }
        *player = Some(again);
        done
    }

    fn end(&mut self) -> Result<(), Error> {
        if self.jobs.is_none() {
            return Ok(());
        }
        // Dropped by the app's own output: nobody can be waited for from here.
        let inside = INSIDE.get();
        let kept = if !inside {
            // Silent from now on. What cannot be written is said when the game stops.
            let _ = self.stop_time();
            match self.leave_there(&mut lock(&self.present)) {
                // It was to end.
                Err(Error::Ended(_)) => Ok(()),
                left => left,
            }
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
        self.jobs = None;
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
        let _ = self.end();
    }
}
