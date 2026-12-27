//! The entries of a game as its screen shows them, and the thread that waits for the disk in the
//! interface's place.

use std::io::Read;
use std::path::{Path, PathBuf};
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
    Import(FileHandle),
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
    Exported(Result<(), String>),
}

/// One thing after the other, on a thread that ends once the screen is closed.
pub(crate) struct Clerk {
    jobs: Sender<Job>,
    done: Receiver<Did>,
}

impl Clerk {
    /// `timeline`: of the game that is played.
    pub(crate) fn new(timeline: Option<Timeline>, waker: Waker) -> Clerk {
        let (jobs, inbox) = mpsc::channel();
        let (outbox, done) = mpsc::channel();
        let is_played = timeline.is_some();
        std::thread::spawn(move || {
            let mut timeline = timeline;
            for job in inbox {
                for did in work(job, &mut timeline, is_played) {
                    // Nobody is there to be told: the screen was closed.
                    let _ = outbox.send(did);
                }
                waker();
            }
        });
        Clerk { jobs, done }
    }

    pub(crate) fn ask(&self, job: Job) {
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
        Job::Open(..) => Vec::new(),
        Job::Read => vec![read()],
        Job::Import(file) => {
            let before = timeline.list();
            let result = import(timeline, &file);
            let is_it = |listed: &Listed| match (listed, &result) {
                (Listed::Entry(entry), Ok(id)) => entry.id == *id,
                _ => false,
            };
            let was_there = before.iter().any(is_it);
            vec![read(), Did::Imported { result, was_there }]
        }
        Job::Export(id, file) => vec![Did::Exported(export(timeline, &id, &file))],
    }
}

fn import(timeline: &Timeline, file: &FileHandle) -> Result<EntryId, String> {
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
    let save = cartouche_sync::unpack(bytes)?;
    timeline.import(&save).map_err(|error| error.to_string())
}

fn export(timeline: &Timeline, id: &EntryId, file: &FileHandle) -> Result<(), String> {
    // Read first: the file there is replaced only by a save that is whole.
    let save = timeline.export(id).map_err(|error| error.to_string())?;
    let written = match file.path() {
        Some(path) => write(path, &save),
        None => file.write_bytes(&save),
    };
    written.map_err(|error| error.to_string())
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
