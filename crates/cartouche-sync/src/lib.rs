//! Shares the saves of a game with the source of the library: what is there becomes entries of the
//! timeline, and what the game saves here is sent.
//!
//! Nothing is ever erased or replaced, here or there. Reading changes nothing on the server: only
//! `Source::send_save` writes, and it only adds.
//!
//! **What leaves**: each save the game made on this device ([`Cause::Saved`]), in order. Not:
//! - [`Cause::Unfinished`]: it may be half a save ([`Status::unfinished`] counts them), nothing there could say so, and another device
//!   would offer it as the newest. It stays in the list of this device;
//! - [`Cause::Imported`]: all that is known of its time is when the file was brought, so that an old
//!   save would pass for the newest on every other device. Once the player goes back to it and the
//!   game saves, that save leaves;
//! - snapshots: they load in one version of one emulator only;
//! - what came from another device: it is there already;
//! - what was made for another player or another server ([`Sync::sending`]).
//!
//! **Before the first answer** nothing leaves while the server has a save that can be offered: a
//! game opened here from nothing may have saved by itself, and would pass for the newest on the
//! other devices. It leaves once the player stays with it; once they went to the save of the server
//! instead, it leaves with the next save the game makes.
//!
//! **What waits** is not a list of its own, which could be lost: it is every such entry of the
//! timeline that was not sent yet. The file kept beside only remembers what was done. Without it
//! everything is looked at again, and the ids find what is already here or there.
//!
//! **What the server no longer has** is not sent again: the player may have removed it. Except the
//! save the game starts from, once. [`Status::only_here`] counts all that will not leave.
//!
//! **What comes** is the newest first, to be offered at once, then the others from the oldest.
//!
//! **What is offered** ([`Sync::newer`]) starts nothing by itself. Until the player answered once,
//! it is the newest save of the server, whatever was made here. Once the player stays with what
//! they have ([`Sync::stay`]), that save is not offered again: it is only in the list.
//!
//! **The id of an entry** travels with the save when the source keeps it. A save without one, made
//! by another app, gets the same id on every device: a digest of its bytes and of its time.
//!
//! **The same bytes twice.** A save that comes from there makes no second entry when it holds what
//! the game last saved here, nor, if it has no id, when it holds anything the game saved here. So
//! when two devices make the same save, there is one on the server, the first that arrived, and one
//! entry on each. In any other case the same bytes at another time are another entry: someone went
//! back to them.
//!
//! ```no_run
//! # use std::{path::Path, sync::Arc, thread};
//! # use cartouche_core::Timeline;
//! # use cartouche_library::{Key, Source};
//! # fn redraw() {}
//! # fn example(timeline: Timeline, source: Arc<dyn Source>, listed: Key, folder: &Path) {
//! let sync = Arc::new(cartouche_sync::Sync::open(&timeline, folder));
//! let running = sync.clone();
//! // When the game's page opens, once the game is left, when the network is back.
//! thread::spawn(move || running.run(&*source, &listed, &redraw));
//! // From the interface, at any time:
//! let status = sync.status();
//! # }
//! ```
//!
//! [`Cause::Saved`]: cartouche_core::Cause::Saved
//! [`Cause::Unfinished`]: cartouche_core::Cause::Unfinished
//! [`Cause::Imported`]: cartouche_core::Cause::Imported

mod error;
mod state;
mod sync;
#[cfg(test)]
mod tests;
mod unpack;

pub use error::Error;
pub use sync::{Doing, Done, Newer, PassedOver, Status, Sync, Unsent};
pub use unpack::unpack;
