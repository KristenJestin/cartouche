//! What differs from one system to another. Everything else in the app is common to the four.

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "android")]
pub(crate) use android::updates;

/// On a computer a new version is downloaded by hand.
#[cfg(not(target_os = "android"))]
pub(crate) fn updates() -> Option<crate::update::Updates> {
    None
}
