//! Which automatic snapshots go away as they get old.
//!
//! A *line* is what is played without going back, resetting, or starting from anywhere but where
//! the game was left. Along one line a snapshot holds all the progress of the ones before: those may
//! go. The last one of a line is the only copy of where it led, and stays much longer.

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{Cause, Entry, EntryId, Kind, MadeBy};

/// The newest automatic snapshots, all kept.
const NEWEST: usize = 10;
/// Then the last one of each day, for this many days, those of the newest included.
const DAYS: usize = 14;
/// Then the last one of each month.
const MONTH: i64 = 30;

const DAY: u64 = 24 * 3600;
/// The end of a line is kept until it is older than both.
const END_NEWEST: usize = 30;
const END_AGE: Duration = Duration::from_secs(60 * DAY);
/// The most that the time between two entries adds to an age: a clock that jumps ages nothing by
/// more than that.
const STEP: Duration = Duration::from_secs(7 * DAY);

fn day(time: SystemTime) -> i64 {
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
pub(super) fn too_many(entries: &[&Entry], loaded: Option<&EntryId>) -> Vec<Entry> {
    let mut gone = Vec::new();
    let mut emulators = HashSet::new();
    let mut lines = HashSet::new();
    let mut days: Vec<i64> = Vec::new();
    let mut months: Vec<i64> = Vec::new();
    let mut seen = 0;
    let mut age = Duration::ZERO;
    let mut later: Option<SystemTime> = None;
    for entry in entries.iter().rev() {
        // The clock of another device says nothing here.
        if entry.from.is_none() {
            let gap = later.and_then(|later| later.duration_since(entry.time).ok());
            age += gap.unwrap_or_default().min(STEP);
            later = Some(entry.time);
        }
        if entry.kind != Kind::Snapshot {
            continue;
        }
        let newest_of_its_emulator = emulators.insert(&entry.emulator);
        // Without a line nobody knows what followed it.
        let last_of_its_line = entry.line.as_ref().is_none_or(|line| lines.insert(line));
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
        let ends_a_line = last_of_its_line || entry.cause != Cause::Leaving;
        if seen > NEWEST
            && !first_of_its_time
            && !newest_of_its_emulator
            && loaded != Some(&entry.id)
            && !(ends_a_line && (seen <= END_NEWEST || age <= END_AGE))
        {
            gone.push((*entry).clone());
        }
    }
    gone
}
