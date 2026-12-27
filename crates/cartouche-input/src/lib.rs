//! What a gamepad or a keyboard presses, whatever the system that reads it.
//!
//! The reading of the devices is the app's, one module per system, and becomes [`Event`]s.
//! [`Pads`] turns them into presses, which [`Keys`] gives a meaning. Nothing here knows Rune.

mod control;
mod keys;
mod pads;
mod store;

pub use control::{Control, Way};
pub use keys::{Action, Keys};
pub use pads::{Axis, Change, Device, Event, Letters, PadId, Pads};
pub use store::{Of, Store};
