use std::fmt;

use crate::Error;

/// What must never be read by anyone but the server it is for. It has no `Display`, and its `Debug`
/// says nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    /// The secret itself, for the request or the secure storage it goes to.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// The system's secure storage, for one secret. The application provides it: these crates write a
/// secret nowhere else.
pub trait Vault: Send + Sync {
    /// The secret kept, if there is one.
    fn read(&self) -> Result<Option<Secret>, Error>;
    /// Keeps this secret in place of the last one.
    fn write(&self, secret: &Secret) -> Result<(), Error>;
    fn forget(&self) -> Result<(), Error>;
}
