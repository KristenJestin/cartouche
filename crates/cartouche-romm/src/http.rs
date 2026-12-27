//! The requests: where the token goes, how long is waited, how much is read, and what a failure
//! means for the player.

use std::io::{self, Read};
use std::sync::Arc;
use std::time::Duration;

use cartouche_library::{Error, Secret};
use serde::de::DeserializeOwned;
use ureq::http::header::{AUTHORIZATION, CONTENT_TYPE, RANGE};
use ureq::http::{HeaderValue, Method, Request, Response};
use ureq::tls::TlsConfig;
use ureq::{Agent, Body, RequestExt};

use crate::address::Address;

const PATIENCE: Duration = Duration::from_secs(20);
/// A page of a thousand games with everything RomM knows of them is far below.
const LARGEST_ANSWER: u64 = 64 << 20;

#[derive(Clone)]
pub struct Http {
    agent: Agent,
    address: Address,
    token: Option<Secret>,
}

pub enum Send<'a> {
    Nothing,
    /// From this byte on.
    Rest(u64),
    Json(String),
    Form {
        kind: &'a str,
        bytes: Vec<u8>,
    },
}

impl Http {
    pub fn new(address: Address, token: Option<Secret>) -> Self {
        #[expect(
            deprecated,
            reason = "ring has no post-quantum exchange, and aws-lc is not built here"
        )]
        let ring = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder().unversioned_rustls_crypto_provider(ring);
        let agent = Agent::config_builder()
            .tls_config(tls.build())
            .https_only(address.is_encrypted())
            // The token follows nowhere, nor does the player: a redirection is an answer like
            // another, and `status` refuses it.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent("Cartouche")
            .timeout_connect(Some(PATIENCE))
            // For each read, not for the whole: a large game on a slow network takes its time.
            .timeout_per_read(Some(PATIENCE))
            .timeout_per_write(Some(PATIENCE))
            .build()
            .into();
        Self {
            agent,
            address,
            token,
        }
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    /// The same server, without saying who asks.
    pub fn anonymous(&self) -> Self {
        Self {
            token: None,
            ..self.clone()
        }
    }

    /// The answer whatever its status.
    pub fn ask(&self, method: Method, path: &str, send: Send) -> Result<Response<Body>, Error> {
        let mut request = Request::builder()
            .method(method)
            .uri(self.address.join(path)?);
        if let Some(token) = &self.token {
            let value = HeaderValue::from_str(&format!("Bearer {}", token.expose()));
            let mut value = value.map_err(|_| Error::SignedOut)?;
            // Hides it from the `Debug` of the request, which ureq logs.
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
        }
        let (kind, bytes) = match send {
            Send::Nothing => (None, None),
            Send::Rest(from) => {
                if from > 0 {
                    request = request.header(RANGE, format!("bytes={from}-"));
                }
                (None, None)
            }
            Send::Json(text) => (Some("application/json"), Some(text.into_bytes())),
            Send::Form { kind, bytes } => (Some(kind), Some(bytes)),
        };
        if let Some(kind) = kind {
            request = request.header(CONTENT_TYPE, kind);
        }
        let wrong = |_| Error::Nonsense("a request that cannot be written");
        let answer = match bytes {
            Some(bytes) => request
                .body(bytes)
                .map_err(wrong)?
                .with_agent(&self.agent)
                .run(),
            None => request
                .body(())
                .map_err(wrong)?
                .with_agent(&self.agent)
                .run(),
        };
        answer.map_err(failure)
    }

    pub fn get(&self, path: &str) -> Result<Response<Body>, Error> {
        status(self.ask(Method::GET, path, Send::Nothing)?)
    }

    pub fn json<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        read_json(self.get(path)?)
    }
}

pub fn read_json<T: DeserializeOwned>(answer: Response<Body>) -> Result<T, Error> {
    let bytes = read(answer, LARGEST_ANSWER)?;
    // What serde says would quote the server.
    serde_json::from_slice(&bytes).map_err(|_| Error::Nonsense("not what RomM writes"))
}

/// The whole body, unless it is larger than `most`.
pub fn read(answer: Response<Body>, most: u64) -> Result<Vec<u8>, Error> {
    let mut reader = answer.into_body().into_reader().take(most + 1);
    let mut bytes = Vec::new();
    if let Err(error) = reader.read_to_end(&mut bytes) {
        return Err(match failure(error.into()) {
            Error::Offline => Error::Cut,
            other => other,
        });
    }
    if bytes.len() as u64 > most {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}

/// Lets the good answers through, and says what the others mean.
pub fn status(answer: Response<Body>) -> Result<Response<Body>, Error> {
    Err(match answer.status().as_u16() {
        200..=299 => return Ok(answer),
        300..=399 => Error::Moved,
        401 => Error::SignedOut,
        400 | 403 | 422 => Error::Refused,
        404 | 410 => Error::NotFound,
        409 => Error::Conflict,
        413 => Error::TooLarge,
        429 | 500..=599 => Error::Unavailable,
        _ => Error::Nonsense("an unknown status"),
    })
}

fn failure(error: ureq::Error) -> Error {
    let of_tls = |error: &io::Error| error.get_ref().is_some_and(|e| e.is::<rustls::Error>());
    match error {
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => Error::NotTrusted,
        ureq::Error::Io(error) if of_tls(&error) => Error::NotTrusted,
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed => Error::Offline,
        _ => Error::Nonsense("this is not how a web server answers"),
    }
}
