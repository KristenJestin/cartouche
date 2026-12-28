//! What differs from one system to another. Everything else in the app is common to the four.

#[cfg(target_os = "android")]
mod aaudio;
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod around;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
mod gilrs;
#[cfg(not(target_os = "android"))]
mod icon;
mod keychain;
#[cfg(target_os = "android")]
mod pads;
/// What Android says of a gamepad, read the same on a computer to be tried there.
#[cfg(any(target_os = "android", test))]
mod pads_read;

#[cfg(target_os = "android")]
pub(crate) use android::{GameThread, HAS_TOUCH, cores, game_to_open, speakers, updates};
#[cfg(target_os = "android")]
pub(crate) use around::{called, playing};
#[cfg(not(target_os = "android"))]
pub(crate) use desktop::{GameThread, HAS_TOUCH, called, cores, game_to_open, playing, speakers};
#[cfg(not(target_os = "android"))]
pub(crate) use gilrs::gamepads;
#[cfg(not(target_os = "android"))]
pub(crate) use icon::window_icon;
pub(crate) use keychain::Keychain;
#[cfg(target_os = "android")]
pub(crate) use pads::gamepads;

/// Android takes it from the APK.
#[cfg(target_os = "android")]
pub(crate) fn window_icon() {}

/// On a computer a new version is downloaded by hand.
#[cfg(not(target_os = "android"))]
pub(crate) fn updates() -> Option<crate::update::Updates> {
    None
}
