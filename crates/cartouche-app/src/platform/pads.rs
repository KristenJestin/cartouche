//! Android's gamepads, through the Kotlin object `Gamepads` (`android/src`).

use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use cartouche_input::{Device, Event};
use jni::JNIEnv;
use jni::objects::{JFloatArray, JObject, JString};
use jni::sys::{JNI_FALSE, jboolean, jint};

use super::pads_read::{AXES, Reader};

type Tell = Box<dyn Fn(Event) + Send>;

#[derive(Default)]
struct Pads {
    reader: Reader,
    /// `None` until the app starts: Android lists the devices before.
    tell: Option<Tell>,
}

static PADS: LazyLock<Mutex<Pads>> = LazyLock::new(Mutex::default);

fn pads() -> MutexGuard<'static, Pads> {
    PADS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `tell` is called at each event, in order.
pub(crate) fn gamepads(tell: impl Fn(Event) + Send + 'static) {
    let mut pads = pads();
    pads.reader.all().into_iter().for_each(&tell);
    pads.tell = Some(Box::new(tell));
}

impl Pads {
    fn say(&self, events: impl IntoIterator<Item = Event>) {
        if let Some(tell) = &self.tell {
            events.into_iter().for_each(tell);
        }
    }
}

/// `Gamepads.nativeCame`: a device that says it is a gamepad is there, or says more of itself.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
extern "system" fn Java_org_cartouche_app_Gamepads_nativeCame(
    mut env: JNIEnv<'_>,
    _: JObject<'_>,
    id: jint,
    name: JString<'_>,
    vendor: jint,
    product: jint,
    has_face_buttons: jboolean,
    has_directions: jboolean,
    is_keyboard: jboolean,
) {
    let device = Device {
        name: env.get_string(&name).map(String::from).unwrap_or_default(),
        vendor: vendor as u16,
        product: product as u16,
        has_face_buttons: has_face_buttons != JNI_FALSE,
        has_directions: has_directions != JNI_FALSE,
        is_keyboard: is_keyboard != JNI_FALSE,
    };
    let mut pads = pads();
    let came = pads.reader.came(id as u32, device);
    pads.say([came]);
}

/// `Gamepads.nativeLeft`.
#[unsafe(no_mangle)]
extern "system" fn Java_org_cartouche_app_Gamepads_nativeLeft(
    _: JNIEnv<'_>,
    _: JObject<'_>,
    id: jint,
) {
    let mut pads = pads();
    let left = pads.reader.left(id as u32);
    pads.say(left);
}

/// `Gamepads.nativeButton`: returns whether it is a gamepad's.
#[unsafe(no_mangle)]
extern "system" fn Java_org_cartouche_app_Gamepads_nativeButton(
    _: JNIEnv<'_>,
    _: JObject<'_>,
    id: jint,
    key_code: jint,
    pressed: jboolean,
) -> jboolean {
    let mut pads = pads();
    let event = pads
        .reader
        .button(id as u32, key_code, pressed != JNI_FALSE);
    let is_ours = event.is_some();
    pads.say(event);
    is_ours.into()
}

/// `Gamepads.nativeAxes`: where all of them are, in the order of [`AXES`]. Returns whether they
/// are a gamepad's.
#[unsafe(no_mangle)]
extern "system" fn Java_org_cartouche_app_Gamepads_nativeAxes(
    env: JNIEnv<'_>,
    _: JObject<'_>,
    id: jint,
    axes: JFloatArray<'_>,
) -> jboolean {
    let mut now = [0.0; AXES.len()];
    if env.get_float_array_region(&axes, 0, &mut now).is_err() {
        return JNI_FALSE;
    }
    let mut pads = pads();
    let events = pads.reader.axes(id as u32, now);
    let is_ours = events.is_some();
    pads.say(events.into_iter().flatten());
    is_ours.into()
}
