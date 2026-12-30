//! The updates of the app: it looks for a newer version by itself, says so, and installs it when the
//! player asks. Everything here but the installation itself (`Installer`) is common to the systems.
//!
//! It writes in two places of its own, `Place`, and never where the games and the saves are.

mod releases;
#[cfg(test)]
mod tests;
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

// GitHub gives an address 60 requests an hour: these stay well below.
/// An app opened, or come back to, does not look this soon after an answer.
const LOOK_AGAIN: Duration = Duration::from_secs(5 * 60);
/// Left open, it looks this often.
const LOOK_EVERY: Duration = Duration::from_secs(30 * 60);
/// Left open without an answer, it does not ask again sooner.
const RETRY_AFTER: Duration = Duration::from_secs(15 * 60);
/// How often an app left open wonders whether it is time to look.
const WONDER_EVERY: Duration = Duration::from_secs(60);

/// How often an app opened during an installation asks whether it goes on.
const FOLLOW_EVERY: Duration = Duration::from_millis(500);
/// Longer than an installation takes. One that never ends does not keep the player from their games
/// for ever: at worst the game that then starts is cut.
const FREED_AFTER: Duration = Duration::from_secs(2 * 60);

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

    /// Whether the system still installs what an earlier launch of the app gave it, and may stop
    /// this one too. Asked at launch, then until it no longer does.
    fn is_installing(&self) -> bool {
        false
    }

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

/// What came of a look the player asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Looking,
    Latest,
    Found(Version),
    Unanswered,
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
    /// How many files of other apps are being written: see `hold`.
    held: usize,
    /// The file is there, and waits for the end of the game, or of what is written.
    ready: bool,
    /// The system installs, and stops the app when it wants.
    handed: bool,
    changed: bool,
    /// `None` when the player asked nothing: an automatic look says nothing.
    check: Option<Check>,
    /// A request is on its way.
    looking: bool,
    /// The last request, whatever came of it.
    tried: u64,
    /// The time a test let pass.
    ahead: u64,
    waker: Option<Waker>,
}

