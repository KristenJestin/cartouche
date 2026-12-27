//! What differs from one system to another. Everything else in the app is common to the four.

#[cfg(target_os = "android")]
mod aaudio;
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod around;
#[cfg(not(target_os = "android"))]
mod desktop;
mod keychain;

#[cfg(target_os = "android")]
pub(crate) use android::{GameThread, HAS_TOUCH, cores, game_to_open, speakers, updates};
#[cfg(target_os = "android")]
pub(crate) use around::{called, playing};
#[cfg(not(target_os = "android"))]
pub(crate) use desktop::{GameThread, HAS_TOUCH, called, cores, game_to_open, playing, speakers};
pub(crate) use keychain::Keychain;

/// On a computer a new version is downloaded by hand.
#[cfg(not(target_os = "android"))]
pub(crate) fn updates() -> Option<crate::update::Updates> {
    None
}
