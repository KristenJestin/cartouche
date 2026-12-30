//! Linux, Windows and macOS.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use rune::{AudioOutput, AudioOutputSpec, AudioOutputState, AudioRenderInfo, SampleFormat};

use super::folder::{self, Folder};
use crate::play::sound::{Pipe, Speaker, Speakers};
use crate::strings;
use crate::update::{Installer, Place, RELEASES, Updates, Version, Way};

/// A computer is played with its keyboard.
pub(crate) const HAS_TOUCH: bool = false;

/// The program and its emulators, once what a stopped update left is put right. Asked once: the
/// system may give another path when an update has moved the program.
fn program() -> &'static folder::Program {
    static PROGRAM: OnceLock<folder::Program> = OnceLock::new();
    PROGRAM.get_or_init(|| folder::settle(&std::env::current_exe().unwrap_or_default()))
}

/// The emulators' folder, beside the program.
pub(crate) fn cores() -> PathBuf {
    let beside = program().cores.clone();
    // `cargo run`: where tools/fetch-cores.sh puts them.
    #[cfg(debug_assertions)]
    if !beside.exists() {
        let (os, cpu) = (std::env::consts::OS, std::env::consts::ARCH);
        let cpu = if cpu == "aarch64" { "arm64" } else { cpu };
        return Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../cores")
            .join(format!("{os}-{cpu}"));
    }
    beside
}

/// The end of the name of this system's archive in a release.
const ARCHIVE: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("-linux-x86_64.tar.gz")
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some("-windows-x86_64.zip")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("-macos-arm64.tar.gz")
} else {
    None
};

/// None in a build that is not a published version (`tools/desktop-archive.sh` says which it is),
/// or that has none for its system. Nothing the player can set moves the address of the releases.
pub(crate) fn updates(data: &Path, cache: &Path) -> Option<Updates> {
    let installed = option_env!("CARTOUCHE_VERSION")?.parse().ok()?;
    wired(installed, &program().path, data, cache)
}

/// The updates of this program, and what it does of them at its start and at its end. Apart from
/// `updates`, as a test is not a published version.
pub(super) fn wired(
    installed: Version,
    program: &Path,
    data: &Path,
    cache: &Path,
) -> Option<Updates> {
    let suffix = ARCHIVE?;
    let folder = Folder::of(program).map(Arc::new);
    if let Some(folder) = folder.clone() {
        thread::spawn(move || forget_the_version_before(&folder));
    }
    rune::fast_exit(start_again);
    let place = Place {
        memory: data.join("updates.json"),
        download: cache.join("update"),
    };
    let own = OwnFolder { suffix, folder };
    Some(Updates::new(installed, RELEASES, place, own))
}

/// Kept until this one has shown its first image: until then it may be the only one that starts.
fn forget_the_version_before(folder: &Folder) {
    let is_shown = || {
        let marks = rune::marks::marks();
        marks
            .iter()
            .any(|(name, _)| *name == "frame.first.presented")
    };
    while !is_shown() {
        thread::sleep(Duration::from_secs(1));
    }
    // The one that restarted this one may take a moment to end. Later is the next launch.
    for _ in 0..10 {
        if folder.forget_the_version_before() {
            return;
        }
        thread::sleep(Duration::from_secs(3));
    }
}

/// The program in its folder, as what the updates install in.
pub(super) struct OwnFolder {
    pub suffix: &'static str,
    /// None: the program is not in a folder that is ours to replace.
    pub folder: Option<Arc<Folder>>,
}

impl Installer for OwnFolder {
    fn way(&self) -> Way {
        match self.folder {
            Some(_) => Way::Itself,
            None => Way::Page,
        }
    }

    fn suffix(&self) -> &str {
        self.suffix
    }

    fn prepare(&self, archive: &Path) -> Result<(), String> {
        let folder = self.folder.as_ref().ok_or("not ours to replace")?;
        folder.prepare(archive).map_err(|error| error.to_string())
    }

    fn install(&self, _: &Path) -> Result<(), String> {
        let folder = self.folder.as_ref().ok_or("not ours to replace")?;
        folder.swap().map_err(|error| error.to_string())
    }

