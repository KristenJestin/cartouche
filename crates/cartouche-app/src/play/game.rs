//! The running game, behind a thread that waits in the interface's place: loading, pausing and
//! leaving write on the disk.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cartouche_core::layout::Console;
use cartouche_core::{
    Cause, Entry, EntryId, Error, Kind, Listed, MadeBy, News, Place, Session, Timeline,
};
use cartouche_emu::{Buttons, System, identify};
use cartouche_sync::Newer;
use rune::Waker;

use super::output::{Computed, Screens, ToDevice};
use super::sound::{Feed, Pipe};
use crate::sharing::Share;

/// Where the program keeps what a game needs.
#[derive(Clone, Debug)]
pub struct Folders {
    /// The emulators. Empty on Android, which finds them by their name alone.
    pub cores: PathBuf,
    /// One folder per game in `saves`, its timeline; the emulators' own files in `emulators`.
    pub data: PathBuf,
}

impl Folders {
    /// Where the saves of a game are, by its sha256.
    pub(crate) fn saves_of(&self, game: &str) -> PathBuf {
        self.saves().join(game)
    }

    /// One folder for each game.
    pub(crate) fn saves(&self) -> PathBuf {
        self.data.join("saves")
    }
}

/// What to play, and from where.
pub struct Start {
    pub file: PathBuf,
    /// Its saves, when they are already open: a timeline opens once at a time.
    pub saves: Option<(Console, Timeline)>,
    /// The entry the player goes back to. `None`: where they left the game.
    pub from: Option<EntryId>,
    /// How its saves are shared, when it is a game of the library.
    pub share: Option<Share>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Order {
    Pause,
    Resume,
    /// The app left the screen: it may be killed without a word.
    Away,
    Snapshot,
    Reset,
    GoBack(EntryId),
    /// Before the game starts: from the save of the server that is offered.
    Take,
    /// From what is here.
    Stay(Newer),
    /// Without waiting for the server any longer.
    Without,
    Leave,
}

/// What the player asked for, and is told the end of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Snapshot,
    Reset,
    GoBack,
}

impl Order {
    fn asked(&self) -> Option<Asked> {
        match self {
            Order::Snapshot => Some(Asked::Snapshot),
            Order::Reset => Some(Asked::Reset),
            Order::GoBack(_) => Some(Asked::GoBack),
            Order::Pause
            | Order::Resume
            | Order::Away
            | Order::Take
            | Order::Stay(_)
            | Order::Without
            | Order::Leave => None,
        }
    }
}

