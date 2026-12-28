//! The updates of the app: it looks for a newer version by itself, says so, and installs it when the
//! player asks. Everything here but the installation itself (`Installer`) is common to the systems.
//!
//! It writes in two places of its own, `Place`, and never where the games and the saves are.

mod releases;
mod version;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::Waker;
use serde::{Deserialize, Serialize};

pub use releases::Release;
pub use version::Version;

/// GitHub's list of releases, the newest first.
pub const RELEASES: &str =
    "https://api.github.com/repos/KristenJestin/cartouche/releases?per_page=50";

/// Between two looks, however often the app is opened.
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// How often an app left open, or without network, wonders whether it is time to look.
const WONDER_EVERY: Duration = Duration::from_secs(15 * 60);

/// A version's page, for the player to read or to download from.
const PAGE: &str = "https://github.com/KristenJestin/cartouche/releases/tag";

/// How a newer version gets in the place of this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The system takes the file, asks the player when it has to, and stops the app.
    System,
    /// The app puts it in its own place, and only has to be started again.
    Itself,
    /// The app may not touch its own files: it leads to the version's page.
    Page,
}

/// What differs from a system to another. What is not said is Android's.
pub trait Installer: Send + Sync {
    /// `Way::System`: has the system install what `prepare` gave it. From then on it may stop the
    /// app at any time, without a word; `Updates::not_installed` follows if it does not install.
    /// `Way::Itself`: puts in place what `prepare` made. No game runs, and none starts before it
    /// returns. When it fails, the version that runs is still whole in its place.
    fn install(&self, file: &Path) -> Result<(), String>;

    /// The player just pressed the button: what the system wants to ask them is asked now.
    fn wanted(&self) {}

    fn way(&self) -> Way {
        Way::System
    }

    /// The end of the name of its file in a release, after `cartouche-<version>`.
    fn suffix(&self) -> &str {
        ".apk"
    }

    /// All that can be done before `install` without touching the version that runs. It may be
    /// asked again for the same file.
    fn prepare(&self, _file: &Path) -> Result<(), String> {
        Ok(())
    }

    /// Once this app has ended, starts the version that was put in its place.
    fn restart(&self) {}

    /// Where the emulators of the version that runs are now, if its files were moved.
    fn emulators(&self) -> Option<PathBuf> {
        None
    }
}

/// Where the updates keep what they need.
pub struct Place {
    /// The file that remembers the switch, the last look and what it found.
    pub memory: PathBuf,
    /// The folder of the file downloaded, emptied when it is no longer of use.
    pub download: PathBuf,
}

/// What the player is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    UpToDate,
    Offered(Version),
    /// With its percentage.
    Downloading(Version, u8),
    /// The system has it, or is about to: it asks the player.
    Installing(Version),
    /// In its place: the next start is this version.
    Ready(Version),
    Failed(Version),
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// The "Get the betas" switch, once the player touched it.
    betas: Option<bool>,
    /// The last look that had an answer, in seconds since 1970.
    looked: u64,
    offer: Option<Release>,
}

struct State {
    memory: Memory,
    step: Step,
    playing: bool,
    /// The file is there, and waits for the end of the game.
    ready: bool,
    /// The system installs, and stops the app when it wants.
    handed: bool,
    changed: bool,
    waker: Option<Waker>,
}

struct Shared {
    installed: Version,
    releases: String,
    place: Place,
    installer: Box<dyn Installer>,
    agent: ureq::Agent,
    state: Mutex<State>,
}

/// The updates of the running app. A clone is another handle on the same ones.
#[derive(Clone)]
pub struct Updates(Arc<Shared>);

impl Updates {
    /// Reads what was remembered; `start` begins to look.
    pub fn new(
        installed: Version,
        releases: impl Into<String>,
        place: Place,
        installer: impl Installer + 'static,
    ) -> Self {
        let mut memory: Memory = fs::read(&place.memory)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        // The version offered last time may be the one that runs now.
        memory.offer = memory.offer.filter(|offer| offer.version > installed);
        if memory.offer.is_none() {
            let _ = fs::remove_dir_all(&place.download);
        }
        let releases = releases.into();
        let updates = Self(Arc::new(Shared {
            installed,
            place,
            installer: Box::new(installer),
            agent: releases::agent(&releases),
            releases,
            state: Mutex::new(State {
                memory,
                step: Step::UpToDate,
                playing: false,
                ready: false,
                handed: false,
                changed: false,
                waker: None,
            }),
        }));
        updates.offer(&mut updates.state());
        updates
    }

