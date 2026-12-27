//! The player's server, and how they sign in to it. The only file of the app that knows what this
//! server is: a RomM. The rest sees a `Source` of games, and an address to show.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use cartouche_library::{Error, Secret, Source, Vault};
use cartouche_romm::{Answer, Device, Romm, Server};
use rune::Waker;

/// A server the player is signed in to.
#[derive(Clone)]
pub(crate) struct Signed {
    pub source: Arc<dyn Source>,
    /// To be shown, or to sign in again.
    pub address: String,
    romm: Arc<Romm>,
}

impl Signed {
    fn new(romm: Romm) -> Self {
        let romm = Arc::new(romm);
        Signed {
            address: romm.address(),
            source: romm.clone(),
            romm,
        }
    }

    /// Names the player on their server, and is fit for a file. `None` until the server says who
    /// they are.
    pub(crate) fn account(&self) -> Option<String> {
        self.romm.account()
    }

    /// Another name of the same player, known at once.
    pub(crate) fn other_name(&self) -> String {
        self.romm.device_account()
    }

    /// Asks the server who the player is, when that is not known.
    pub(crate) fn ask_account(&self) -> Result<(), Error> {
        self.romm.ask_account()
    }

    pub(crate) fn keep_account(&self, vault: &Arc<dyn Vault>) -> Result<(), Error> {
        self.romm.keep_account(vault)
    }
}

/// The server of the last sign-in. It asks nothing of the network, but the vault may take its time.
pub(crate) fn open(vault: &Arc<dyn Vault>) -> Result<Option<Signed>, Error> {
    Ok(Romm::open(vault)?.map(Signed::new))
}

/// How far a sign-in is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Looking,
    /// The connection is not encrypted: it waits for [`Attempt::go_on`].
    NotPrivate,
    Code {
        code: String,
        /// Where the player confirms it.
        page: String,
        /// The server did not answer the last time it was asked. It will be asked again.
        silent: bool,
    },
    Denied,
    Expired,
    Failed(Error),
    /// [`Attempt::take`] has it.
    Accepted,
}

/// A sign-in that was accepted. Nothing of it is written anywhere yet.
pub(crate) struct Accepted {
    pub signed: Signed,
    pub secret: Secret,
}

/// One try to sign in, on a thread of its own. Dropping it forgets it, whatever the server answers
/// next: the vault still holds what it held.
pub(crate) struct Attempt(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    told: Condvar,
    waker: Waker,
}

struct State {
    step: Step,
    changed: bool,
    goes_on: bool,
    forgotten: bool,
    accepted: Option<Accepted>,
}

impl Attempt {
    pub(crate) fn start(typed: String, vault: Arc<dyn Vault>, waker: Waker) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                step: Step::Looking,
                changed: false,
                goes_on: false,
                forgotten: false,
                accepted: None,
            }),
            told: Condvar::new(),
            waker,
        });
        let own = shared.clone();
        thread::spawn(move || {
            let step = match own.sign_in(&typed, vault) {
                Ok(step) => step,
                Err(error) => Step::Failed(error),
            };
            own.say(step);
        });
        Attempt(shared)
    }

    pub(crate) fn step(&self) -> Step {
        self.0.state().step.clone()
    }

    /// Whether the step changed since the last call.
    pub(crate) fn take_changed(&self) -> bool {
        std::mem::take(&mut self.0.state().changed)
    }

    /// The player accepts a connection that is not encrypted.
    pub(crate) fn go_on(&self) {
        self.0.state().goes_on = true;
        self.0.told.notify_all();
    }

    pub(crate) fn take(&self) -> Option<Accepted> {
        self.0.state().accepted.take()
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.0.state().forgotten = true;
        self.0.told.notify_all();
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn say(&self, step: Step) {
        let mut state = self.state();
        if state.step != step {
            state.step = step;
            state.changed = true;
            drop(state);
            (self.waker)();
        }
    }

    /// Whether the player went on, and not away.
    fn is_let_on(&self) -> bool {
        let waits = |state: &mut State| !state.goes_on && !state.forgotten;
        let state = self.told.wait_while(self.state(), waits);
        !state.unwrap_or_else(PoisonError::into_inner).forgotten
    }

    /// Waits this long, and says whether the player is still there.
    fn waits(&self, time: Duration) -> bool {
        let there = |state: &mut State| !state.forgotten;
        let waited = self.told.wait_timeout_while(self.state(), time, there);
        !waited.unwrap_or_else(PoisonError::into_inner).0.forgotten
    }

    /// Returns the last step.
    fn sign_in(&self, typed: &str, vault: Arc<dyn Vault>) -> Result<Step, Error> {
        let server = Server::find(typed)?;
        if !server.is_encrypted() {
            self.say(Step::NotPrivate);
            if !self.is_let_on() {
                return Ok(Step::Expired);
            }
            self.say(Step::Looking);
        }
        let staged = Arc::new(Staged {
            before: vault,
            new: Mutex::new(None),
        });
        let system = match std::env::consts::OS {
            "android" => "Android",
            "macos" => "macOS",
            "windows" => "Windows",
            _ => "Linux",
        };
        let device = Device {
            name: &format!("Cartouche on {system}"),
            platform: system,
            version: env!("CARGO_PKG_VERSION"),
        };
        let mut sign_in = server.sign_in(&device, staged.clone())?;
        let code = |silent| Step::Code {
            code: sign_in.code().to_owned(),
            page: sign_in.page().to_owned(),
            silent,
        };
        let (asked, silent) = (code(false), code(true));
        self.say(asked.clone());
        // Until the server says how long to wait: what RomM asks for.
        let mut wait = Duration::from_secs(5);
        loop {
            match sign_in.check() {
                Ok(Answer::Waiting(time)) => {
                    wait = time;
                    self.say(asked.clone());
                }
                Ok(Answer::SignedIn(romm)) => {
                    let secret = staged.held().take().ok_or(Error::Vault)?;
                    self.state().accepted = Some(Accepted {
                        signed: Signed::new(*romm),
                        secret,
                    });
                    return Ok(Step::Accepted);
                }
                Ok(Answer::Denied) => return Ok(Step::Denied),
                Ok(Answer::Expired) => return Ok(Step::Expired),
                // A phone that sleeps, or goes from one network to another while the player is in
                // their browser: the code is still good.
                Err(Error::Offline | Error::Cut | Error::Unavailable) => self.say(silent.clone()),
                Err(error) => return Err(error),
            }
            if !self.waits(wait) {
                return Ok(Step::Expired);
            }
        }
    }
}

/// Holds the new secret until the app takes it: a player who left meanwhile did not sign in.
struct Staged {
    before: Arc<dyn Vault>,
    new: Mutex<Option<Secret>>,
}

impl Staged {
    fn held(&self) -> MutexGuard<'_, Option<Secret>> {
        self.new.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Vault for Staged {
    fn read(&self) -> Result<Option<Secret>, Error> {
        self.before.read()
    }

    fn write(&self, secret: &Secret) -> Result<(), Error> {
        *self.held() = Some(secret.clone());
        Ok(())
    }

    fn forget(&self) -> Result<(), Error> {
        *self.held() = None;
        Ok(())
    }
}
