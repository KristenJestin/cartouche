//! The snapshots that go from a device to another, and those other apps made.
//!
//! What leaves is the file of the entry, whole: it says by itself what made it and in which game, is
//! compressed, and is checked where it arrives. Another app gives the bytes of the emulator alone.
//!
//! **What a snapshot says of the game's save.** It holds the memory the game saves in, as it was. So
//! the save it goes with is found in it byte for byte: a snapshot that does not hold the newest save
//! would take the player back behind it. For the bytes of another app it is the only proof of the
//! game too.

use std::time::SystemTime;

use cartouche_emu::{Emulator, Picture, System, is_of_pinned_format};

use super::{Cause, Entry, EntryId, Kind, Listed, New, Timeline, entry, lock};
use crate::Error;

/// More than any state of the console: a file announces any size it likes. One of a DS game takes
/// 20 MB, of which its save is 8 at most, and one of a GBA game half a megabyte.
fn largest(system: System) -> u64 {
    match system {
        System::Gba => 2 << 20,
        System::Ds => 32 << 20,
    }
}

/// How many of the newest saves are looked for in a snapshot.
const SAVES: usize = 16;

/// What plays a game here: a snapshot only loads in the very one that made it, in the same game.
#[derive(Debug, Clone)]
pub struct Plays {
    pub emulator: Emulator,
    /// The game's sha256, in hexadecimal.
    pub game: String,
}

/// A snapshot made elsewhere, which loads here as far as its bytes can tell.
pub struct Moment {
    /// The one it has where it was made. `None` when another app made it.
    id: Option<EntryId>,
    cause: Cause,
    plays: Plays,
    data: Vec<u8>,
    pictures: Vec<Picture>,
}

impl Moment {
    /// Checks what another device sent, or why it is of no use here.
    pub fn read(file: Vec<u8>, system: System, plays: &Plays) -> Result<Moment, String> {
        if !file.starts_with(b"PK\x03\x04") {
            if !is_of_pinned_format(system, &file) {
                return Err("it was made by another emulator, or by another version".into());
            }
            return Ok(Moment {
                id: None,
                cause: Cause::Leaving,
                plays: plays.clone(),
                data: file,
                pictures: Vec::new(),
            });
        }
        let (entry, data, pictures) = entry::unpack(&file, system, largest(system))?;
        if entry.kind != Kind::Snapshot {
            return Err("it is not a snapshot".into());
        }
        if entry.game.as_ref() != Some(&plays.game) {
            return Err("it was made in another game".into());
        }
        if entry.emulator.as_ref() != Some(&plays.emulator) {
            return Err("it was made by another emulator, or by another version".into());
        }
        Ok(Moment {
            id: Some(entry.id),
            cause: entry.cause,
            plays: plays.clone(),
            data,
            pictures,
        })
    }

    pub fn id(&self) -> Option<&EntryId> {
        self.id.as_ref()
    }

    /// Of the emulator's bytes, in hexadecimal.
    pub fn sha256(&self) -> String {
        entry::sha256(&self.data)
    }
}

impl Timeline {
    /// The file of an entry, whole, for another device.
    pub fn file_of(&self, id: &EntryId) -> Result<Vec<u8>, Error> {
        let entry = self.entry(id)?;
        // A damaged one must not leave.
        entry.content().map_err(Error::Damaged)?;
        Ok(std::fs::read(&entry.path)?)
    }

    /// The newest save of the list that is in this moment.
    pub fn save_of(&self, moment: &Moment) -> Option<EntryId> {
        Some(self.save_within(&moment.data)?.0)
    }

    /// Adds a snapshot made elsewhere to the list, once: the same id again changes nothing. The game
    /// goes on from where it was.
    pub fn receive_moment(
        &self,
        moment: &Moment,
        id: EntryId,
        from: String,
        time: SystemTime,
    ) -> Result<(), Error> {
        self.add(New {
            cause: moment.cause,
            kind: Kind::Snapshot,
            time,
            content: &moment.data,
            emulator: Some(&moment.plays.emulator),
            game: Some(&moment.plays.game),
            // What is played after it here has a line of its own.
            line: None,
            pictures: &moment.pictures,
            from: Some((id, from)),
            received: None,
        })
        .map(drop)
    }

    /// The save that goes with a snapshot. `None` when there is none, or when the snapshot was made
    /// while the game was writing one: it only holds a part of it.
    pub fn save_with(&self, id: &EntryId) -> Option<EntryId> {
        let entry = self.entry(id).ok()?;
        if entry.kind != Kind::Snapshot {
            return None;
        }
        Some(self.save_within(&entry.content().ok()?)?.0)
    }

    pub(crate) fn is_from_elsewhere(&self, id: &EntryId) -> bool {
        self.entry(id).is_ok_and(|entry| entry.from.is_some())
    }

    /// The newest save of the list that is in the bytes of a state, and what it holds.
    pub(crate) fn save_within(&self, state: &[u8]) -> Option<(EntryId, Vec<u8>)> {
        let saves: Vec<Entry> = {
            let list = lock(&self.0.list);
            let entries = list.iter().rev().filter_map(Listed::entry);
            let mut saves: Vec<Entry> = entries
                .filter(|e| e.kind == Kind::Save && e.cause != Cause::Unfinished)
                .cloned()
                .collect();
            // One made elsewhere may have a place far from its date.
            saves.sort_by_key(|save| std::cmp::Reverse(save.time));
            saves.truncate(SAVES);
            saves
        };
        saves.into_iter().find_map(|save| {
            let bytes = save.content().ok()?;
            holds(state, &bytes).then_some((save.id, bytes))
        })
    }
}

/// Whether `part` is somewhere in `whole`.
fn holds(whole: &[u8], part: &[u8]) -> bool {
    const FEW: usize = 32;
    let Some(last) = whole.len().checked_sub(part.len()) else {
        return false;
    };
    // A save begins with thousands of the same byte, and so does everything around it: what is looked
    // for is its first change.
    let change = part.windows(2).position(|two| two[0] != two[1]);
    let Some(change) = change else {
        let mut run = 0;
        return !part.is_empty()
            && whole.iter().any(|byte| {
                run = if *byte == part[0] { run + 1 } else { 0 };
                run == part.len()
            });
    };
    let few = &part[change..part.len().min(change + FEW)];
    let mut places = whole[change..].windows(few.len()).take(last + 1);
    let mut from = 0;
    while let Some(at) = places.position(|there| there == few) {
        let start = from + at;
        if whole[start..].starts_with(part) {
            return true;
        }
        from = start + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::holds;

    #[test]
    fn a_save_is_found_whole_in_a_state_or_not_at_all() {
        let mut save = vec![0xff; 600];
        save[300..304].copy_from_slice(b"save");
        for before in [0, 1, 599, 5000] {
            for after in [0, 1, 700] {
                let state = [vec![0xff; before], save.clone(), vec![0; after]].concat();
                assert!(holds(&state, &save), "{before} {after}");
                let mut other = state.clone();
                other[before + 599] = 0;
                assert!(!holds(&other, &save), "{before} {after}");
            }
        }
        assert!(!holds(&save[1..], &save));
        assert!(!holds(b"", &save));
        // Nothing but the same byte.
        assert!(holds(b"abbbc", b"bbb"));
        assert!(!holds(b"abbcbb", b"bbb"));
        assert!(!holds(b"abc", b""));
    }
}
