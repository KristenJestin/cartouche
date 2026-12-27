use cartouche_library::{Error, Secret, Vault};
use rune::credentials::{CredentialError, Credentials};

const SERVICE: &str = "org.cartouche.app.server";
const ACCOUNT: &str = "server";

/// The system's secure storage: Android Keystore, the Secret Service, Windows Credential Manager or
/// the macOS Keychain. In a headless run Rune gives a memory in its place, never the real one.
pub(crate) struct Keychain;

impl Vault for Keychain {
    fn read(&self) -> Result<Option<Secret>, Error> {
        let kept = Credentials::system().read(SERVICE).map_err(failed)?;
        let Some(kept) = kept else {
            return Ok(None);
        };
        // What is not text was not written by us: signing in again takes its place.
        Ok(std::str::from_utf8(kept.secret()).ok().map(Secret::new))
    }

    fn write(&self, secret: &Secret) -> Result<(), Error> {
        let store = Credentials::system();
        store
            .write(SERVICE, ACCOUNT, secret.expose().as_bytes())
            .map_err(failed)
    }

    fn forget(&self) -> Result<(), Error> {
        Credentials::system()
            .delete(SERVICE)
            .map(drop)
            .map_err(failed)
    }
}

fn failed(_: CredentialError) -> Error {
    Error::Vault
}
