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

/// More than any save, zipped or with what some apps add to it: a film picked by mistake is not
/// read whole.
const LARGEST: u64 = 16 << 20;

#[derive(Default)]
pub(crate) struct Rows {
    /// The newest first.
    pub all: Vec<Row>,
    /// The name of each day, and how many entries it has.
    pub days: Vec<(String, usize)>,
    /// Where the game goes on from when it is resumed. `None` while it runs.
    pub resumes: Option<EntryId>,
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
pub(crate) fn when_left(time: SystemTime, now: SystemTime) -> String {
    let yesterday = local(now - Duration::from_secs(24 * 3600));
    strings::last_played(local(time), local(now), yesterday)
}

fn local(time: SystemTime) -> LocalTime {
    let millis = |distance: Duration| i64::try_from(distance.as_millis()).unwrap_or(i64::MAX);
    LocalTime::at(match time.duration_since(UNIX_EPOCH) {
        Ok(after) => millis(after),
        Err(before) => -millis(before.duration()),
    })
}

impl Rows {
    fn read(timeline: &Timeline, is_played: bool) -> Rows {
        let resumes = if is_played {
            None
        } else {
            left(timeline).or_else(|| timeline.current_save().ok().flatten())
        };
        Rows {
            resumes,
            should_save: timeline.should_save_in_game(),
            trouble: timeline.trouble(),
            ..Rows::of(timeline.list(), SystemTime::now())
        }
    }

    fn of(list: Vec<Listed>, now: SystemTime) -> Rows {
        let today = local(now);
        let yesterday = local(now - Duration::from_secs(24 * 3600));
        let mut days: Vec<(String, usize)> = Vec::new();
        // Those that say no day are with the entry above, or with the first one that has a day.
        let mut without = 0;
        let mut all = Vec::with_capacity(list.len());
        for listed in list {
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

    /// The newest that can be read.
    pub(crate) fn first(&self) -> Option<&EntryId> {
        self.all.iter().find_map(|row| match &row.listed {
            Listed::Entry(entry) => Some(&entry.id),
            Listed::Unreadable { .. } => None,
        })
    }
}

pub(crate) enum Job {
    /// Opens the saves of a game that does not run.
    Open(PathBuf, Folders),
    Read,
    /// Read on another thread first.
    Import(FileHandle),
    /// What the file held.
    Add(Result<Vec<u8>, String>),
    Export(EntryId, FileHandle),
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
                if let (Job::Export(id, file), Some(timeline)) = (&job, &timeline) {
                    let save = timeline.export(id).map_err(|error| error.to_string());
                    let (file, outbox, waker) = (file.clone(), outbox.clone(), theirs.clone());
                    std::thread::spawn(move || {
                        let _ = outbox.send(Did::Exported(export(save, &file)));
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

    fn unreadable(order: u64) -> Listed {
        Listed::Unreadable {
            order,
            file: format!("{order:08}-x.zip"),
            why: "it is damaged".into(),
        }
    }

    #[test]
    fn unreadable_entries_alone_have_a_line_each() {
        let rows = Rows::of(vec![unreadable(2), unreadable(1)], SystemTime::now());
        assert_eq!(rows.all.len(), 2);
        assert_eq!(rows.days.iter().map(|(_, count)| count).sum::<usize>(), 2);
        assert_ne!(rows.all[0].key(), rows.all[1].key());
    }
}
