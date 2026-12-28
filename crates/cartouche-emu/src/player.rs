use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::engine::{Beginning, Engine, Output, Setup};
use crate::libretro::{Buttons, Input};
use crate::pace::Display;
use crate::{Error, State};

/// How long the player may wait for a save to be finished.
const PATIENCE: Duration = Duration::from_secs(1);

type Reply<T> = Sender<Result<T, Error>>;

enum Command {
    Pause(Reply<()>),
    FinishSave(Reply<bool>),
    GiveWay(Reply<bool>),
    Resume,
    Reset(Reply<bool>),
    State(Reply<State>),
    LoadState(State, Reply<()>),
    Stop(Reply<()>),
}

/// What the player's hands and the screen say, read at each frame.
#[derive(Default)]
struct Outside {
    held: Input,
    /// Pressed since the last frame, even if released since: a tap shorter than a frame counts.
    tapped: Input,
    display: Option<Display>,
}

impl Outside {
    fn take_input(&mut self) -> Input {
        let tapped = std::mem::take(&mut self.tapped);
        Input {
            buttons: self.held.buttons | tapped.buttons,
            stylus: self.held.stylus.or(tapped.stylus),
        }
    }
}

/// What plays a game: a [`State`] only loads in the very one that made it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Emulator {
    pub name: String,
    pub version: String,
}

/// A running game. Its methods may be called from any thread; dropping it stops the game.
///
/// There is one at a time in the whole program (see the crate's documentation).
///
/// From inside its own [`Output`] every request is refused with [`Error::FromOutput`]: the thread
/// that would answer is the one that asks.
pub struct Player {
    commands: Sender<Command>,
    outside: Arc<Mutex<Outside>>,
    thread: Option<JoinHandle<()>>,
    emulator: Emulator,
}

