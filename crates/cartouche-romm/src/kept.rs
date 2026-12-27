use std::sync::Arc;

use cartouche_library::{Error, Secret, Vault};
use serde::{Deserialize, Serialize};

/// Everything a sign-in gives, kept as one secret: the token never goes without the address it is
/// for, and what is RomM's stays out of the application's own files.
#[derive(Serialize, Deserialize)]
pub struct Kept {
    pub address: String,
    pub token: String,
    /// The server's name for this device.
    pub device: String,
    /// Our name for it, so that signing in again is not one more device on the server.
    pub install: String,
    #[serde(default)]
    pub who: Who,
}

/// Who the player is on the server, as far as is known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Who {
    /// The token may not ask: it is from before the app did, or the player took that out.
    #[default]
    Untold,
    /// The server could not be asked yet.
    ToAsk,
    /// The digest of what the server said.
    Told(String),
}

impl Kept {
    /// `None` too when what is there cannot be read: signing in again writes it anew.
    pub fn read(vault: &Arc<dyn Vault>) -> Result<Option<Kept>, Error> {
        let secret = vault.read()?;
        Ok(secret.and_then(|secret| serde_json::from_str(secret.expose()).ok()))
    }

    pub fn write(&self, vault: &Arc<dyn Vault>) -> Result<(), Error> {
        let text = serde_json::to_string(self).map_err(|_| Error::Vault)?;
        vault.write(&Secret::new(text))
    }
}
