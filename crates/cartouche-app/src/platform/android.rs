//! Android loads the library and calls it: there is no `main`.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::aaudio::Phone;
use crate::play::sound::Speakers;

rune::android_main!(crate::run);

pub(crate) const HAS_TOUCH: bool = true;

/// The emulators are among the app's libraries, which Android finds by their name alone.
pub(crate) fn cores() -> PathBuf {
    PathBuf::new()
}

/// In a debug build only, the game put in the app's own `try` folder: `adb shell run-as
/// org.cartouche.app` writes there, and refuses to for a released build.
pub(crate) fn game_to_open(data: &Path) -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let mut files = std::fs::read_dir(data.join("try")).ok()?;
    files.find_map(|file| Some(file.ok()?.path()))
}

pub(crate) fn speakers() -> Arc<dyn Speakers> {
    Arc::new(Phone)
}

pub(crate) fn playing(_on: bool) {}

type Manager = *mut c_void;
type Session = *mut c_void;

/// Android's performance hints (API 33): told how long each frame takes and how long it may, the
/// system keeps the processor as fast as the game needs, and not faster.
struct Hint {
    session: Session,
    report: unsafe extern "C" fn(Session, i64) -> i32,
    close: unsafe extern "C" fn(Session),
}

/// A frame starts a quarter of a refresh after the screen's: this is what is left of 1/60 s.
const BUDGET: Duration = Duration::from_micros(12_500);

/// The thread a game runs on.
pub(crate) struct GameThread {
    hint: Option<Hint>,
}

impl GameThread {
    pub fn here() -> GameThread {
        // Android's "urgent display", as its own drawing threads. Refused, the game goes on.
        // Safety: it only changes the calling thread.
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, -8) };
        GameThread { hint: hint() }
    }

    pub fn took(&mut self, took: Duration) {
        if let Some(hint) = &self.hint {
            // Safety: the session is open until this is dropped, on this thread.
            unsafe { (hint.report)(hint.session, (took.as_nanos() as i64).max(1)) };
        }
    }
}

impl Drop for GameThread {
    fn drop(&mut self) {
        if let Some(hint) = &self.hint {
            // Safety: nothing uses the session after.
            unsafe { (hint.close)(hint.session) };
        }
    }
}

fn hint() -> Option<Hint> {
    // Looked up by name: Android 9 to 12 do not have them.
    // Safety: the names are C strings, and the library stays loaded for the whole program.
    let find = |name: &std::ffi::CStr| unsafe {
        let found = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        (!found.is_null()).then_some(found)
    };
    // Safety: these are the functions' types in the NDK's performance_hint.h.
    unsafe {
        let manager: unsafe extern "C" fn() -> Manager =
            std::mem::transmute(find(c"APerformanceHint_getManager")?);
        let create: unsafe extern "C" fn(Manager, *const i32, usize, i64) -> Session =
            std::mem::transmute(find(c"APerformanceHint_createSession")?);
        let report = std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session, i64) -> i32>(
            find(c"APerformanceHint_reportActualWorkDuration")?,
        );
        let close = std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Session)>(find(
            c"APerformanceHint_closeSession",
        )?);
        let manager = manager();
        if manager.is_null() {
            return None;
        }
        let thread = libc::gettid();
        let session = create(manager, &thread, 1, BUDGET.as_nanos() as i64);
        (!session.is_null()).then_some(Hint {
            session,
            report,
            close,
        })
    }
}
