//! Android loads the library and calls it: there is no `main`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::sys::jboolean;
use jni::{JNIEnv, JavaVM};

use crate::update::{Installer, Place, RELEASES, Updates};

rune::android_main!(crate::run);

static UPDATES: OnceLock<Option<Updates>> = OnceLock::new();

/// None in a build that is not a published version.
pub(crate) fn updates() -> Option<Updates> {
    UPDATES.get().cloned().flatten()
}

/// The Kotlin object `Updates` (`android/src`).
struct System {
    vm: JavaVM,
    object: GlobalRef,
}

impl Installer for System {
    fn install(&self, apk: &Path) -> Result<(), String> {
        let path = apk.to_str().ok_or("a path that is not text")?;
        let mut env = self.vm.attach_current_thread().map_err(text)?;
        let path = env.new_string(path).map_err(text)?;
        let class = env.get_object_class(&self.object).map_err(text)?;
        let done = env.call_static_method(
            class,
            "install",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&path)],
        );
        if done.is_err() {
            // Says it in the log, and lets this thread call Java again.
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        done.map(drop).map_err(text)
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
    if let Some(updates) = updates() {
        updates.not_installed(failed != 0);
    }
}
