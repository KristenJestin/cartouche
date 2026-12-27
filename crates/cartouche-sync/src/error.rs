use std::fmt;

/// What stopped a [`Sync::run`](crate::Sync::run). Nothing is lost: the next one goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The source, or the way to it. `SignedOut` asks the player to sign in again.
    Source(cartouche_library::Error),
    /// This device could not read or write its own files, and why.
    Device(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Source(error) => error.fmt(f),
            Error::Device(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

impl From<cartouche_library::Error> for Error {
    fn from(error: cartouche_library::Error) -> Error {
        Error::Source(error)
    }
}

impl From<cartouche_core::Error> for Error {
    fn from(error: cartouche_core::Error) -> Error {
        Error::Device(error.to_string())
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Error {
        cartouche_core::Error::from(error).into()
    }
}