    fn restart(&self) {
        if let Some(folder) = &self.folder {
            let _ = START_AGAIN.set(folder.start.clone());
        }
    }

    fn emulators(&self) -> Option<PathBuf> {
        self.folder.as_ref()?.emulators()
    }
}

/// What to start once this program has ended.
static START_AGAIN: OnceLock<PathBuf> = OnceLock::new();

/// The last thing this program does, once its saves are written. Not Rune's own `relaunch`: on
/// Linux it would start this same program again, where the update moved it.
pub(super) fn start_again() {
    if let Some(program) = START_AGAIN.get()
        && let Err(error) = start(program)
    {
        eprintln!("the new version could not be started: {error}");
    }
}

/// Without this one's arguments: the game it was opened with is not asked for again.
pub(super) fn start(program: &Path) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Rune's: its window waits for the end of this process.
        .env("RUNE_RELAUNCH_AFTER", std::process::id().to_string());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        const DETACHED_PROCESS: u32 = 0x8;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
        );
    }
    command.spawn().map(drop)
}

/// The game named on the command line: `cartouche path/to/a-game.nds`.
pub(crate) fn game_to_open(_: &Path) -> Option<PathBuf> {
    let first = std::env::args_os().nth(1)?;
    let is_option = first.to_string_lossy().starts_with('-');
    (!is_option).then(|| first.into())
}

/// Hides what the system draws around a game. A window on a computer has nothing of the kind.
pub(crate) fn playing(_: bool) {}

/// Whether somebody called since the last time this was asked.
pub(crate) fn called() -> bool {
    false
}

/// The thread a game runs on, on which the system is asked for nothing.
pub(crate) struct GameThread;

impl GameThread {
    pub fn here() -> GameThread {
        GameThread
    }

    pub fn took(&mut self, _: Duration) {}
}

pub(crate) fn speakers() -> Arc<dyn Speakers> {
    Arc::new(Computer)
}

/// Rune's own output, the same library on the three: PulseAudio or ALSA, WASAPI, Core Audio. It
/// follows the system's default output by itself.
struct Computer;

const RATE: u32 = 48_000;

impl Speakers for Computer {
    fn open(&self, pipe: &Pipe, quick: bool) -> Result<Box<dyn Speaker>, String> {
        let delay = Duration::from_millis(if quick { 20 } else { 80 });
        let render = Mutex::new(Render {
            pipe: pipe.clone(),
            given: Vec::new(),
        });
        let spec = AudioOutputSpec::new(SampleFormat::F32, RATE, 2)
            .app_name(strings::APP_NAME)
            .stream_name(strings::APP_NAME)
            .target_latency(delay)
            .on_render(move |out, info| {
                let mut render = render.lock().unwrap_or_else(PoisonError::into_inner);
                render.fill(out, &info)
            });
        let output = AudioOutput::open(spec).map_err(|error| error.to_string())?;
        output.play();
        Ok(Box::new(Open {
            output,
            burst: RATE * delay.as_millis() as u32 / 2000,
        }))
    }
}

struct Render {
    pipe: Pipe,
    /// What the device was last given: it may take only its beginning, and asks for the rest again.
    given: Vec<f32>,
}

impl Render {
    fn fill(&mut self, out: &mut [f32], info: &AudioRenderInfo) -> usize {
        if info.discontinuity() {
            self.given.clear();
        }
        let taken = 2 * info.last_accepted_frames();
        self.given.drain(..taken.min(self.given.len()));
        let left = self.given.len();
        if left < out.len() {
            self.given.resize(out.len(), 0.0);
            self.pipe.pull(&mut self.given[left..], |sample| {
                f32::from(sample) / 32768.0
            });
        }
        out.copy_from_slice(&self.given[..out.len()]);
        out.len() / 2
    }
}

struct Open {
    output: AudioOutput,
    burst: u32,
}

impl Speaker for Open {
    fn rate(&self) -> u32 {
        self.output.sample_rate()
    }

    fn burst(&self) -> u32 {
        self.burst
    }

    fn is_lost(&self) -> bool {
        matches!(self.output.state(), AudioOutputState::DeviceLost(_))
    }
}
