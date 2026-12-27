//! What differs from one system to another. Everything else in the app is common to the four.

#[cfg(target_os = "android")]
mod android;
mod keychain;

#[cfg(target_os = "android")]
pub(crate) use android::updates;
pub(crate) use keychain::Keychain;

/// On a computer a new version is downloaded by hand.
#[cfg(not(target_os = "android"))]
pub(crate) fn updates() -> Option<crate::update::Updates> {
    None
}
