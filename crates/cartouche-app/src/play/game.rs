//! The running game, behind a thread that waits in the interface's place: loading, pausing and
//! leaving write on the disk.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cartouche_core::layout::Console;
use cartouche_core::{Cause, EntryId, Error, Kind, Listed, News, Place, Session, Timeline};
use cartouche_emu::{Buttons, System, identify};
use rune::Waker;

use super::output::{Computed, Screens, ToDevice};
use super::sound::{Feed, Pipe};

/// Where the program keeps what a game needs.
#[derive(Clone, Debug)]
pub struct Folders {
    /// The emulators. Empty on Android, which finds them by their name alone.
    pub cores: PathBuf,
    /// One folder per game in `saves`, its timeline; the emulators' own files in `emulators`.
    pub data: PathBuf,
}

/// What to play, and from where.
pub struct Start {
    pub file: PathBuf,
    /// Its saves, when they are already open: a timeline opens once at a time.
    pub saves: Option<(Console, Timeline)>,
    /// The entry the player goes back to. `None`: where they left the game.
    pub from: Option<EntryId>,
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
            Order::Pause | Order::Resume | Order::Away | Order::Leave => None,
        }
    }
}

/// How it ended: the error is why nothing changed.
pub type Answer = (Asked, Result<(), String>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Starting,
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

#[derive(Default)]
struct Shared {
    step: Mutex<Step>,
    session: RwLock<Option<Session>>,
    /// While the game runs. The folder of the saves is free once this is gone too.
    timeline: Mutex<Option<Timeline>>,
    /// The timeline has entries that the game added by itself.
    added: Arc<AtomicBool>,
    answer: Mutex<Option<Answer>>,
    /// It did not start where it was left.
    elsewhere: AtomicBool,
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
                match start(what, folders, output, news) {
                    Ok((console, session, elsewhere)) => {
                        theirs.elsewhere.store(elsewhere, Ordering::Release);
                        *lock(&theirs.timeline) = Some(session.timeline().clone());
                        *theirs
                            .session
                            .write()
                            .unwrap_or_else(PoisonError::into_inner) = Some(session);
                        say(Step::Running(console));
                        let stopped = obey(&theirs, &inbox, not_saved, &waker);
                        *lock(&theirs.timeline) = None;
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

    /// Why a save could not be written, once.
    pub fn take_failure(&self) -> Option<String> {
        lock(&self.failed).take()
    }

    /// The end of what was asked last, once.
    pub fn take_answer(&self) -> Option<Answer> {
        lock(&self.shared.answer).take()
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

    fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            let _ = orders.send(order);
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        drop(self.orders.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// How long the folder of the saves is waited for: whatever read it last is letting it go.
const LETTING_GO: Duration = Duration::from_secs(3);

/// The saves of the game in `file`.
pub(crate) fn open_saves(file: &Path, folders: &Folders) -> Result<(Console, Timeline), Error> {
    let (system, id) = identify(file)?;
    let folder = folders.data.join("saves").join(id);
    let limit = Instant::now() + LETTING_GO;
    let timeline = loop {
        match Timeline::open(&folder, system) {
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

/// Says at the end whether the game was left somewhere it could not start from.
fn start(
    what: Start,
    folders: Folders,
    output: impl Fn() -> ToDevice,
    news: impl Fn(News) + Clone + Send + 'static,
) -> Result<(Console, Session, bool), Error> {
    let (console, timeline) = match what.saves {
        Some(saves) => saves,
        None => open_saves(&what.file, &folders)?,
    };
    let place = Place {
        game: what.file,
        cores: folders.cores,
        folder: folders.data.join("emulators"),
    };
    let start = |from: Option<&EntryId>| {
        Session::start(&timeline, place.clone(), from, output(), news.clone())
    };
    if let Some(chosen) = &what.from {
        // Anywhere else would not be what the player asked for.
        return Ok((console, start(Some(chosen))?, false));
    }
    // Another version of the emulator may refuse where the game was left: its save remains.
    let left = left(&timeline);
    if let Some(session) = left.as_ref().and_then(|id| start(Some(id)).ok()) {
        return Ok((console, session, false));
    }
    Ok((console, start(None)?, left.is_some()))
}

/// A save this much newer than where the game was left was made by leaving it.
const LEAVING: Duration = Duration::from_secs(10);

/// Where the player left the game, unless the game saved since: the program was then killed, and
/// its save is what is newest.
pub(crate) fn left(timeline: &Timeline) -> Option<EntryId> {
    let entries: Vec<_> = timeline
        .list()
        .into_iter()
        .filter_map(|listed| match listed {
            Listed::Entry(entry) => Some(entry),
            Listed::Unreadable { .. } => None,
        })
        .collect();
    let left = entries
        .iter()
        .find(|entry| entry.kind == Kind::Snapshot && entry.cause == Cause::Leaving)?;
    let save = timeline.current_save().ok()?;
    let save = entries
        .iter()
        .find(|entry| Some(&entry.id) == save.as_ref());
    let is_newer = save.is_some_and(|save| save.time > left.time + LEAVING);
    (!is_newer).then(|| left.id.clone())
}

/// Does what is asked until the game is left. Gives why when the game had to stop before.
fn obey(
    shared: &Shared,
    inbox: &Receiver<Order>,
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
            Order::Snapshot => session.snapshot().map(drop),
            Order::Reset => session.reset(),
            Order::GoBack(to) => session.go_back(to),
            Order::Leave => break,
        };
        if order == Order::Away {
            // Where the player is, or fewer of the old ones.
            shared.added.store(true, Ordering::Release);
            waker();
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
