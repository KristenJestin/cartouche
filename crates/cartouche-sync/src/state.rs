//! What was already done with the server, in one small file for each game.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cartouche_library::{SaveId, SaveKey};
use serde::{Deserialize, Serialize};

/// Goes up when this app learns to read more kinds of saves: those passed over are tried again.
pub const READER: u32 = 2;
/// How many times in a row the same save may fail before the others go first.
const PATIENCE: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// Every save the server ever listed.
    pub there: BTreeMap<SaveKey, There>,
    /// The entries that were sent from this device.
    pub sent: BTreeSet<SaveId>,
    /// Those that were no longer there while the game started from them, and leave a second time,
    /// or go back there when they came from there.
    /// Never a third: the player removes them.
    #[serde(default)]
    pub again: BTreeSet<SaveId>,
    /// Those that could not be sent yet.
    pub unsent: BTreeMap<SaveId, Failed>,
    #[serde(default)]
    pub moments: Moments,
}

/// The same for the snapshots.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Moments {
    pub there: BTreeMap<SaveKey, Snapshot>,
    pub sent: BTreeSet<SaveId>,
    /// Those the server refused.
    pub unsent: BTreeMap<SaveId, Failed>,
    /// Why the server did not say which it has, since it last did.
    pub silent: Option<Failed>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub from: String,
    /// In seconds since 1970.
    pub made: u64,
    pub size: u64,
    /// Whether the last list still had it.
    pub listed: bool,
    /// The place of the newest entry here when it was first seen with that time.
    pub after: u64,
    /// Whether this app made it: it says itself of which game it is. Only a save in it proves that of
    /// another app's.
    pub says_its_game: bool,
    pub known: Known,
    /// A digest of the saves the server had when that was found out.
    pub saves: String,
}

/// What is known of a snapshot of the server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Known {
    /// It was not fetched: only one that may be offered is.
    Nothing,
    /// It could not be fetched. Three times, or when it is not what was listed, it is left alone
    /// until it changes.
    Failed(Failed),
    /// Its bytes are of no use to this version of this emulator, and why.
    Useless { why: String, emulator: String },
    /// It went with none of the saves that were known then, or with another than the newest: that may
    /// change.
    Unfit {
        /// The sha256 of the save it holds, among those that were known.
        save: Option<String>,
    },
    Here {
        entry: SaveId,
        /// The sha256 of the save it goes with. `None`: the game had none.
        save: Option<String>,
    },
    /// This device sent it.
    Ours,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct There {
    pub name: String,
    pub from: String,
    /// In seconds since 1970.
    pub made: u64,
    /// Whether the last list still had it.
    pub listed: bool,
    /// The place of the newest entry here when it was first seen with that time.
    pub after: u64,
    pub fate: Fate,
    /// The entries that held it before, cut to what was then the size of the game's saves.
    #[serde(default)]
    pub cut: Vec<SaveId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fate {
    /// Not fetched yet.
    New,
    /// Could not be fetched yet.
    Failed(Failed),
    /// It is not something this app can use, and why.
    Passed {
        why: String,
        reader: u32,
        /// The size of the game's saves at that time: another one may change the answer.
        size: Option<u64>,
    },
    /// The entry that holds it.
    Here(SaveId),
    /// The entry that was sent from this device.
    Ours(SaveId),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failed {
    pub times: u32,
    pub why: String,
}

impl Failed {
    /// `at_fault`: the save itself was refused, not whatever came at that moment.
    pub fn after(before: Option<&Failed>, at_fault: bool, why: String) -> Failed {
        let times = before.map_or(0, |failed| failed.times).saturating_add(1);
        Failed {
            times: if at_fault { times.max(PATIENCE) } else { times },
            why,
        }
    }

    /// Whether the others go before it.
    pub fn is_late(&self) -> bool {
        self.times >= PATIENCE
    }
}

impl There {
    /// The entries that hold it, whole or cut.
    pub fn holders(&self) -> impl Iterator<Item = &SaveId> {
        let now = match &self.fate {
            Fate::Here(id) | Fate::Ours(id) => Some(id),
            _ => None,
        };
        now.into_iter().chain(&self.cut)
    }
}

/// First those that never failed for good, then those that failed the least: none is ever given up,
/// and none keeps the others waiting.
pub fn turn(failed: Option<&Failed>) -> u32 {
    failed
        .filter(|failed| failed.is_late())
        .map_or(0, |failed| failed.times)
}

impl State {
    /// Empty when it cannot be read: everything is then looked at again, and nothing is doubled.
    pub fn read(file: &Path) -> State {
        let bytes = std::fs::read(file).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }
}

/// What the player answered.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Answers {
    /// The saves of the server they stayed away from, with the time each had then.
    pub stayed: BTreeSet<(SaveKey, u64)>,
    /// `None` until the first answer.
    pub first: Option<First>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum First {
    Stayed,
    /// Played from a save of the server, and the place of the newest entry here then.
    Took(u64),
}

impl Answers {
    /// Empty when it cannot be read: a save is then offered once more.
    pub fn read(file: &Path) -> Answers {
        let bytes = std::fs::read(file).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }
}
