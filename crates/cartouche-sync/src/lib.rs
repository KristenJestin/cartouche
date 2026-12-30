//! Shares the saves of a game with the source of the library: what is there becomes entries of the
//! timeline, and what the game saves here is sent.
//!
//! Nothing is ever erased or replaced, here or there. Reading changes nothing on the server: only
//! `Source::send_save` and `Source::send_moment` write, and they only add.
//!
//! **What leaves**: each save the game made on this device ([`Cause::Saved`]), in order. Not:
//! - [`Cause::Unfinished`]: it may be half a save ([`Status::unfinished`] counts them), nothing there could say so, and another device
//!   would offer it as the newest. It stays in the list of this device;
//! - [`Cause::Imported`]: all that is known of its time is when the file was brought, so that an old
//!   save would pass for the newest on every other device. Once the player goes back to it and the
//!   game saves, that save leaves;
//! - snapshots, unless the app says what plays the game ([`Sync::with_moments`]);
//! - what came from another device: it is there already, unless the server lost it (see below);
//! - what was made for another player or another server ([`Sync::sending`]).
//!
//! **The snapshots** load in one version of one emulator only, but there they go on from the exact
//! moment. Those that leave are where the player last left the game, and those they asked for: after
//! every save, never while the game runs in front of them, and none before the save it goes with. A
//! snapshot the server refuses changes nothing for the saves. Nor does a slow one: a save that may
//! leave goes before the server is even asked which snapshots it has, and before each of them.
//!
//! Of those that are there, one is offered in place of a save only when its bytes say that it loads
//! here, and *hold that save*: a snapshot brings the game's memory of that time, so that any other one
//! would take the player back behind their save. When there is no newer save, it has to hold the one
//! the game is at, and be later than all that was made here. No other is kept, and most are never
//! fetched: what the list says is enough to tell many of those of other emulators. One whose bytes
//! cannot load is never fetched again, one that only goes with no save known here is, once that
//! changes. Should it not open all the same ([`Sync::does_not_open`]), its save is offered.
//!
//! **Before the first answer** nothing leaves while the server has a save that can be offered: a
//! game opened here from nothing may have saved by itself, and would pass for the newest on the
//! other devices. It leaves once the player stays with it; once they went to the save of the server
//! instead, it leaves with the next save the game makes. When the server has no save, a snapshot
//! that loads here is offered and holds in the same way. So a device from which nothing ever left
//! waits to know which there are, or for the third time the server cannot say.
//!
//! **What waits** is not a list of its own, which could be lost: it is every such entry of the
//! timeline that was not sent yet. The file kept beside only remembers what was done. Without it
//! everything is looked at again, and the ids find what is already here or there.
//!
//! **What the server no longer has** is not sent again: the player may have removed it. Except the
//! save the game starts from, once, whether it was made here or came from that same server; in that
//! last case only when the server has nothing newer, or every device that has it would bring back a
//! save removed on purpose. All that is there is read first: an older copy of the same bytes is
//! enough. [`Status::only_here`] counts
//! all that will not leave.
//!
//! **What comes** is the newest first, to be offered at once, then the others from the oldest.
//!
//! **What was cut** to the size of the game's saves, when that size was still too small, is taken
//! again from what was received once the game makes larger ones: another entry, with the same date.
//! The first one stays.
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
#[cfg(test)]
mod moments_tests;
mod state;
mod sync;
#[cfg(test)]
mod tests;
mod unpack;

pub use error::Error;
pub use sync::{Doing, Done, Newer, PassedOver, Status, Sync, Unsent};
pub use unpack::unpack;
