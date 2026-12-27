//! The running game, behind a thread that waits in the interface's place: loading, pausing and
//! leaving write on the disk.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::Instant;

use cartouche_core::layout::Console;
use cartouche_emu::{Buttons, Player, Setup, System, identify};
use rune::Waker;

use super::output::{Computed, Screens, ToDevice};
use super::sound::Feed;

/// Where the program keeps what a game needs.
#[derive(Clone, Debug)]
pub struct Folders {
    /// The emulators. Empty on Android, which finds them by their name alone.
    pub cores: PathBuf,
    /// One folder per game in `games`, with its saves; the emulators' own files in `emulators`.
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
    /// Over, and why its save is not on the disk when it is not.
    Over(Option<String>),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Shared {
    step: Mutex<Step>,
    player: RwLock<Option<Player>>,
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
        feed: Feed,
        computed: Computed,
        waker: Waker,
    ) -> Game {
        let (orders, inbox) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let failed = Arc::new(Mutex::new(None));
        let output = ToDevice::new(screens, feed, computed, failed.clone());
        let theirs = shared.clone();
        let trouble = failed.clone();
        let thread = std::thread::Builder::new()
            .name("game keeper".into())
            .spawn(move || {
                let say = |step| {
                    *lock(&theirs.step) = step;
                    waker();
                };
                match start(file, folders, output) {
                    Ok((console, player)) => {
                        *theirs
                            .player
                            .write()
                            .unwrap_or_else(PoisonError::into_inner) = Some(player);
                        say(Step::Running(console));
                        let not_saved = |error| {
                            *lock(&trouble) = Some(error);
                            waker();
                        };
                        say(Step::Over(obey(&theirs, &inbox, not_saved)));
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
        self.tell(|player| player.input(buttons, stylus));
    }

    pub fn display(&self, hz: f64, refreshed: Instant) {
        self.tell(|player| player.display(hz, refreshed));
    }

    /// Never waits: while the game starts or ends there is nobody to tell.
    fn tell(&self, what: impl FnOnce(&Player)) {
        if let Ok(player) = self.shared.player.try_read()
            && let Some(player) = &*player
        {
            what(player);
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
    output: ToDevice,
) -> Result<(Console, Player), cartouche_emu::Error> {
    let (system, id) = identify(&file)?;
    let setup = Setup {
        game: file,
        save: folders.data.join("games").join(id).join("game.sav"),
        cores: folders.cores,
        folder: folders.data.join("emulators"),
    };
    let console = match system {
        System::Gba => Console::Gba,
        System::Ds => Console::Ds,
    };
    Ok((console, Player::start(setup, output)?))
}

/// Does what is asked until the game is left, and says why its last save is not on the disk.
fn obey(shared: &Shared, inbox: &Receiver<Order>, not_saved: impl Fn(String)) -> Option<String> {
    for order in inbox {
        let player = shared.player.read().unwrap_or_else(PoisonError::into_inner);
        let Some(player) = &*player else { break };
        match order {
            Order::Pause | Order::Away => {
                if let Err(error) = player.pause() {
                    not_saved(error.to_string());
                }
            }
            Order::Resume => player.resume(),
            Order::Leave => break,
        }
    }
    let mut player = shared
        .player
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    let player = player.take()?;
    player.stop().err().map(|error| error.to_string())
}
