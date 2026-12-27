//! What differs from one system to another. Everything else in the app is common to the four.

#[cfg(target_os = "android")]
mod aaudio;
#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod desktop;

#[cfg(target_os = "android")]
pub(crate) use android::{GameThread, HAS_TOUCH, cores, game_to_open, playing, speakers, updates};
#[cfg(not(target_os = "android"))]
pub(crate) use desktop::{GameThread, HAS_TOUCH, cores, game_to_open, playing, speakers};

/// On a computer a new version is downloaded by hand.
#[cfg(not(target_os = "android"))]
pub(crate) fn updates() -> Option<crate::update::Updates> {
    None
}