fn lock(outside: &Mutex<Outside>) -> MutexGuard<'_, Outside> {
    outside.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Player {
    /// Loads the game with its newest save, and starts it. Returns once it runs, or why it cannot.
    pub fn start(setup: Setup, output: impl Output) -> Result<Player, Error> {
        Player::start_from(setup, Beginning::Newest, output)
    }

    /// The same, from elsewhere than its newest save. If it cannot, its save is as it was.
    pub fn start_from(
        setup: Setup,
        beginning: Beginning,
        output: impl Output,
    ) -> Result<Player, Error> {
        let (commands, inbox) = mpsc::channel();
        let (started, start) = mpsc::channel();
        let outside = Arc::new(Mutex::new(Outside::default()));
        let theirs = outside.clone();
        let thread = std::thread::Builder::new()
            .name("game".into())
            // The cores expect a program's main stack, larger than a thread's.
            .stack_size(16 << 20)
            .spawn(move || match Engine::load_from(setup, beginning, output) {
                Ok(engine) => {
                    let _ = started.send(Ok(engine.emulator()));
                    play(engine, &inbox, &theirs);
                }
                Err(e) => {
                    let _ = started.send(Err(e));
                }
            })
            .map_err(|e| Error::Core(e.to_string()))?;
        // Made before the answer is read: a refusal waits for the thread's end on its way out, and
        // the next game can start at once.
        let mut player = Player {
            commands,
            outside,
            thread: Some(thread),
            emulator: Emulator {
                name: String::new(),
                version: String::new(),
            },
        };
        player.emulator = start.recv().unwrap_or(Err(Error::Stopped))?;
        Ok(player)
    }

    /// What plays this game.
    pub fn emulator(&self) -> &Emulator {
        &self.emulator
    }

    /// What is held from now on: the buttons, and the stylus in pixels of the DS's bottom screen
    /// (256 by 192).
    pub fn input(&self, buttons: Buttons, stylus: Option<(u8, u8)>) {
        let mut outside = lock(&self.outside);
        outside.held = Input { buttons, stylus };
        outside.tapped.buttons |= buttons;
        outside.tapped.stylus = stylus.or(outside.tapped.stylus);
    }

    /// How often the screen refreshes and when it last did, to be told now and then: the game then
    /// follows it, with one new picture per refresh. Without it the game keeps its own speed.
    pub fn display(&self, hz: f64, refreshed: Instant) {
        lock(&self.outside).display = Some(Display { hz, refreshed });
    }

    /// Stops time. When this returns, what the game had saved is on the disk: the program may be
    /// killed. If the save could not be written the game is paused all the same.
    pub fn pause(&self) -> Result<(), Error> {
        self.ask(Command::Pause)
    }

    pub fn resume(&self) {
        let _ = self.commands.send(Command::Resume);
    }

    /// To be called on a paused game that the player leaves, for good or for another moment. A save
    /// made just before is not known to be whole yet: the game runs on until it is, for a second at
    /// most, without a picture nor a sound, then goes back to where it was. Returns at once, with
    /// `false`, when there is no such save.
    ///
    /// If the save is still not whole, it is finished when the game starts from the last state
    /// taken since the pause. After [`Error::State`] the game is further than where it was left: it
    /// must be started again from there.
    pub fn finish_save(&self) -> Result<bool, Error> {
        self.ask(Command::FinishSave)
    }

    /// Drops the state kept in case the program is killed in the middle of a save: whatever failed
    /// to be written may fit in its space. `false` when there was none.
    pub fn give_way(&self) -> Result<bool, Error> {
        self.ask(Command::GiveWay)
    }

    /// Restarts the console, as its power button does. The save stays.
    ///
    /// `false`, and nothing is done, when [`Player::finish_save`] finished a save the game has only
    /// a part of in memory: melonDS keeps that part over a reset, whatever it is given. The game must
    /// be started again to find the whole.
    pub fn reset(&self) -> Result<bool, Error> {
        self.ask(Command::Reset)
    }

    /// Takes the present moment. The game goes on.
    pub fn state(&self) -> Result<State, Error> {
        self.ask(Command::State)
    }

    /// Goes back to `state`; the present moment is lost unless [`Player::state`] was asked for it
    /// first. No save is lost: a state brings back the save memory of its time, so whatever
    /// the game has not finished saving, then the newest finished save once the game replaces it,
    /// are put aside ([`Output::kept`]).
    pub fn load_state(&self, state: State) -> Result<(), Error> {
        self.ask(|reply| Command::LoadState(state, reply))
    }

    /// Ends the game, and says whether its save is on the disk. Another game can start after.
    pub fn stop(mut self) -> Result<(), Error> {
        self.end()
    }

    fn end(&mut self) -> Result<(), Error> {
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        if thread.thread().id() == std::thread::current().id() {
            // Dropped by its own output: it cannot wait for itself. It stops once back in its loop.
            let _ = self.commands.send(Command::Stop(mpsc::channel().0));
            return Err(Error::FromOutput);
        }
        let answer = self.request(Command::Stop);
        let _ = thread.join();
        answer
    }

    fn ask<T>(&self, command: impl FnOnce(Reply<T>) -> Command) -> Result<T, Error> {
        let thread = self.thread.as_ref().map(|t| t.thread().id());
        if thread == Some(std::thread::current().id()) {
            return Err(Error::FromOutput);
        }
        self.request(command)
    }

    fn request<T>(&self, command: impl FnOnce(Reply<T>) -> Command) -> Result<T, Error> {
        let (reply, answer) = mpsc::channel();
        let _ = self.commands.send(command(reply));
        answer.recv().unwrap_or(Err(Error::Stopped))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

fn play<O: Output>(mut engine: Engine<O>, inbox: &Receiver<Command>, outside: &Mutex<Outside>) {
    let mut paused = false;
    loop {
        let command = if paused {
            inbox.recv().map_err(|_| TryRecvError::Disconnected)
        } else {
            inbox.try_recv()
        };
        let now = Instant::now();
        match command {
            Ok(Command::Pause(reply)) => {
                paused = true;
                let _ = reply.send(engine.flush(now));
            }
            Ok(Command::FinishSave(reply)) => {
                let _ = reply.send(engine.finish_save(now, || now.elapsed() < PATIENCE));
            }
            Ok(Command::GiveWay(reply)) => {
                let _ = reply.send(Ok(engine.give_way()));
            }
            Ok(Command::Resume) => {
                if paused {
                    // What was tapped during the pause was not meant for the game.
                    lock(outside).tapped = Input::default();
                    engine.resume();
                }
                paused = false;
            }
            Ok(Command::Reset(reply)) => {
                let _ = reply.send(engine.reset(now));
            }
            Ok(Command::State(reply)) => {
                let _ = reply.send(engine.state());
            }
            Ok(Command::LoadState(state, reply)) => {
                let _ = reply.send(engine.load_state(&state, now));
            }
            Ok(Command::Stop(reply)) => {
                let _ = reply.send(engine.flush(now));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                let _ = engine.flush(now);
                return;
            }
            Err(TryRecvError::Empty) => {
                let display = lock(outside).display;
                let wait = engine.step(now, display, || lock(outside).take_input());
                if let Some(wait) = wait {
                    // Not a wait on the inbox: on Windows only a sleep is precise enough.
                    std::thread::sleep(wait);
                }
            }
        }
    }
}
