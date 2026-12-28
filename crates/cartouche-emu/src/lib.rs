//! Plays a Game Boy Advance or Nintendo DS game without any interface.
//!
//! [`Player::start`] picks the emulator from the game, runs it at the right speed on a thread of
//! its own, and hands pictures, sound and saves to the [`Output`] it was given.
//!
//! **One game at a time.** The emulators are libretro cores, whose state is global to the program:
//! a second [`Player`] is refused with [`Error::AlreadyPlaying`] until the first is stopped.

mod engine;
mod error;
mod game;
mod libretro;
mod pace;
mod player;
mod save;
mod state;

pub use engine::{Beginning, Output, Setup};
pub use error::Error;
pub use game::{System, identify};
pub use libretro::{Buttons, Picture, library_name};
pub use player::{Emulator, Player};
pub use save::{Disk, KEPT, PREVIOUS, RealDisk, UNSETTLED, replace_save};
pub use state::{State, is_of_pinned_format, may_be_of_format, pinned};
