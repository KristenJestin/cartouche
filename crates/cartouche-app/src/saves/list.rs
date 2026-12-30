//! The entries of a game as its screen shows them, and the thread that waits for the disk in the
//! interface's place.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cartouche_core::layout::Console;
use cartouche_core::{EntryId, Listed, Timeline};
use cartouche_emu::{Disk, RealDisk};
use rune::{FileHandle, LocalTime, Waker};

use crate::play::{Folders, left, open_saves};
use crate::strings;
use crate::update::Updates;

/// More than any save, zipped or with what some apps add to it: a film picked by mistake is not
/// read whole.
const LARGEST: u64 = 16 << 20;

#[derive(Default)]
pub(crate) struct Rows {
    /// The newest first, by the time of each: the core's order says which one is resumed, and is
    /// not the one of the screen.
    pub all: Vec<Row>,
    /// The name of each day, and how many entries it has.
    pub days: Vec<(String, usize)>,
    /// Where the game goes on from when it is resumed. `None` while it runs.
    pub resumes: Option<EntryId>,
    /// The entry that is open at first.
    opens_on: Option<EntryId>,
    /// There are only snapshots.
    pub should_save: bool,
    /// Why some saves are not in the list yet.
    pub trouble: Option<String>,
}

/// A line of the screen.
pub(crate) enum Line<'a> {
    /// The name of a day, by its rank.
    Day(usize),
    Entry(&'a Row),
}

pub(crate) struct Row {
    pub listed: Listed,
    /// Empty for an unreadable entry.
    pub time: String,
}

impl Row {
    /// What names it on the screen, for ever.
    pub fn key(&self) -> String {
        match &self.listed {
            Listed::Entry(entry) => key_of(&entry.id),
            Listed::Unreadable { file, .. } => format!("unreadable-{file}"),
        }
    }
}

pub(crate) fn key_of(id: &EntryId) -> String {
    format!("entry-{id}")
}

/// When something was made, as the list says it: the day, and the time.
pub(crate) fn moment(time: SystemTime) -> (String, String) {
    let now = SystemTime::now();
    let yesterday = local(now - Duration::from_secs(24 * 3600));
    let at = local(time);
    (strings::day(at, local(now), yesterday), strings::time(at))
}

/// When a game was left, as the home says it.
pub(crate) fn when_played(time: SystemTime, now: SystemTime) -> Vec<String> {
    let yesterday = local(now - Duration::from_secs(24 * 3600));
    strings::last_played_forms(local(time), local(now), yesterday)
}

fn local(time: SystemTime) -> LocalTime {
    let millis = |distance: Duration| i64::try_from(distance.as_millis()).unwrap_or(i64::MAX);
    LocalTime::at(match time.duration_since(UNIX_EPOCH) {
        Ok(after) => millis(after),
        Err(before) => -millis(before.duration()),
    })
}

impl Rows {
    pub(crate) fn read(timeline: &Timeline, is_played: bool) -> Rows {
        let resumes = if is_played {
            None
        } else {
            left(timeline).or_else(|| timeline.current_save().ok().flatten())
        };
        let mut rows = Rows::of(timeline.list(), SystemTime::now());
        rows.opens_on = resumes.clone().or(rows.opens_on);
        Rows {
            resumes,
            should_save: timeline.should_save_in_game(),
            trouble: timeline.trouble(),
            ..rows
        }
    }

    fn of(list: Vec<Listed>, now: SystemTime) -> Rows {
        let today = local(now);
        let yesterday = local(now - Duration::from_secs(24 * 3600));
        // The newest of the core, wherever its time puts it.
        let opens_on = list.iter().find_map(|listed| match listed {
            Listed::Entry(entry) => Some(entry.id.clone()),
            Listed::Unreadable { .. } => None,
        });
        let mut days: Vec<(String, usize)> = Vec::new();
        // Those that say no day are with the entry above, or with the first one that has a day.
        let mut without = 0;
        let mut all = Vec::with_capacity(list.len());
        for listed in by_time(list) {
            let time = match &listed {
                Listed::Entry(entry) => {
                    let at = local(entry.time);
                    let day = strings::day(at, today, yesterday);
                    match days.last_mut() {
                        Some((last, count)) if *last == day => *count += 1,
                        _ => days.push((day, 1 + std::mem::take(&mut without))),
                    }
                    strings::time(at)
                }
                Listed::Unreadable { .. } => {
                    match days.last_mut() {
                        Some((_, count)) => *count += 1,
                        None => without += 1,
                    }
                    String::new()
                }
            };
            all.push(Row { listed, time });
        }
        if without > 0 {
            days.push((strings::UNREADABLE_ENTRY.into(), without));
        }
        Rows {
            all,
            days,
            opens_on,
            ..Rows::default()
        }
    }

