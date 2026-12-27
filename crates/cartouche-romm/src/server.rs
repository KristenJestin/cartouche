use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;
use std::time::Duration;

use cartouche_library::{Error, Secret, Vault};
use serde_json::json;
use ureq::http::Method;
use ureq::http::header::LOCATION;

use crate::address::Address;
use crate::http::{Http, Send, read_json, status};
use crate::kept::{Kept, Who};
use crate::romm::Romm;
use crate::wire;

const HEARTBEAT: &str = "/api/heartbeat";
/// Who the player is, to know them again by another address or from another install.
const WHO: &str = "me.read";
/// What this app does, and nothing more: read the games, read and add saves, say which device they
/// come from and whose they are. The player sees this list when they confirm.
const SCOPES: [&str; 7] = [
    "roms.read",
    "platforms.read",
    "assets.read",
    "assets.write",
    "devices.read",
    "devices.write",
    WHO,
];

/// A RomM server that answered, before anyone signs in.
pub struct Server {
    http: Http,
}

/// How this device is called on the server's own pages. Nothing personal: the player reads it
/// there to know what they confirm.
#[derive(Clone, Copy, Debug)]
pub struct Device<'a> {
    pub name: &'a str,
    pub platform: &'a str,
    /// The version of the app.
    pub version: &'a str,
}

impl Server {
    /// Looks for a RomM server at the address the player typed. When it only asks for encryption,
    /// the encrypted address is taken; any other redirection is [`Error::Moved`].
    pub fn find(typed: &str) -> Result<Server, Error> {
        let http = Http::new(Address::parse(typed)?, None);
        let answer = http.ask(Method::GET, HEARTBEAT, Send::Nothing)?;
        let http = if answer.status().is_redirection() {
            let to = answer.headers().get(LOCATION);
            let to = to.and_then(|to| to.to_str().ok()).ok_or(Error::Moved)?;
            // Relative, it stays on the server but is not where RomM answers.
            let to = Some(to).filter(|to| to.contains("://"));
            let to = Address::parse(to.ok_or(Error::Moved)?).map_err(|_| Error::Moved)?;
            if !http.address().is_encrypted_by(&to) {
                return Err(Error::Moved);
            }
            Http::new(to, None)
        } else {
            http
        };
        let beat = http.json::<wire::Heartbeat>(HEARTBEAT);
        beat.map_err(|error| match error {
            Error::Nonsense(_) | Error::NotFound => Error::Nonsense("this is not a RomM server"),
            other => other,
        })?;
        Ok(Server { http })
    }

    /// To show it to the player, scheme included.
    pub fn address(&self) -> String {
        self.http.address().as_text()
    }

    /// Whether the connection is encrypted. When it is not, whoever is on the same network can
    /// read the token: the player must be told before they sign in.
    pub fn is_encrypted(&self) -> bool {
        self.http.address().is_encrypted()
    }

    /// Asks for a code. The token that follows goes to `vault`, and nowhere else.
    pub fn sign_in(&self, device: &Device, vault: Arc<dyn Vault>) -> Result<SignIn, Error> {
        // What cannot be read now is only a name for this device: a new one does.
        let before = Kept::read(&vault).unwrap_or_default();
        let (install, before) = match before {
            Some(kept) => (kept.install, Some((kept.device, kept.who))),
            None => (new_install(), None),
        };
        let ask = json!({
            "client_device_identifier": install,
            "name": device.name,
            "client": "Cartouche",
            "platform": device.platform,
            "client_version": device.version,
            "requested_scopes": SCOPES,
        });
        let answer = self.http.ask(
            Method::POST,
            "/api/auth/device/init",
            Send::Json(ask.to_string()),
        )?;
        let started = status(answer).map_err(|error| match error {
            // An older RomM has no such page.
            Error::NotFound => Error::Unsupported,
            other => other,
        })?;
        let started: wire::Started = read_json(started)?;
        let code = started.user_code;
        let is_code = |c: char| c.is_ascii_alphanumeric() || c == '-';
        if code.is_empty() || code.len() > 32 || !code.chars().all(is_code) {
            return Err(Error::Nonsense("a code that is not one"));
        }
        Ok(SignIn {
            page: self
                .http
                .address()
                .join(&started.verification_path_complete)?,
            http: self.http.clone(),
            vault,
            install,
            before,
            device_code: Secret::new(started.device_code),
            code,
            lasts: Duration::from_secs(started.expires_in),
            wait: Duration::from_secs(started.interval.clamp(1, 60)),
        })
    }
}

