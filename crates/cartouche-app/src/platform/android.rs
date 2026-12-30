//! Android loads the library and calls it: there is no `main`.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::sys::jboolean;
use jni::{JNIEnv, JavaVM};

use super::aaudio::Phone;
use crate::play::sound::Speakers;
use crate::update::{Installer, Place, RELEASES, Updates};

rune::android_main!(crate::run);

static UPDATES: OnceLock<Option<Updates>> = OnceLock::new();

/// None in a build that is not a published version.
pub(crate) fn updates(_: &Path, _: &Path) -> Option<Updates> {
    known()
}

fn known() -> Option<Updates> {
    UPDATES.get().cloned().flatten()
}

/// The Kotlin object `Updates` (`android/src`).
struct System {
    vm: JavaVM,
    object: GlobalRef,
}

impl System {
    /// Calls a method of the object that returns nothing, with a path or without.
    fn call(&self, method: &str, path: Option<&Path>) -> Result<(), String> {
        let mut env = self.vm.attach_current_thread().map_err(text)?;
        let class = env.get_object_class(&self.object).map_err(text)?;
        let done = if let Some(path) = path {
            let path = path.to_str().ok_or("a path that is not text")?;
            let path = env.new_string(path).map_err(text)?;
            let given = [JValue::Object(&path)];
            env.call_static_method(class, method, "(Ljava/lang/String;)V", &given)
        } else {
            env.call_static_method(class, method, "()V", &[])
        };
        if done.is_err() {
            // Says it in the log, and lets this thread call Java again.
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        done.map(drop).map_err(text)
    }
}

impl Installer for System {
    fn is_installing(&self) -> bool {
        let ask = || {
            let mut env = self.vm.attach_current_thread().map_err(text)?;
            let class = env.get_object_class(&self.object).map_err(text)?;
            let answer = env.call_static_method(class, "isInstalling", "()Z", &[]);
            if answer.is_err() {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            answer.and_then(|answer| answer.z()).map_err(text)
        };
        ask().unwrap_or_else(|error: String| {
            eprintln!("the installations could not be read: {error}");
            false
        })
    }

    fn wanted(&self) {
        if let Err(error) = self.call("wanted", None) {
            eprintln!("the notification could not be asked for: {error}");
        }
    }

    fn prepare(&self, apk: &Path) -> Result<(), String> {
        self.call("prepare", Some(apk))
    }

    fn install(&self, _: &Path) -> Result<(), String> {
        self.call("install", None)
    }
}

fn text(error: jni::errors::Error) -> String {
    error.to_string()
}

/// Where the releases are listed. `adb shell setprop debug.cartouche.releases <address>` moves it,
/// which `tools/android-update-test.sh` needs; only a computer allowed by the phone can do it, and
/// Android still refuses an APK that is not signed with our key.
fn releases() -> String {
    let property = Command::new("getprop")
        .arg("debug.cartouche.releases")
        .output();
    property
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|address| address.trim().to_owned())
        .filter(|address| !address.is_empty())
        .unwrap_or_else(|| RELEASES.to_owned())
}

/// `Updates.nativeStart`, called once, before Rune starts the app.
#[unsafe(no_mangle)]
extern "system" fn Java_org_cartouche_app_Updates_nativeStart(
    mut env: JNIEnv<'_>,
    object: JObject<'_>,
    version: JString<'_>,
    files: JString<'_>,
    cache: JString<'_>,
) {
    UPDATES.get_or_init(|| {
        let version = String::from(env.get_string(&version).ok()?);
        let files = PathBuf::from(String::from(env.get_string(&files).ok()?));
        let cache = PathBuf::from(String::from(env.get_string(&cache).ok()?));
        // A local build has a version that is not one: it is not replaced by a published one.
        let installed = version.parse().ok()?;
        let place = Place {
            memory: files.join("updates.json"),
            download: cache.join("update"),
        };
        let system = System {
            vm: env.get_java_vm().ok()?,
            object: env.new_global_ref(object).ok()?,
        };
        Some(Updates::new(installed, releases(), place, system))
    });
}

/// `Updates.nativeNotInstalled`: the player refused, or Android did.
#[unsafe(no_mangle)]
extern "system" fn Java_org_cartouche_app_Updates_nativeNotInstalled(
    _: JNIEnv<'_>,
    _: JObject<'_>,
    failed: jboolean,
) {
    if let Some(updates) = known() {
        updates.not_installed(failed != 0);
    }
}

pub(crate) const HAS_TOUCH: bool = true;

/// The emulators are among the app's libraries, which Android finds by their name alone.
pub(crate) fn cores() -> PathBuf {
    PathBuf::new()
}

/// Where a computer allowed by the phone may put a game to try, before games are added in the app:
/// `adb push a-game.nds <this folder>/`. The app's own shared folder would not do: what the computer
/// makes there is closed to the app.
const TRY: &str = "/data/local/tmp/cartouche";

/// Only in a build with debug assertions (`CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true
/// tools/android-build.sh`): a published one does not look there.
pub(crate) fn game_to_open(_: &Path) -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let mut files = std::fs::read_dir(TRY).ok()?;
    files.find_map(|file| Some(file.ok()?.path()))
}

pub(crate) fn speakers() -> Arc<dyn Speakers> {
    Arc::new(Phone)
}

type Manager = *mut c_void;
type Session = *mut c_void;

/// Android's performance hints (API 33): told how long each frame takes and how long it may, the
/// system keeps the processor as fast as the game needs, and not faster.
struct Hint {
    session: Session,
    report: unsafe extern "C" fn(Session, i64) -> i32,
    close: unsafe extern "C" fn(Session),
}

// Safety: a session may be used from any thread, one at a time.
unsafe impl Send for Hint {}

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
