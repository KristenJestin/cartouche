//! Which automatic snapshots go away as they get old.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Entry, EntryId, Kind, MadeBy};

/// The newest automatic snapshots, all kept.
const NEWEST: usize = 10;
/// Then the last one of each day, for this many days, those of the newest included.
const DAYS: usize = 14;
/// Then the last one of each month.
const MONTH: i64 = 30;

fn day(time: SystemTime) -> i64 {
    const DAY: u64 = 24 * 3600;
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => (after.as_secs() / DAY).cast_signed(),
        Err(before) => -1 - (before.duration().as_secs() / DAY).cast_signed(),
    }
}

/// The entries to remove, `entries` being in order, the oldest first.
///
/// Never what the game or the player made. Nor what may be the last good one, since an automatic
/// snapshot may well show an error screen: the last snapshot that loaded (`loaded`), and the newest
/// one of each version of an emulator, the only ones that version can load.
///
/// The present time is not asked for: a clock that was wrong for a while groups some snapshots
/// oddly, and never makes them all look old.
pub(super) fn too_many(entries: &[&Entry], loaded: Option<&EntryId>) -> Vec<EntryId> {
    let mut gone = Vec::new();
    let mut emulators = HashSet::new();
    let mut days: Vec<i64> = Vec::new();
    let mut months: Vec<i64> = Vec::new();
    let mut seen = 0;
    for entry in entries.iter().rev() {
        if entry.kind != Kind::Snapshot {
            continue;
        }
        let newest_of_its_emulator = emulators.insert(&entry.emulator);
        if entry.cause.made_by() != MadeBy::Automatic {
            continue;
        }
        seen += 1;
        let day = day(entry.time);
        let first_of_its_time = if days.contains(&day) {
            false
        } else if days.len() < DAYS {
            days.push(day);
            true
        } else {
            let month = day.div_euclid(MONTH);
            let first = !months.contains(&month);
            months.push(month);
            first
        };
        if seen > NEWEST
            && !first_of_its_time
            && !newest_of_its_emulator
            && loaded != Some(&entry.id)
        {
            gone.push(entry.id.clone());
        }
    }
    gone
}
