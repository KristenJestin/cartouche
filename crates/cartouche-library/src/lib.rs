//! The games on the device, and the narrow trait of whatever brings them.
//!
//! [`Library`] is what the interface reads: it works without network, and a game always plays from
//! its own file. A [`Source`] lists games and hands them over: [`Files`] picked on the device, or a
//! server, whose crate alone knows how it talks.
//!
//! A game is known by two names:
//!
//! - its [`GameId`], the sha256 of the game itself, the zip around it left out. It is the one the
//!   saves and the emulators use, and exists only once the file is on the device;
//! - its [`Key`], from the first time a source lists it, and for ever: neither the download, nor a
//!   file renamed on the server changes it.

mod disk;
mod download;
mod error;
mod files;
mod key;
mod library;
mod picture;
mod rom;
mod source;
mod vault;

pub use disk::write_atomic;
pub use download::{Download, Progress};
pub use error::Error;
pub use files::Files;
pub use key::{GameId, Key, SaveId, SaveKey, Sha1};
pub use library::{Added, Game, Library, Place, Refreshed};
pub use rom::{Console, Format, LARGEST};
pub use source::{Body, Listed, Listing, NewMoment, NewSave, Refused, Save, Source, plain_text};
pub use vault::{Secret, Vault};