    /// How many lines the screen has: the days, and the entries of each under it.
    pub(crate) fn lines(&self) -> usize {
        self.all.len() + self.days.len()
    }

    pub(crate) fn line(&self, at: usize) -> Line<'_> {
        let mut start = 0;
        for (day, (_, count)) in self.days.iter().enumerate() {
            if at == start {
                return Line::Day(day);
            }
            if at <= start + count {
                return Line::Entry(&self.all[at - day - 1]);
            }
            start += count + 1;
        }
        unreachable!("the days hold every entry")
    }

    /// The day an element of the list is under, by its key.
    pub(crate) fn day_of(&self, key: &str) -> Option<usize> {
        if let Some(day) = key.strip_prefix("day-") {
            return day.parse().ok();
        }
        let mut left = self.all.iter().position(|row| row.key() == key)?;
        self.days.iter().position(|(_, count)| {
            let is_in = left < *count;
            left = left.saturating_sub(*count);
            is_in
        })
    }

    pub(crate) fn entry(&self, id: &EntryId) -> Option<&Row> {
        let is_it = |row: &&Row| matches!(&row.listed, Listed::Entry(entry) if entry.id == *id);
        self.all.iter().find(is_it)
    }

    /// Where the player is, or while the game runs the newest that can be read.
    pub(crate) fn opens_on(&self) -> Option<&EntryId> {
        self.opens_on.as_ref()
    }
}

/// From the newest to the oldest, so that each day is there once. Those of the same second stay
/// as the core has them, and one that cannot be read, which says no time, stays with the one it is
/// under, or with the first that says one.
fn by_time(list: Vec<Listed>) -> Vec<Listed> {
    let second = |listed: &Listed| match listed {
        Listed::Entry(entry) => Some(match entry.time.duration_since(UNIX_EPOCH) {
            Ok(after) => i128::from(after.as_secs()),
            Err(before) => -i128::from(before.duration().as_secs()),
        }),
        Listed::Unreadable { .. } => None,
    };
    let mut last = list.iter().find_map(second);
    let mut timed: Vec<_> = list
        .into_iter()
        .map(|listed| {
            last = second(&listed).or(last);
            (last, listed)
        })
        .collect();
    timed.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    timed.into_iter().map(|(_, listed)| listed).collect()
}

pub(crate) enum Job {
    /// Opens the saves of a game that does not run.
    Open(PathBuf, Folders),
    Read,
    /// Read on another thread first.
    Import(FileHandle),
    /// What the file held.
    Add(Result<Vec<u8>, String>),
    /// With what may stop the app before the end.
    Export(EntryId, FileHandle, Option<Updates>),
}

pub(crate) enum Did {
    Opened(Result<(Console, Timeline), String>),
    Read(Rows),
    /// The errors are why, in words.
    Imported {
        result: Result<EntryId, String>,
        /// The list held this save already.
        was_there: bool,
    },
    /// The error is all that is to be said.
    Exported(Result<(), String>),
}

/// One thing after the other, on a thread that ends once the screen is closed. It alone holds the
/// saves: a file the player picked may take any time to answer, and has a thread without them.
pub(crate) struct Clerk {
    jobs: Arc<Sender<Job>>,
    waker: Waker,
    done: Receiver<Did>,
}

impl Clerk {
    /// `timeline`: of the game that is played.
    pub(crate) fn new(timeline: Option<Timeline>, waker: Waker) -> Clerk {
        let (jobs, inbox) = mpsc::channel();
        let (outbox, done) = mpsc::channel();
        let is_played = timeline.is_some();
        let theirs = waker.clone();
        std::thread::spawn(move || {
            let mut timeline = timeline;
            for job in inbox {
                if let (Job::Export(id, file, updates), Some(timeline)) = (&job, &timeline) {
                    let save = timeline.export(id).map_err(|error| error.to_string());
                    let (file, outbox, waker) = (file.clone(), outbox.clone(), theirs.clone());
                    let updates = updates.clone();
                    std::thread::spawn(move || {
                        let hold = updates.as_ref().map(Updates::hold);
                        let done = if matches!(hold, Some(None)) {
                            Err(strings::not_exported(strings::EXPORT_AFTER_UPDATE))
                        } else {
                            export(save, &file)
                        };
                        let _ = outbox.send(Did::Exported(done));
                        waker();
                    });
                    continue;
                }
                for did in work(job, &mut timeline, is_played) {
                    // Nobody is there to be told: the screen was closed.
                    let _ = outbox.send(did);
                }
                theirs();
            }
        });
        let jobs = Arc::new(jobs);
        Clerk { jobs, waker, done }
    }

