//! A RomM server (5.5) as a [`Source`](cartouche_library::Source) of the library.
//!
//! Nothing of RomM leaves this crate: what goes out is the library's own types, whose keys are
//! digests, and errors that hold neither an address nor what the server wrote. An address typed by
//! the player goes in, and comes out only to be shown to them.
//!
//! ```no_run
//! # fn show(_: &str) {}
//! # fn keychain() -> std::sync::Arc<dyn cartouche_library::Vault> { unimplemented!() }
//! use cartouche_romm::{Answer, Device, Romm, Server};
//!
//! # fn main() -> Result<(), cartouche_library::Error> {
//! let server = Server::find("https://games.example")?;
//! let device = Device { name: "Cartouche on a phone", platform: "Android", version: "0.1.0" };
//! let mut sign_in = server.sign_in(&device, keychain())?;
//! show(sign_in.code());
//! let romm: Romm = loop {
//!     match sign_in.check()? {
//!         Answer::Waiting(time) => std::thread::sleep(time),
//!         Answer::SignedIn(romm) => break *romm,
//!         Answer::Denied | Answer::Expired => return Ok(()),
//!     }
//! };
//! // At the next launch: `Romm::open(keychain())`.
//! # Ok(())
//! # }
//! ```

mod address;
#[cfg(test)]
#[path = "../tests/fake/mod.rs"]
mod fake;
mod http;
mod kept;
mod logo;
#[cfg(test)]
mod logo_tests;
mod romm;
mod server;
mod time;
mod wire;

pub use romm::Romm;
pub use server::{Answer, Device, Server, SignIn};
