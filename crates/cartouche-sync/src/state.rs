//! What was already done with the server, in one small file for each game.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cartouche_library::{SaveId, SaveKey};
use serde::{Deserialize, Serialize};

/// Goes up when this app learns to read more kinds of saves: those passed over are tried again.
pub const READER: u32 = 1;
/// How many times in a row the same save may fail before the others go first.
const PATIENCE: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// Every save the server ever listed.
    pub there: BTreeMap<SaveKey, There>,
    /// The entries of this device that were sent.
    pub sent: BTreeSet<SaveId>,
    /// Those that were no longer there while the game started from them, and left a second time.
    /// Never a third: the player removes them.
    #[serde(default)]
    pub again: BTreeSet<SaveId>,
    /// Those that could not be sent yet.
    pub unsent: BTreeMap<SaveId, Failed>,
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
    /// The entry of this device that was sent.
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
