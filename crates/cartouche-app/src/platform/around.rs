//! What Android does around a game, through the Kotlin object `Play` (`android/src`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use jni::objects::{GlobalRef, JObject, JValue};
use jni::{JNIEnv, JavaVM};

static PLAY: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();
static OUTPUTS: AtomicU32 = AtomicU32::new(0);
static CALLED: AtomicBool = AtomicBool::new(false);

/// Hides the system's bars and keeps the edges for the thumbs, as long as a game is open.
pub(crate) fn playing(on: bool) {
    CALLED.store(false, Ordering::Relaxed);
    let Some((vm, play)) = PLAY.get() else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let told = env.get_object_class(play).and_then(|class| {
        env.call_static_method(class, "playing", "(Z)V", &[JValue::Bool(on.into())])
    });
    if told.is_err() {
        // Says it in the log, and lets this thread call Java again.
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

/// Whether somebody called since the last time this was asked.
pub(crate) fn called() -> bool {
    CALLED.swap(false, Ordering::Relaxed)
}

/// Changes each time a headset or a speaker comes or goes.
pub(super) fn outputs() -> u32 {
    OUTPUTS.load(Ordering::Acquire)
}

/// `Play.nativeStart`.
#[unsafe(no_mangle)]
extern "system" fn Java_org_cartouche_app_Play_nativeStart(env: JNIEnv<'_>, play: JObject<'_>) {
    if let (Ok(vm), Ok(play)) = (env.get_java_vm(), env.new_global_ref(play)) {
        let _ = PLAY.set((vm, play));
    }
}

/// `Play.nativeOutputsChanged`.
#[unsafe(no_mangle)]
extern "system" fn Java_org_cartouche_app_Play_nativeOutputsChanged(_: JNIEnv<'_>, _: JObject<'_>) {
    OUTPUTS.fetch_add(1, Ordering::Release);
}

/// `Play.nativeCalled`: the phone rings, or a call begins.
#[unsafe(no_mangle)]
extern "system" fn Java_org_cartouche_app_Play_nativeCalled(_: JNIEnv<'_>, _: JObject<'_>) {
    CALLED.store(true, Ordering::Relaxed);
}
