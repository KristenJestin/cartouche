//! The running game, behind a thread that waits in the interface's place: loading, pausing and
//! leaving write on the disk.

use std::path::PathBuf;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Pause,
    Resume,
    /// The app left the screen: it may be killed without a word.
    Away,
    Leave,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Starting,
    Running(Console),
    /// Why it did not start.
    Failed(String),
    Over,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Shared {
    step: Mutex<Step>,
    session: RwLock<Option<Session>>,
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
        file: PathBuf,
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
        let thread = std::thread::Builder::new()
            .name("game keeper".into())
            .spawn(move || {
                let say = |step| {
                    *lock(&theirs.step) = step;
                    waker();
                };
                match start(file, folders, output, not_saved.clone()) {
                    Ok((console, session)) => {
                        *theirs
                            .session
                            .write()
                            .unwrap_or_else(PoisonError::into_inner) = Some(session);
                        say(Step::Running(console));
                        obey(&theirs, &inbox, not_saved);
                        say(Step::Over);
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

fn start(
    file: PathBuf,
    folders: Folders,
    output: impl Fn() -> ToDevice,
    not_saved: impl Fn(Error) + Clone + Send + 'static,
) -> Result<(Console, Session), Error> {
    let (system, id) = identify(&file)?;
    let timeline = Timeline::open(&folders.data.join("saves").join(id), system)?;
    let place = Place {
        game: file,
        cores: folders.cores,
        folder: folders.data.join("emulators"),
    };
    let console = match system {
        System::Gba => Console::Gba,
        System::Ds => Console::Ds,
    };
    let start = |from: Option<&EntryId>| {
        let not_saved = not_saved.clone();
        let news = move |news| {
            if let News::Failed(error) = news {
                not_saved(error);
            }
        };
        Session::start(&timeline, place.clone(), from, output(), news)
    };
    // Another version of the emulator may refuse where the game was left: its save remains.
    let left = left(&timeline).and_then(|id| start(Some(&id)).ok());
    Ok((console, left.map_or_else(|| start(None), Ok)?))
}

/// A save this much newer than where the game was left was made by leaving it.
const LEAVING: Duration = Duration::from_secs(10);

/// Where the player left the game, unless the game saved since: the program was then killed, and
/// its save is what is newest.
fn left(timeline: &Timeline) -> Option<EntryId> {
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

/// Does what is asked until the game is left.
fn obey(shared: &Shared, inbox: &Receiver<Order>, not_saved: impl Fn(Error)) {
    for order in inbox {
        let session = shared
            .session
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(session) = &*session else { break };
        let done = match order {
            Order::Pause => session.pause(),
            Order::Away => session.away(),
            Order::Resume => session.resume(),
            Order::Leave => break,
        };
        if let Err(error) = done {
            not_saved(error);
        }
    }
    let session = shared
        .session
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(Err(error)) = session.map(Session::leave) {
        not_saved(error);
    }
}
