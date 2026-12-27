//! Linux, Windows and macOS.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::{AudioOutput, AudioOutputSpec, AudioOutputState, AudioRenderInfo, SampleFormat};

use crate::play::sound::{Pipe, Speaker, Speakers};
use crate::strings;

/// A computer is played with its keyboard.
pub(crate) const HAS_TOUCH: bool = false;

/// The emulators' folder, beside the program.
pub(crate) fn cores() -> PathBuf {
    let program = std::env::current_exe().unwrap_or_default();
    let beside = program.with_file_name("cores");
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