/// How it ended: the error is why nothing changed.
pub type Answer = (Asked, Result<(), String>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Starting,
    /// The game has no save of its own here: the one of the server is looked for, for a few seconds.
    Looking,
    /// The server has a newer save than this device: the game waits for the player's answer.
    Offering {
        newer: Newer,
        /// There is nothing else to play from.
        is_first: bool,
    },
    Running(Console),
    /// Why it did not start.
    Failed(String),
    /// Why it had to stop while it was played. Where the player was is in the list.
    Stopped(String),
    Over,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a start does, each after the one before: its file is known, its saves are open, it runs.
const STEPS: u8 = 3;

#[derive(Default)]
struct Shared {
    step: Mutex<Step>,
    /// How many of [`STEPS`] are done.
    done: AtomicU8,
    session: RwLock<Option<Session>>,
    /// While the game runs. The folder of the saves is free once this is gone too.
    timeline: Mutex<Option<Timeline>>,
    /// The timeline has entries that the game added by itself.
    added: Arc<AtomicBool>,
    answer: Mutex<Option<Answer>>,
    /// The snapshot the player asked for last.
    snapshot: Mutex<Option<EntryId>>,
    /// It did not start where it was left.
    elsewhere: AtomicBool,
    /// It goes on from the moment of its last picture.
    from_picture: AtomicBool,
}

/// Dropping it ends the game and waits for its save to be on the disk.
pub struct Game {
    orders: Option<Sender<Order>>,
    shared: Arc<Shared>,
    failed: Arc<Mutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
}

impl Game {
    pub fn start(
        what: Start,
        folders: Folders,
        screens: Screens,
        pipe: Pipe,
        computed: Computed,
        waker: Waker,
    ) -> Game {
        let (orders, inbox) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let failed = Arc::new(Mutex::new(None));
        let output = {
            let failed = failed.clone();
            move || {
                let feed = Feed::new(pipe.clone());
                ToDevice::new(screens.clone(), feed, computed.clone(), failed.clone())
            }
        };
        let theirs = shared.clone();
        let not_saved = {
            let (failed, waker) = (failed.clone(), waker.clone());
            move |error: Error| {
                *lock(&failed) = Some(error.to_string());
                waker();
            }
        };
        let news = {
            let (not_saved, added) = (not_saved.clone(), shared.added.clone());
            let waker = waker.clone();
            move |news| match news {
                News::Added(_) => {
                    added.store(true, Ordering::Release);
                    waker();
                }
                News::Failed(error) => not_saved(error),
            }
        };
        let thread = std::thread::Builder::new()
            .name("game keeper".into())
            .spawn(move || {
                let say = |step| {
                    *lock(&theirs.step) = step;
                    waker();
                };
                let is_done = |steps| {
                    theirs.done.store(steps, Ordering::Release);
                    waker();
                };
                let opened = match open(what, &folders, is_done) {
                    Ok(opened) => opened,
                    Err(error) => return say(Step::Failed(error.to_string())),
                };
                let Some((from, is_paused)) = opened.before(&inbox, say) else {
                    return say(Step::Over);
                };
                let news = {
                    let (share, lent) = (opened.share.clone(), opened.lent.clone());
                    move |what: News| {
                        if let (News::Added(entry), Some(share)) = (&what, &share)
                            && entry.cause == Cause::Saved
                        {
                            share.go(&lent);
                        }
                        news(what);
                    }
                };
                match start(&opened, from, folders, output, news) {
                    Ok(Started {
                        session,
                        chosen,
                        elsewhere,
                        from_picture,
                    }) => {
                        if is_paused && let Err(error) = session.pause() {
                            not_saved(error);
                        }
                        if let Some(share) = &opened.share {
                            if let Some(chosen) = &chosen {
                                share.played_from(&opened.lent, chosen);
                            }
                            share.look_again(&opened.lent);
                        }
                        theirs.elsewhere.store(elsewhere, Ordering::Release);
                        theirs.from_picture.store(from_picture, Ordering::Release);
                        *lock(&theirs.timeline) = Some(session.timeline().clone());
                        *theirs
                            .session
                            .write()
                            .unwrap_or_else(PoisonError::into_inner) = Some(session);
                        is_done(STEPS);
                        say(Step::Running(opened.lent.console));
                        let stopped = obey(&theirs, &inbox, &opened, not_saved, &waker);
                        *lock(&theirs.timeline) = None;
                        // What leaving kept, in the background of whatever comes next.
                        if let Some(share) = &opened.share {
                            share.go(&opened.lent);
                        }
                        say(stopped.map_or(Step::Over, Step::Stopped));
                    }
                    Err(error) => say(Step::Failed(error.to_string())),
                }
            });
        if let Err(error) = &thread {
            *lock(&shared.step) = Step::Failed(error.to_string());
        }
        Game {
            orders: Some(orders),
            shared,
            failed,
            thread: thread.ok(),
        }
    }

    pub fn step(&self) -> Step {
        lock(&self.shared.step).clone()
    }

    /// How much of the start is really done, from 0 to 1.
    pub fn started_part(&self) -> f32 {
        f32::from(self.shared.done.load(Ordering::Acquire)) / f32::from(STEPS)
    }

    /// Why a save could not be written, once.
    pub fn take_failure(&self) -> Option<String> {
        lock(&self.failed).take()
    }

    /// The end of what was asked last, once.
    pub fn take_answer(&self) -> Option<Answer> {
        lock(&self.shared.answer).take()
    }

    /// The snapshot the player asked for last, once it is there.
    pub fn last_snapshot(&self) -> Option<EntryId> {
        lock(&self.shared.snapshot).clone()
    }

    pub fn timeline(&self) -> Option<Timeline> {
        lock(&self.shared.timeline).clone()
    }

    /// Whether the game added entries since the last call.
    pub fn take_added(&self) -> bool {
        self.shared.added.swap(false, Ordering::AcqRel)
    }

    /// Whether the game started from its save because where it was left could not be opened, once.
    pub fn take_elsewhere(&self) -> bool {
        self.shared.elsewhere.swap(false, Ordering::AcqRel)
    }

    /// Whether the game, once it runs, went on from the moment its last picture shows.
    pub fn is_from_picture(&self) -> bool {
        self.shared.from_picture.load(Ordering::Acquire)
    }

    /// Ends the game and waits for its save to be on the disk. Nothing can be asked any more.
    pub fn end(&mut self) {
        drop(self.orders.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    pub fn input(&self, buttons: Buttons, stylus: Option<(u8, u8)>) {
        self.tell(|session| session.input(buttons, stylus));
    }

    pub fn display(&self, hz: f64, refreshed: Instant) {
        self.tell(|session| session.display(hz, refreshed));
    }

    /// Never waits: while the game starts or ends there is nobody to tell.
    fn tell(&self, what: impl FnOnce(&Session)) {
        if let Ok(session) = self.shared.session.try_read()
            && let Some(session) = &*session
        {
            what(session);
        }
    }

    pub fn pause(&self) {
        self.order(Order::Pause);
    }

    pub fn resume(&self) {
        self.order(Order::Resume);
    }

    pub fn away(&self) {
        self.order(Order::Away);
    }

    pub fn leave(&self) {
        self.order(Order::Leave);
    }

    pub fn snapshot(&self) {
        self.order(Order::Snapshot);
    }

    pub fn reset(&self) {
        self.order(Order::Reset);
    }

    pub fn go_back(&self, to: EntryId) {
        self.order(Order::GoBack(to));
    }

    pub fn take(&self) {
        self.order(Order::Take);
    }

    pub fn stay(&self, offered: Newer) {
        self.order(Order::Stay(offered));
    }

    pub fn without(&self) {
        self.order(Order::Without);
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            let _ = orders.send(order);
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        self.end();
    }
}

/// How long the folder of the saves is waited for: whatever read it last is letting it go.
const LETTING_GO: Duration = Duration::from_secs(3);

/// The saves that are open in this program, for whoever needs them too: a folder opens once at a
/// time, and a save may still be leaving when its game is opened again.
static LENT: Mutex<BTreeMap<PathBuf, (usize, Console, Timeline)>> = Mutex::new(BTreeMap::new());

/// Saves that others can have too, for as long as this lives.
pub struct Lent {
    folder: PathBuf,
    pub console: Console,
    pub timeline: Timeline,
}

impl Lent {
    /// The game's sha256.
    pub fn game(&self) -> &std::ffi::OsStr {
        self.folder.file_name().unwrap_or_default()
    }

    pub fn is_lent(folder: &Path) -> bool {
        lock(&LENT).contains_key(folder)
    }
}

pub(crate) fn lend(folder: PathBuf, console: Console, timeline: Timeline) -> Lent {
    let mut all = lock(&LENT);
    let known = all.entry(folder.clone());
    known.or_insert_with(|| (0, console, timeline.clone())).0 += 1;
    Lent {
        folder,
        console,
        timeline,
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        let mut all = lock(&LENT);
        if let Some((count, ..)) = all.get_mut(&self.folder) {
            *count -= 1;
            if *count == 0 {
                all.remove(&self.folder);
            }
        }
    }
}

/// The saves of the game in `file`.
pub(crate) fn open_saves(file: &Path, folders: &Folders) -> Result<(Console, Timeline), Error> {
    let (system, id) = identify(file)?;
    open_folder(&folders.saves_of(&id), system)
}

pub(crate) fn open_folder(folder: &Path, system: System) -> Result<(Console, Timeline), Error> {
    let limit = Instant::now() + LETTING_GO;
    let timeline = loop {
        if let Some((_, console, timeline)) = lock(&LENT).get(folder) {
            return Ok((*console, timeline.clone()));
        }
        match Timeline::open(folder, system) {
            Err(Error::InUse) if Instant::now() < limit => {
                std::thread::sleep(Duration::from_millis(20));
            }
            opened => break opened?,
        }
    };
    let console = match system {
        System::Gba => Console::Gba,
        System::Ds => Console::Ds,
    };
    Ok((console, timeline))
}

/// A game whose saves are open, and that does not run yet.
struct Opened {
    file: PathBuf,
    from: Option<EntryId>,
    share: Option<Share>,
    lent: Arc<Lent>,
}

fn open(what: Start, folders: &Folders, is_done: impl Fn(u8)) -> Result<Opened, Error> {
    let (console, timeline) = match what.saves {
        Some(saves) => saves,
        None => {
            let (system, id) = identify(&what.file)?;
            is_done(1);
            open_folder(&folders.saves_of(&id), system)?
        }
    };
    is_done(2);
    let folder = timeline.folder().to_owned();
    Ok(Opened {
        file: what.file,
        from: what.from,
        share: what.share,
        lent: Arc::new(lend(folder, console, timeline)),
    })
}

/// How long the server is waited for where the game has no save of its own.
const LOOKING: Duration = Duration::from_secs(5);
/// The same, once it is known that the server has a save, which is on its way.
const COMING: Duration = Duration::from_secs(if cfg!(test) { 10 } else { 20 });
/// A quick answer makes no screen flash by.
const AT_ONCE: Duration = Duration::from_millis(250);
/// How often it is looked at whether the server answered.
const GLANCE: Duration = Duration::from_millis(30);

impl Opened {
    /// What comes before the game: the saves of the server, when they are newer. Gives from where
    /// to start, and whether the game is to wait there. `None`: the player went away.
    fn before(
        &self,
        inbox: &Receiver<Order>,
        say: impl Fn(Step),
    ) -> Option<(Option<EntryId>, bool)> {
        let chosen = (self.from.clone(), false);
        let Some(share) = &self.share else {
            return Some(chosen);
        };
        share.look_again(&self.lent);
        let before = share.ended();
        let list = self.lent.timeline.list();
        let mut made_here = list.iter().filter_map(|listed| match listed {
            Listed::Entry(entry) if entry.from.is_none() => Some(entry),
            _ => None,
        });
        let is_first = made_here.clone().next().is_none();
        let is_game_save = |entry: &Entry| entry.cause.made_by() == MadeBy::Game;
        let may_wait = !made_here.any(is_game_save) && !share.is_answered(&self.lent);
        let is_shared = share.go(&self.lent);
        // The player chose where to go: what is newer is said once they are there.
        if self.from.is_some() {
            return Some(chosen);
        }
        let start = Instant::now();
        let (mut is_paused, mut is_said) = (false, false);
        let mut waits = is_shared && may_wait;
        let is_too_long = loop {
            // In this order: an offer comes before the end of the run that found it.
            let limit = if share.is_coming() { COMING } else { LOOKING };
            let is_too_long = waits && start.elapsed() >= limit;
            waits &= share.ended() == before && !is_too_long;
            if share.offer().is_some() || !waits {
                break is_too_long;
            }
            if !is_said && start.elapsed() >= AT_ONCE {
                is_said = true;
                say(Step::Looking);
            }
            match inbox.recv_timeout(GLANCE) {
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) | Ok(Order::Leave) => return None,
                Ok(Order::Without) => waits = false,
                Ok(order) => is_paused = waits_after(&order, is_paused),
            }
        };
        // The save may be here, and only wait for the moment that goes with it.
        let here = || is_too_long.then(|| share.here(&self.lent)).flatten();
        // It may have come with the player's own answer: they would not wait, and it is said later.
        let Some(newer) = share.offer().or_else(here) else {
            say(Step::Starting);
            return Some((None, is_paused));
        };
        say(Step::Offering {
            newer: newer.clone(),
            is_first,
        });
        loop {
            match inbox.recv() {
                Err(_) | Ok(Order::Leave) => return None,
                Ok(Order::Take) => {
                    say(Step::Starting);
                    return Some((newer.entry, is_paused));
                }
                Ok(Order::Stay(offered)) => {
                    share.stay(&self.lent, &offered);
                    say(Step::Starting);
                    return Some((None, is_paused));
                }
                Ok(order) => is_paused = waits_after(&order, is_paused),
            }
        }
    }
}

/// Whether the game, which does not run yet, is to wait once it does.
fn waits_after(order: &Order, before: bool) -> bool {
    match order {
        Order::Pause | Order::Away => true,
        Order::Resume => false,
        _ => before,
    }
}

struct Started {
    session: Session,
    /// What the player asked to start from, or the save that took its place.
    chosen: Option<EntryId>,
    /// It could not start from where the player wanted: it did from the save.
    elsewhere: bool,
    /// It goes on from the moment of its last picture, which the home shows.
    from_picture: bool,
}

fn start(
    opened: &Opened,
    chosen: Option<EntryId>,
    folders: Folders,
    output: impl Fn() -> ToDevice,
    news: impl Fn(News) + Clone + Send + 'static,
) -> Result<Started, Error> {
    let timeline = &opened.lent.timeline;
    let place = Place {
        game: opened.file.clone(),
        cores: folders.cores,
        folder: folders.data.join("emulators"),
    };
    let start = |from: Option<&EntryId>| {
        Session::start(timeline, place.clone(), from, output(), news.clone())
    };
    if let Some(chosen) = chosen {
        let error = match start(Some(&chosen)) {
            Ok(session) => {
                return Ok(Started {
                    session,
                    chosen: Some(chosen),
                    elsewhere: false,
                    from_picture: false,
                });
            }
            Err(error) => error,
        };
        // Anywhere else would not be what the player asked for. But a moment of the server that was
        // offered took the place of its save, which opens in any version of any emulator, or of
        // nothing when it has none.
        let is_chosen = |listed: &Listed| match listed {
            Listed::Entry(entry) => entry.id == chosen && entry.kind == Kind::Snapshot,
            Listed::Unreadable { .. } => false,
        };
        if opened.from.is_some() || !timeline.list().iter().any(is_chosen) {
            return Err(error);
        }
        let started = match timeline.save_with(&chosen) {
            Some(save) => Started {
                session: start(Some(&save))?,
                chosen: Some(save),
                elsewhere: true,
                from_picture: false,
            },
            None => Started {
                elsewhere: true,
                ..start_where_left(timeline, start)?
            },
        };
        // Not before: when nothing opens, it is not the moment's fault.
        if let Some(share) = &opened.share {
            share.does_not_open(&opened.lent, &chosen);
        }
        return Ok(started);
    }
    start_where_left(timeline, start)
}

fn start_where_left(
    timeline: &Timeline,
    start: impl Fn(Option<&EntryId>) -> Result<Session, Error>,
) -> Result<Started, Error> {
    // Another version of the emulator may refuse where the game was left: its save remains.
    let left = left(timeline);
    // Before the game adds to them.
    let from_picture = left
        .as_ref()
        .is_some_and(|id| is_last_picture(timeline, id));
    if let Some(session) = left.as_ref().and_then(|id| start(Some(id)).ok()) {
        return Ok(Started {
            session,
            chosen: None,
            elsewhere: false,
            from_picture,
        });
    }
    Ok(Started {
        session: start(None)?,
        chosen: None,
        elsewhere: left.is_some(),
        from_picture: false,
    })
}

/// Whether the last picture of the game is the one of this entry.
fn is_last_picture(timeline: &Timeline, id: &EntryId) -> bool {
    let last = cartouche_core::last_picture(timeline.folder())
        .ok()
        .flatten();
    let here = timeline.picture(id).unwrap_or_default().into_iter().next();
    last.is_some() && last == here
}

/// A save this much newer than where the game was left was made by leaving it.
const LEAVING: Duration = Duration::from_secs(10);

/// Where the player is in the game: where they left it, or what they chose after that, if the
/// program was killed before they left again. `None`: at the game's save, because it is what they
/// chose, or because the game saved since.
pub(crate) fn left(timeline: &Timeline) -> Option<EntryId> {
    let entries: Vec<_> = timeline
        .list()
        .into_iter()
        .filter_map(|listed| match listed {
            Listed::Entry(entry) => Some(entry),
            Listed::Unreadable { .. } => None,
        })
        .collect();
    // Where another device was left is not where this one was.
    let is_left = |entry: &&Entry| {
        entry.kind == Kind::Snapshot && entry.cause == Cause::Leaving && entry.from.is_none()
    };
    let left = entries.iter().find(is_left);
    if let Some(chosen) = timeline.last_chosen()
        && left.is_none_or(|left| left.order <= chosen.after)
        && let Some(entry) = entries.iter().find(|entry| entry.id == chosen.id)
    {
        // No date is asked: a save made elsewhere has that of another clock.
        let has_saved = entries.iter().any(|entry| {
            let is_ours = entry.from.is_none() && entry.cause.made_by() == MadeBy::Game;
            is_ours && entry.order > chosen.after
        });
        let is_there = entry.kind == Kind::Snapshot && !has_saved;
        return is_there.then(|| entry.id.clone());
    }
    let left = left?;
    let save = timeline.current_save().ok()?;
    let save = entries
        .iter()
        .find(|entry| Some(&entry.id) == save.as_ref());
    // One that was there before the game was left is not newer, whatever the clock it comes from.
    // Nor is one that came from elsewhere: the same bytes may come again at any time.
    let is_newer = save.is_some_and(|save| {
        save.from.is_none() && save.order > left.order && save.time > left.time + LEAVING
    });
    (!is_newer).then(|| left.id.clone())
}

/// Does what is asked until the game is left. Gives why when the game had to stop before.
fn obey(
    shared: &Shared,
    inbox: &Receiver<Order>,
    opened: &Opened,
    not_saved: impl Fn(Error),
    waker: &Waker,
) -> Option<String> {
    let mut stopped = None;
    for order in inbox {
        let session = shared
            .session
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(session) = &*session else { break };
        let done = match &order {
            Order::Pause => session.pause(),
            Order::Away => session.away(),
            Order::Resume => session.resume(),
            Order::Snapshot => session.snapshot().map(|id| {
                *lock(&shared.snapshot) = Some(id);
            }),
            Order::Reset => session.reset(),
            Order::GoBack(to) => {
                let done = session.go_back(to);
                if let Some(share) = &opened.share {
                    match &done {
                        Ok(()) => share.played_from(&opened.lent, to),
                        // The disk may do better another time.
                        Err(Error::Game(_)) => share.does_not_open(&opened.lent, to),
                        Err(_) => {}
                    }
                    share.look_again(&opened.lent);
                }
                done
            }
            Order::Stay(offered) => {
                if let Some(share) = &opened.share {
                    share.stay(&opened.lent, offered);
                }
                Ok(())
            }
            // Pressed as the game was starting: it did.
            Order::Take | Order::Without => Ok(()),
            Order::Leave => break,
        };
        if order == Order::Away {
            // Where the player is, or fewer of the old ones.
            shared.added.store(true, Ordering::Release);
            waker();
            // The program may be ended from now on.
            if let Some(share) = &opened.share {
                share.go(&opened.lent);
            }
        }
        match (done, order.asked()) {
            (Err(Error::Ended(why)), _) => {
                stopped = Some(why.to_string());
                break;
            }
            (done, Some(asked)) => {
                *lock(&shared.answer) = Some((asked, done.map_err(|error| error.to_string())));
                waker();
            }
            (Err(error), None) => not_saved(error),
            (Ok(()), None) => {}
        }
    }
    let session = shared
        .session
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    match session.map(Session::leave) {
        // It stopped before, once where the player was was kept.
        Some(Err(Error::Game(cartouche_emu::Error::Stopped))) if stopped.is_some() => {}
        Some(Err(error)) => not_saved(error),
        _ => {}
    }
    stopped
}
