//! Cartouche without its interface: games, saves, library and emulation.
//!
//! Nothing here knows Rune, so that the interface could be replaced
//! (`tests/independence.rs` checks it).
//!
//! [`Timeline`] is the list of the saves and snapshots of one game; [`Session`] plays the game and
//! fills it.

mod error;
pub mod layout;
mod session;
mod timeline;

pub use error::Error;
pub use session::{News, Place, Session};
pub use timeline::{
    Cause, Chosen, Entry, EntryId, Kind, Listed, MadeBy, Moment, Plays, Received, Timeline,
    last_picture, newest_place, save_in_dsv,
};