    pub(crate) fn ask(&self, job: Job) {
        if let Job::Import(file) = job {
            // Closed meanwhile, the screen is not kept by this.
            let (jobs, waker) = (Arc::downgrade(&self.jobs), self.waker.clone());
            std::thread::spawn(move || {
                let save = read_save(&file);
                if let Some(jobs) = jobs.upgrade() {
                    let _ = jobs.send(Job::Add(save));
                }
                waker();
            });
            return;
        }
        let _ = self.jobs.send(job);
    }

    pub(crate) fn take(&self) -> Option<Did> {
        self.done.try_recv().ok()
    }
}

fn work(job: Job, timeline: &mut Option<Timeline>, is_played: bool) -> Vec<Did> {
    if let Job::Open(file, folders) = &job {
        let opened = open_saves(file, folders).map_err(|error| error.to_string());
        *timeline = opened.as_ref().ok().map(|(_, timeline)| timeline.clone());
        let rows = timeline
            .as_ref()
            .map(|it| Did::Read(Rows::read(it, is_played)));
        return [Did::Opened(opened)].into_iter().chain(rows).collect();
    }
    let Some(timeline) = timeline else {
        return Vec::new();
    };
    let read = || Did::Read(Rows::read(timeline, is_played));
    match job {
        // Done elsewhere.
        Job::Open(..) | Job::Import(_) | Job::Export(..) => Vec::new(),
        Job::Read => vec![read()],
        Job::Add(save) => {
            let before = timeline.list();
            let result = save.and_then(|save| {
                let added = timeline.import(&save);
                added.map_err(|error| error.to_string())
            });
            let is_it = |listed: &Listed| match (listed, &result) {
                (Listed::Entry(entry), Ok(id)) => entry.id == *id,
                _ => false,
            };
            let was_there = before.iter().any(is_it);
            vec![read(), Did::Imported { result, was_there }]
        }
    }
}