impl fmt::Debug for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Server")
    }
}

/// A code waiting for the player to confirm it in their browser.
pub struct SignIn {
    http: Http,
    vault: Arc<dyn Vault>,
    install: String,
    /// The device and the player of the last sign-in.
    before: Option<(String, Who)>,
    /// The one the player does not see: it is worth the token.
    device_code: Secret,
    code: String,
    page: String,
    lasts: Duration,
    wait: Duration,
}

#[derive(Debug)]
pub enum Answer {
    /// Nothing yet: ask again after this time, and not before.
    Waiting(Duration),
    SignedIn(Box<Romm>),
    /// The player said no on the server's page.
    Denied,
    /// The code is too old: a new sign-in is needed.
    Expired,
}

impl SignIn {
    /// What the player types, or compares, in their browser.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The page to open, the code already in it.
    pub fn page(&self) -> &str {
        &self.page
    }

    /// How long the code was good for when it was given.
    pub fn lasts(&self) -> Duration {
        self.lasts
    }

    /// Asks whether the player confirmed. An error does not end the sign-in: after
    /// [`Error::Offline`] it can be asked again.
    pub fn check(&mut self) -> Result<Answer, Error> {
        let ask = json!({ "device_code": self.device_code.expose() });
        let path = "/api/auth/device/token";
        let send = Send::Json(ask.to_string());
        let answer = self.http.ask(Method::POST, path, send)?;
        match answer.status().as_u16() {
            400 => {
                let why: wire::Detail = read_json(answer)?;
                match &*why.detail {
                    "authorization_pending" => Ok(Answer::Waiting(self.wait)),
                    "slow_down" => Ok(self.slow_down()),
                    "access_denied" => Ok(Answer::Denied),
                    "expired_token" => Ok(Answer::Expired),
                    _ => Err(Error::Nonsense("an unknown refusal")),
                }
            }
            429 => Ok(self.slow_down()),
            _ => {
                let token: wire::Token = read_json(status(answer)?)?;
                let is_token = |c: char| c.is_ascii_graphic();
                if token.access_token.is_empty() || !token.access_token.chars().all(is_token) {
                    return Err(Error::Nonsense("a token that is not one"));
                }
                let is_id = |c: char| c.is_ascii_alphanumeric() || c == '-';
                if token.device_id.is_empty() || !token.device_id.chars().all(is_id) {
                    return Err(Error::Nonsense("a device that is not one"));
                }
                let may_ask = token.scopes.iter().any(|scope| scope == WHO);
                let who = match &self.before {
                    // A device is of one player on one server.
                    Some((device, who @ Who::Told(_))) if *device == token.device_id => who.clone(),
                    _ if may_ask => Who::ToAsk,
                    _ => Who::Untold,
                };
                let kept = Kept {
                    address: self.http.address().as_text(),
                    token: token.access_token,
                    device: token.device_id,
                    install: self.install.clone(),
                    who,
                };
                kept.write(&self.vault)?;
                let romm = Romm::new(kept)?;
                // The sign-in is good without the answer, or without keeping it: it is then asked
                // for later.
                if romm.ask_account().is_ok() {
                    let _ = romm.keep_account(&self.vault);
                }
                Ok(Answer::SignedIn(Box::new(romm)))
            }
        }
    }

    fn slow_down(&mut self) -> Answer {
        self.wait = (self.wait + Duration::from_secs(5)).min(Duration::from_secs(60));
        Answer::Waiting(self.wait)
    }
}

impl fmt::Debug for SignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SignIn")
    }
}

/// A name for this installation that says nothing of the device. It is no secret: the randomness
/// of the standard library's tables is enough for it to be the only one.
fn new_install() -> String {
    let part = || RandomState::new().build_hasher().finish();
    format!("cartouche-{:016x}{:016x}", part(), part())
}