    /// Looks now if it is time to, then for as long as the app runs.
    pub fn start(&self) {
        let updates = self.clone();
        thread::spawn(move || {
            loop {
                if updates.is_due() {
                    updates.look();
                }
                thread::sleep(WONDER_EVERY);
            }
        });
    }

    /// What wakes the interface when something changes.
    pub fn set_waker(&self, waker: Waker) {
        self.state().waker = Some(waker);
    }

    /// Whether something changed since the last call.
    pub fn take_changed(&self) -> bool {
        std::mem::take(&mut self.state().changed)
    }

    /// What to show, nothing while a game is played: an update waits for its end.
    pub fn step(&self) -> Step {
        let state = self.state();
        if state.playing {
            Step::UpToDate
        } else {
            state.step.clone()
        }
    }

    /// Says that a game starts or ends. Returns whether it may: none starts once the system
    /// installs, for the app is then stopped without a word.
    pub fn set_playing(&self, playing: bool) -> bool {
        let ready = {
            let mut state = self.state();
            if playing && state.handed {
                return false;
            }
            state.playing = playing;
            self.tell(&mut state);
            !playing && std::mem::take(&mut state.ready)
        };
        if ready {
            let updates = self.clone();
            thread::spawn(move || updates.hand_over());
        }
        true
    }

    pub fn betas(&self) -> bool {
        self.wants_betas(&self.state().memory)
    }

    pub fn set_betas(&self, betas: bool) {
        {
            let mut state = self.state();
            state.memory.betas = Some(betas);
            state.memory.offer = None;
            // What is already on its way goes on: the player asked for it.
            if !is_under_way(&state.step) {
                self.offer(&mut state);
            }
            self.remember(&state.memory);
            self.tell(&mut state);
        }
        let updates = self.clone();
        thread::spawn(move || updates.look());
    }

    /// How the version offered would get in.
    pub fn way(&self) -> Way {
        self.0.installer.way()
    }

    /// Where the emulators of the version that runs are now, if an update moved them.
    pub fn emulators(&self) -> Option<PathBuf> {
        self.0.installer.emulators()
    }

    /// The page of a version.
    pub fn page(version: Version) -> String {
        format!("{PAGE}/v{version}")
    }

    /// Whether the app has to quit now, to start again as the version put in its place.
    pub fn restart(&self) -> bool {
        let is_ready = matches!(self.step(), Step::Ready(_));
        if is_ready {
            self.0.installer.restart();
        }
        is_ready
    }

    /// The player wants the version offered: downloads it, then installs it.
    pub fn install(&self) {
        if self.way() == Way::Page {
            return;
        }
        let release = {
            let mut state = self.state();
            if !matches!(state.step, Step::Offered(_) | Step::Failed(_)) {
                return;
            }
            let Some(release) = state.memory.offer.clone() else {
                return;
            };
            state.step = Step::Downloading(release.version, 0);
            self.tell(&mut state);
            release
        };
        self.0.installer.wanted();
        let updates = self.clone();
        thread::spawn(move || {
            if let Err(error) = updates.fetch(&release) {
                eprintln!("the update could not be downloaded: {error}");
                updates.set_step(Step::Failed(release.version));
                return;
            }
            {
                let mut state = updates.state();
                state.step = Step::Installing(release.version);
                state.ready = state.playing;
                updates.tell(&mut state);
                if state.playing {
                    return;
                }
            }
            updates.hand_over();
        });
    }