fn read_save(file: &FileHandle) -> Result<Vec<u8>, String> {
    let too_large = || strings::TOO_LARGE_SAVE.to_owned();
    if file.size().is_some_and(|size| size > LARGEST) {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    let reader = file.reader().map_err(|error| error.to_string())?;
    let read = reader.take(LARGEST + 1).read_to_end(&mut bytes);
    read.map_err(|error| error.to_string())?;
    if bytes.len() as u64 > LARGEST {
        return Err(too_large());
    }
    cartouche_sync::unpack(bytes)
}

fn export(save: Result<Vec<u8>, String>, file: &FileHandle) -> Result<(), String> {
    // Read first: a save that cannot be read touches no file.
    let save = save.map_err(|why| strings::not_exported(&why))?;
    match file.path() {
        Some(path) => write(path, &save).map_err(|error| strings::not_exported(&error.to_string())),
        // On Android: what the file held goes away as the writing begins.
        None => {
            let written = file.write_bytes(&save);
            written.map_err(|error| strings::half_exported(&error.to_string()))
        }
    }
}

fn write(path: &Path, save: &[u8]) -> std::io::Result<()> {
    RealDisk.write_atomic(path, save)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cartouche_core::Received;
    use cartouche_emu::System;

    fn unreadable(order: u64) -> Listed {
        Listed::Unreadable {
            order,
            file: format!("{order:08}-x.zip"),
            why: "it is damaged".into(),
        }
    }

    const DAY: Duration = Duration::from_secs(24 * 3600);

    /// The saves of a game, with nothing in them yet.
    fn saves() -> (tempfile::TempDir, Timeline) {
        let folder = tempfile::tempdir().unwrap();
        let timeline = Timeline::open(folder.path(), System::Gba).unwrap();
        (folder, timeline)
    }

    /// An entry made on this device, now.
    fn made_here(timeline: &Timeline, byte: u8) -> EntryId {
        timeline.import(&[byte; 512]).unwrap()
    }

    fn received(timeline: &Timeline, n: u8, time: SystemTime) -> EntryId {
        let id = EntryId::parse(&format!("{n:032x}")).unwrap();
        let save = Received {
            id: id.clone(),
            from: "Living room".into(),
            time,
            save: vec![n; 512],
        };
        timeline.receive(save).unwrap();
        id
    }

    fn ids(rows: &Rows) -> Vec<EntryId> {
        let ids = rows.all.iter().filter_map(|row| match &row.listed {
            Listed::Entry(entry) => Some(entry.id.clone()),
            Listed::Unreadable { .. } => None,
        });
        ids.collect()
    }

    /// Each day is there once, the newest first.
    fn days_are(rows: &Rows, times: &[SystemTime], now: SystemTime) {
        let yesterday = local(now - DAY);
        let name = |time: &SystemTime| strings::day(local(*time), local(now), yesterday);
        let mut named: Vec<(String, usize)> = Vec::new();
        for day in times.iter().map(name) {
            match named.last_mut() {
                Some((last, count)) if *last == day => *count += 1,
                _ => named.push((day, 1)),
            }
        }
        assert_eq!(rows.days, named);
        let mut once: Vec<&String> = rows.days.iter().map(|(day, _)| day).collect();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), rows.days.len(), "{:?}", rows.days);
    }

    #[test]
    fn entries_made_here_then_older_and_newer_ones_received_show_each_day_once_in_order() {
        let (_folder, timeline) = saves();
        let here = made_here(&timeline, 0xaa);
        let now = SystemTime::now();
        let older = received(&timeline, 1, now - 3 * DAY);
        let newer = received(&timeline, 2, now + 3 * DAY);
        let same_day = received(&timeline, 3, now - 3 * DAY + Duration::from_secs(1));
        let later = now + 3 * DAY;
        let rows = Rows::of(timeline.list(), later);
        assert_eq!(ids(&rows), [newer, here, same_day, older]);
        let times: Vec<_> = [3, 0].map(|days| now + days * DAY).into();
        let times = [
            times,
            vec![now - 3 * DAY + Duration::from_secs(1), now - 3 * DAY],
        ]
        .concat();
        days_are(&rows, &times, later);
    }

    #[test]
    fn a_clock_set_back_between_two_entries_leaves_both_there_from_the_newest_to_the_oldest() {
        let (_folder, timeline) = saves();
        let before = made_here(&timeline, 0xaa);
        // Added after it, and dated before.
        let after = received(&timeline, 1, SystemTime::now() - 10 * DAY);
        let list = timeline.list();
        let rows = Rows::of(list, SystemTime::now());
        assert_eq!(ids(&rows), [before, after.clone()]);
        // What the core has as the newest is still what the screen opens on.
        assert_eq!(rows.opens_on(), Some(&after));
    }

    #[test]
    fn entries_of_the_same_second_keep_the_order_of_the_core() {
        let (_folder, timeline) = saves();
        // Saves of another device take their place by their dates, to the millisecond: the second
        // one is made before the first, and is under it.
        let second = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let first = received(&timeline, 1, second + Duration::from_millis(100));
        let here = made_here(&timeline, 0xaa);
        let last = received(&timeline, 2, second + Duration::from_millis(900));
        let rows = Rows::of(timeline.list(), SystemTime::now());
        assert_eq!(ids(&rows), [here, last, first]);
    }

    #[test]
    fn an_entry_that_cannot_be_read_keeps_its_place_beside_its_neighbour_and_says_so() {
        let (_folder, timeline) = saves();
        let now = SystemTime::now();
        let old = received(&timeline, 1, now - 3 * DAY);
        let new = received(&timeline, 2, now);
        let mut list = timeline.list();
        // Under the newer one in the order of the core.
        list.insert(1, unreadable(9));
        list.swap(0, 2);
        // The core now has: the old one, the unreadable one, the new one.
        let rows = Rows::of(list, now);
        let keys: Vec<_> = rows.all.iter().map(Row::key).collect();
        let unread = "unreadable-00000009-x.zip".to_owned();
        assert_eq!(keys, [key_of(&new), key_of(&old), unread]);
        assert_eq!(
            rows.days
                .iter()
                .map(|(_, count)| *count)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(rows.day_of(&keys[2]), Some(1));
    }

    #[test]
    fn unreadable_entries_alone_have_a_line_each() {
        let rows = Rows::of(vec![unreadable(2), unreadable(1)], SystemTime::now());
        assert_eq!(rows.all.len(), 2);
        assert_eq!(rows.days.iter().map(|(_, count)| count).sum::<usize>(), 2);
        assert_ne!(rows.all[0].key(), rows.all[1].key());
    }
}
