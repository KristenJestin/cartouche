//! Which automatic snapshots go away as they get old.
//!
//! A *line* is what is played without going back, resetting, or starting from anywhere but where
//! the game was left. Along one line a snapshot holds all the progress of the ones before: those may
//! go. The last one of a line is the only copy of where it led, and stays much longer.
//!
//! # A clock that jumps
//!
//! Nothing but dates says how long ago an entry was made, and any of them may be wrong. Every doubt
//! keeps an entry:
//!
//! - an entry dated after a newer one is not believed: it counts as made when the newer one was. A
//!   clock that goes away and comes back, as often as it likes, has then not moved;
//! - more than eight days between two entries is a game left alone, or a clock put right or wrong. It
//!   counts for four days. For nothing when an entry before it is dated after it began: the clock had
//!   gone back, and only came back. For an entry made between, one such gap may still be a clock put
//!   right, and another one a clock put wrong since: together they fit in the margin below;
//! - a clock put forward by less than that looks just like days of play: the end of a line stays
//!   that much longer.
//!
//! What no date can tell is a clock put forward a few days, again and again, and never back. And when
//! the clock begins with the same day at each start, all ends of lines stay, but the last snapshot of
//! each day may not.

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
/// More than this between two entries is not believed. A game played once a week is.
const STEP: Duration = Duration::from_secs(8 * DAY);
/// What it counts for: two of them are no more than what a clock put forward may add.
const LONG: Duration = Duration::from_secs(4 * DAY);
/// The end of a line is kept until it is older than both. The age is sixty days, and what a clock
/// put forward adds.
const END_NEWEST: usize = 30;
const END_AGE: Duration = Duration::from_secs(60 * DAY + STEP.as_secs());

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
/// The present time is not asked for: a clock that is wrong now makes nothing look old.
pub(super) fn too_many(entries: &[&Entry], loaded: Option<&EntryId>) -> Vec<Entry> {
    let mut gone = Vec::new();
    let mut emulators = HashSet::new();
    let mut lines = HashSet::new();
    let mut seen = 0;
    let mut age = Duration::ZERO;
    // When each long gap that counts began, the oldest last.
    let mut long: Vec<SystemTime> = Vec::new();
    // The earliest date from here to the newest entry: nothing here was made later than that.
    let mut clock: Option<SystemTime> = None;
    // The days so far, by that clock, and the last of them.
    let mut days = 0;
    let mut last_day = None;
    // The dates of the newer snapshot, and of the newer one that is past the days.
    let mut newer: Option<SystemTime> = None;
    let mut newer_month: Option<SystemTime> = None;
    for entry in entries.iter().rev() {
        // The clock of another device says nothing here.
        if entry.from.is_none() {
            while long.pop_if(|began| *began < entry.time).is_some() {}
            let time = clock.map_or(entry.time, |later| later.min(entry.time));
            let gap = clock.and_then(|later| later.duration_since(time).ok());
            match gap.unwrap_or_default() {
                gap if gap > STEP => long.push(time),
                gap => age += gap,
            }
            clock = Some(time);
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
        let this_day = clock.map(day);
        if last_day != this_day {
            days += 1;
            last_day = this_day;
        }
        // Dated after the newer one, it may be of any day.
        let apart = |newer: Option<SystemTime>, unit: i64| {
            let of = |time| day(time).div_euclid(unit);
            newer.is_none_or(|newer| entry.time > newer || of(entry.time) != of(newer))
        };
        let first_of_its_time = if days <= DAYS {
            apart(newer.replace(entry.time), 1)
        } else {
            apart(newer_month.replace(entry.time), MONTH)
        };
        let age = age + LONG * u32::try_from(long.len()).unwrap_or(u32::MAX);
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