    /// The system did not install the version handed to it: the player refused, or it failed.
    pub fn not_installed(&self, failed: bool) {
        let mut state = self.state();
        state.handed = false;
        let Step::Installing(version) = state.step else {
            return;
        };
        self.offer(&mut state);
        if failed && state.step != Step::UpToDate {
            state.step = Step::Failed(version);
        }
        self.tell(&mut state);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wants_betas(&self, memory: &Memory) -> bool {
        // Who installed a beta gets the next ones until they say otherwise.
        memory.betas.unwrap_or(self.0.installed.is_beta())
    }

    fn is_due(&self) -> bool {
        let (now, looked) = (now(), self.state().memory.looked);
        // A clock set back must not stop the looks.
        now < looked || now - looked >= CHECK_EVERY.as_secs()
    }

    /// Asks GitHub for its releases. Without an answer nothing is said, and it is asked again later.
    fn look(&self) {
        let betas = self.betas();
        let shared = &self.0;
        let found = releases::list(&shared.agent, &shared.releases).and_then(|list| {
            releases::newest(shared.installed, betas, shared.installer.suffix(), &list)
        });
        let Ok(found) = found else {
            return;
        };
        let mut state = self.state();
        // The switch moved meanwhile, and its own look is on its way.
        if self.wants_betas(&state.memory) != betas {
            return;
        }
        state.memory.looked = now();
        state.memory.offer = found;
        if !is_under_way(&state.step) {
            self.offer(&mut state);
            self.tell(&mut state);
        }
        self.remember(&state.memory);
    }

    fn offer(&self, state: &mut State) {
        state.step = match &state.memory.offer {
            Some(release) => Step::Offered(release.version),
            None => Step::UpToDate,
        };
    }

    fn file(&self) -> PathBuf {
        let name = format!("cartouche{}", self.0.installer.suffix());
        self.0.place.download.join(name)
    }

    fn fetch(&self, release: &Release) -> Result<(), String> {
        let file = self.file();
        // Downloaded already, when the player had refused at the last moment.
        if releases::is_whole(release, &file) {
            return Ok(());
        }
        fs::create_dir_all(&self.0.place.download).map_err(|error| error.to_string())?;
        let mut shown = 0;
        releases::download(&self.0.agent, release, &file, |percent| {
            if percent != shown {
                shown = percent;
                self.set_step(Step::Downloading(release.version, percent));
            }
        })?;
        // Another copy of the app may have written there at the same time.
        if releases::is_whole(release, &file) {
            Ok(())
        } else {
            Err("the file changed once it was here".to_owned())
        }
    }

    fn hand_over(&self) {
        if let Err(error) = self.put_in_place() {
            eprintln!("the update could not be installed: {error}");
            self.not_installed(true);
        }
    }

    fn put_in_place(&self) -> Result<(), String> {
        self.0.installer.prepare(&self.file())?;
        // Held to the end: a game that starts waits, and finds its emulator where it then is.
        let mut state = self.state();
        if state.playing {
            state.ready = true;
            return Ok(());
        }
        let Step::Installing(version) = state.step else {
            return Ok(());
        };
        self.0.installer.install(&self.file())?;
        if self.way() == Way::System {
            state.handed = true;
            return Ok(());
        }
        state.step = Step::Ready(version);
        self.tell(&mut state);
        drop(state);
        let _ = fs::remove_dir_all(&self.0.place.download);
        Ok(())
    }

    fn set_step(&self, step: Step) {
        let mut state = self.state();
        state.step = step;
        self.tell(&mut state);
    }

    fn tell(&self, state: &mut State) {
        state.changed = true;
        if let Some(waker) = &state.waker {
            waker();
        }
    }

    /// Lost at worst, which costs one more look: a failure here is not worth a word.
    fn remember(&self, memory: &Memory) {
        let file = &self.0.place.memory;
        let part = file.with_extension("part");
        let _ = file.parent().map(fs::create_dir_all);
        if let Ok(bytes) = serde_json::to_vec(memory)
            && fs::write(&part, bytes).is_ok()
        {
            let _ = fs::rename(&part, file);
        }
    }
}

/// The player asked for it: neither a look nor the switch takes it back.
fn is_under_way(step: &Step) -> bool {
    matches!(
        step,
        Step::Downloading(..) | Step::Installing(_) | Step::Ready(_)
    )
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}