impl State {
    /// The app must not be stopped now.
    fn is_busy(&self) -> bool {
        self.playing || self.held > 0
    }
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

/// Nothing is installed for as long as it lives.
pub(crate) struct Hold(Updates);

impl Drop for Hold {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.held -= 1;
        self.0.go_on(&mut state);
    }
}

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
        // Before a game may start.
        let handed = installer.is_installing();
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
                held: 0,
                ready: false,
                handed,
                changed: false,
                check: None,
                looking: false,
                tried: 0,
                ahead: 0,
                waker: None,
            }),
        }));
        updates.offer(&mut updates.state());
        updates
    }

    /// Looks as an app that is opened does, then for as long as it runs.
    pub fn start(&self) {
        if self.state().handed {
            let updates = self.clone();
            thread::spawn(move || updates.follow());
        }
        let updates = self.clone();
        thread::spawn(move || {
            updates.came_back();
            loop {
                thread::sleep(WONDER_EVERY);
                updates.wonder();
            }
        });
    }

    /// Follows the installation an earlier launch began, until it ends without stopping this one.
    fn follow(&self) {
        // `tools/android-update-test.sh` looks for these words.
        eprintln!("an installation of an earlier launch goes on");
        let since = now(&self.state());
        while self.0.installer.is_installing() && !is_older(&self.state(), since, FREED_AFTER) {
            thread::sleep(FOLLOW_EVERY);
        }
        self.not_installed(false);
    }

    /// The app is in front of the player again. Does not wait for the answer.
    pub fn came_back(&self) {
        let mut state = self.state();
        // What was answered before the player left is old news.
        self.forget_answer(&mut state);
        if is_older(&state, state.memory.looked, LOOK_AGAIN) && claim(&mut state) {
            drop(state);
            self.ask_aside();
        }
    }

    /// Looks if an app left open has to. Waits for the answer.
    #[doc(hidden)]
    pub fn wonder(&self) {
        let mut state = self.state();
        let due = is_older(&state, state.memory.looked, LOOK_EVERY)
            && is_older(&state, state.tried, RETRY_AFTER);
        if due && claim(&mut state) {
            drop(state);
            self.ask();
        }
    }

    /// The player asks: looks whatever the time of the last look, and says what came of it.
    pub fn check_now(&self) {
        let mut state = self.state();
        state.check = Some(Check::Looking);
        self.tell(&mut state);
        // A request on its way answers this one too.
        if claim(&mut state) {
            drop(state);
            self.ask_aside();
        }
    }

    pub fn check(&self) -> Option<Check> {
        self.state().check
    }

    /// The version that runs.
    pub fn installed(&self) -> Version {
        self.0.installed
    }

    /// For a test: the clock moves on by `time`.
    #[doc(hidden)]
    pub fn skip(&self, time: Duration) {
        self.state().ahead += time.as_secs();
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
        let mut state = self.state();
        if playing && state.handed {
            return false;
        }
        state.playing = playing;
        if playing {
            state.check = None;
        }
        self.tell(&mut state);
        self.go_on(&mut state);
        true
    }

    /// Holds the installation back while a file of another app is written, which is emptied first.
    /// `None` once the system installs: the app may be stopped before the end.
    pub(crate) fn hold(&self) -> Option<Hold> {
        let mut state = self.state();
        if state.handed {
            return None;
        }
        state.held += 1;
        Some(Hold(self.clone()))
    }

    /// Installs what was waiting, if nothing holds it back any more.
    fn go_on(&self, state: &mut State) {
        if !state.is_busy() && std::mem::take(&mut state.ready) {
            let updates = self.clone();
            thread::spawn(move || updates.hand_over());
        }
    }

    pub fn betas(&self) -> bool {
        self.wants_betas(&self.state().memory)
    }

    pub fn set_betas(&self, betas: bool) {
        let claimed = {
            let mut state = self.state();
            state.memory.betas = Some(betas);
            state.memory.offer = None;
            // What is already on its way goes on: the player asked for it.
            if !is_under_way(&state.step) {
                self.offer(&mut state);
            }
            self.forget_answer(&mut state);
            self.remember(&state.memory);
            self.tell(&mut state);
            // A request on its way is read with the switch as it now is.
            claim(&mut state)
        };
        if claimed {
            self.ask_aside();
        }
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
                state.ready = state.is_busy();
                updates.tell(&mut state);
                if state.ready {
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

    fn forget_answer(&self, state: &mut State) {
        if state.check.is_some_and(|check| check != Check::Looking) {
            state.check = None;
            self.tell(state);
        }
    }

    fn ask_aside(&self) {
        let updates = self.clone();
        thread::spawn(move || updates.ask());
    }

    /// Asks GitHub for its releases, once `claim` allowed it. Without an answer nothing is said
    /// unless the player asked, and it is asked again later.
    fn ask(&self) {
        let shared = &self.0;
        let list = releases::list(&shared.agent, &shared.releases);
        let mut state = self.state();
        state.looking = false;
        let betas = self.wants_betas(&state.memory);
        let found = list.and_then(|list| {
            releases::newest(shared.installed, betas, shared.installer.suffix(), &list)
        });
        let is_asked = state.check == Some(Check::Looking);
        let Ok(found) = found else {
            if is_asked {
                state.check = Some(Check::Unanswered);
                self.tell(&mut state);
            }
            return;
        };
        let version = found.as_ref().map(|release| release.version);
        state.check = is_asked.then(|| version.map_or(Check::Latest, Check::Found));
        state.memory.looked = now(&state);
        state.memory.offer = found;
        // A failure stays said: coming back from the system's window looks again.
        let has_failed = matches!(state.step, Step::Failed(failed) if version == Some(failed));
        if !is_under_way(&state.step) && !has_failed {
            self.offer(&mut state);
        }
        self.tell(&mut state);
        self.remember(&state.memory);
    }

    fn offer(&self, state: &mut State) {
        state.step = match &state.memory.offer {
            // An earlier launch began it.
            Some(release) if state.handed => Step::Installing(release.version),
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
        if state.is_busy() {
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

    /// Also for a test, or a picture.
    #[doc(hidden)]
    pub fn set_step(&self, step: Step) {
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

/// Whether a request may leave: one at a time.
fn claim(state: &mut State) -> bool {
    if state.looking {
        return false;
    }
    state.looking = true;
    state.tried = now(state);
    true
}

/// Whether `then` is at least `age` ago.
fn is_older(state: &State, then: u64, age: Duration) -> bool {
    let now = now(state);
    // A clock set back must not stop the looks.
    now < then || now - then >= age.as_secs()
}

fn now(state: &State) -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs()) + state.ahead
}
