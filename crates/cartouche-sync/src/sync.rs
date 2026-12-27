use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cartouche_core::{Cause, Entry, EntryId, Kind, Listed, Received, Timeline};
use cartouche_emu::{Disk, RealDisk};
use cartouche_library::{Error as SourceError, Key, NewSave, Save, SaveId, Source};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::state::{Failed, Fate, READER, State, There, turn};
use crate::unpack::unpack;

const FILE: &str = "sync.json";
/// How many saves in a row may fail before the server is left alone.
const FAILED_IN_A_ROW: usize = 3;

/// Shares the saves of one game with one server.
pub struct Sync {
    timeline: Timeline,
    file: PathBuf,
    /// What the file holds.
    state: Mutex<State>,
    now: Mutex<Now>,
    /// Held during a whole run: one at a time.
    disk: Mutex<Box<dyn Disk>>,
}

#[derive(Default)]
struct Now {
    doing: Doing,
    trouble: Option<Error>,
}

/// Enough for a small line under a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub doing: Doing,
    /// How many saves of this device are not on the server yet, those of `refused` left out.
    pub waiting: usize,
    /// Those the server did not take, the oldest first. They are here, and tried again after the
    /// others.
    pub refused: Vec<Unsent>,
    /// The saves of the server that made no entry, the oldest first.
    pub passed_over: Vec<PassedOver>,
    /// What stopped the last run, if anything did.
    pub trouble: Option<Error>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    #[default]
    Nothing,
    Looking,
    /// How many are left, the one on its way included.
    Receiving(usize),
    /// Likewise.
    Sending(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsent {
    pub entry: EntryId,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassedOver {
    /// To be shown, never a path.
    pub name: String,
    pub made: SystemTime,
    pub why: String,
    /// Whether the next run tries again: it could not be fetched, rather than not be read.
    pub again: bool,
}

/// What a whole run did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// New entries.
    pub received: usize,
    pub sent: usize,
}

/// A save of the server that is later than what this device has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newer {
    /// To go back to, or to start from. `None` while it is not here yet.
    pub entry: Option<EntryId>,
    pub made: SystemTime,
    /// The device or the app it comes from.
    pub from: String,
}

impl Sync {
    /// `folder` is made if needed, and belongs to one game and one server: with another server, or
    /// another player there, give another one, or what was sent to the first is never sent to the
    /// second.
    pub fn open(timeline: &Timeline, folder: &Path) -> Sync {
        Sync::open_on(timeline, folder, Box::new(RealDisk))
    }

    pub(crate) fn open_on(timeline: &Timeline, folder: &Path, disk: Box<dyn Disk>) -> Sync {
        let file = folder.join(FILE);
        Sync {
            timeline: timeline.clone(),
            state: Mutex::new(State::read(&file)),
            file,
            now: Mutex::default(),
            disk: Mutex::new(disk),
        }
    }

    /// Brings what is there, then sends what waits. `game` is what the source calls it.
    ///
    /// It waits for the network, for a run already going on, and for the disk: call it from a thread
    /// of its own. The game may be running. `on_change` is called whenever [`Sync::status`] changed,
    /// from this thread, and must not call `run`.
    pub fn run(
        &self,
        source: &dyn Source,
        game: &Key,
        on_change: &dyn Fn(),
    ) -> Result<Done, Error> {
        let mut disk = lock(&self.disk);
        let mut run = Run {
            sync: self,
            disk: &mut **disk,
            source,
            game,
            on_change,
        };
        let done = run.whole();
        *lock(&self.now) = Now {
            doing: Doing::Nothing,
            trouble: done.clone().err(),
        };
        on_change();
        done
    }

    /// Waits neither for the network nor for the disk.
    pub fn status(&self) -> Status {
        let ours = self.ours();
        let state = lock(&self.state);
        let mut waiting = 0;
        let mut refused = Vec::new();
        for entry in ours {
            let id = save_id(&entry.id);
            match state.unsent.get(&id) {
                _ if state.sent.contains(&id) => {}
                Some(failed) if failed.is_late() => refused.push(Unsent {
                    entry: entry.id,
                    why: failed.why.clone(),
                }),
                _ => waiting += 1,
            }
        }
        let mut passed_over: Vec<_> = state.there.values().filter_map(passed_over).collect();
        drop(state);
        passed_over.sort_by_key(|passed| passed.made);
        let now = lock(&self.now);
        Status {
            doing: now.doing,
            waiting,
            refused,
            passed_over,
            trouble: now.trouble.clone(),
        }
    }

    /// The newest save of the server, as the last run saw it, when it is later than what the game
    /// would start from and than anything it saved here. To be offered before the game starts:
    /// nothing starts from it by itself. It reads the disk, and asks nothing of the network.
    ///
    /// The clocks of two devices differ, so this may be wrong: that is why it is only an offer. It is
    /// not made again once the game has saved here after the save was seen.
    pub fn newer(&self) -> Result<Option<Newer>, Error> {
        let current = self.timeline.current_save()?;
        let entries = self.entries();
        let find = |id: &EntryId| entries.iter().find(|entry| entry.id == *id);
        let current = current.as_ref().and_then(find);
        let last = entries.iter().rev().find(|entry| entry.from.is_none());

        let state = lock(&self.state);
        let can_be_used =
            |there: &&There| there.listed && !matches!(there.fate, Fate::Passed { .. });
        let there = state.there.values().filter(can_be_used);
        let Some(newest) = there.max_by_key(|there| there.made) else {
            return Ok(None);
        };
        let entry = match &newest.fate {
            Fate::Here(id) | Fate::Ours(id) => entry_id(id).as_ref().and_then(find),
            _ => None,
        };
        let is_the_same = current
            .zip(entry)
            .is_some_and(|(current, entry)| current.sha256 == entry.sha256);
        let mut here = current.into_iter().chain(last);
        if is_the_same
            || here.any(|entry| seconds(entry.time) >= newest.made)
            || last.is_some_and(|last| last.order > newest.after)
        {
            return Ok(None);
        }
        Ok(Some(Newer {
            entry: entry.map(|entry| entry.id.clone()),
            made: time(newest.made),
            from: newest.from.clone(),
        }))
    }

    /// Every save that can be read, the oldest first.
    fn entries(&self) -> Vec<Entry> {
        let list = self.timeline.list().into_iter().rev();
        list.filter_map(|listed| match listed {
            Listed::Entry(entry) if entry.kind == Kind::Save => Some(entry),
            _ => None,
        })
        .collect()
    }

    /// What this device sends, in order.
    fn ours(&self) -> Vec<Entry> {
        let mut entries = self.entries();
        entries.retain(is_ours);
        entries
    }
}

/// One run, which alone writes the state.
struct Run<'a> {
    sync: &'a Sync,
    disk: &'a mut dyn Disk,
    source: &'a dyn Source,
    game: &'a Key,
    on_change: &'a dyn Fn(),
}

impl Run<'_> {
    fn whole(&mut self) -> Result<Done, Error> {
        self.now(Doing::Looking);
        let saves = self.source.saves(self.game)?;
        self.take(&saves)?;
        let mut done = Done::default();
        let failed = self.receive(saves, &mut done)?;
        // Saves that cannot be fetched must not keep those of this device from leaving.
        self.send(&mut done)?;
        failed.map_or(Ok(done), |error| Err(error.into()))
    }

    fn now(&self, doing: Doing) {
        lock(&self.sync.now).doing = doing;
        (self.on_change)();
    }

    /// The state changes once the file has.
    fn change(&mut self, change: impl FnOnce(&mut State)) -> Result<(), Error> {
        let mut next = lock(&self.sync.state).clone();
        change(&mut next);
        if next == *lock(&self.sync.state) {
            return Ok(());
        }
        if let Some(folder) = self.sync.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let bytes = serde_json::to_vec(&next).map_err(std::io::Error::from)?;
        self.disk.write_atomic(&self.sync.file, &bytes)?;
        *lock(&self.sync.state) = next;
        Ok(())
    }

    /// Compares the list of the server with what is known.
    fn take(&mut self, saves: &[Save]) -> Result<(), Error> {
        let entries = self.sync.entries();
        let after = newest_order(&self.sync.timeline);
        let holder = |id: &SaveId| entries.iter().find(|entry| save_id(&entry.id) == *id);
        self.change(|state| {
            for there in state.there.values_mut() {
                there.listed = false;
            }
            for save in saves {
                let there = state
                    .there
                    .entry(save.key)
                    .or_insert_with(|| seen(save, after, Fate::New));
                there.listed = true;
                let is_done = match &there.fate {
                    // An entry that was lost or damaged comes back from the server.
                    Fate::Here(id) | Fate::Ours(id) => holder(id).is_some(),
                    Fate::Passed { reader, .. } => *reader == READER,
                    Fate::New | Fate::Failed(_) => false,
                };
                if is_done {
                    continue;
                }
                there.fate = match save.id.as_ref().and_then(holder) {
                    // The app was stopped before it could note it.
                    Some(entry) if entry.from.is_none() => {
                        let id = save_id(&entry.id);
                        state.sent.insert(id);
                        state.unsent.remove(&id);
                        Fate::Ours(id)
                    }
                    Some(entry) => Fate::Here(save_id(&entry.id)),
                    None => match &there.fate {
                        Fate::Failed(failed) => Fate::Failed(failed.clone()),
                        _ => Fate::New,
                    },
                };
            }
        })
    }

    /// Gives back what made it stop before the end, when that says nothing of the connection.
    fn receive(
        &mut self,
        mut saves: Vec<Save>,
        done: &mut Done,
    ) -> Result<Option<SourceError>, Error> {
        {
            let state = lock(&self.sync.state);
            let fate = |save: &Save| state.there.get(&save.key).map(|there| &there.fate);
            saves.retain(|save| matches!(fate(save), Some(Fate::New | Fate::Failed(_))));
            // The oldest first: the timeline shows them as they arrive.
            saves.sort_by_key(|save| (turn(fate(save).and_then(failed)), save.made, save.key));
            saves.dedup_by_key(|save| save.key);
        }
        let mut in_a_row = 0;
        for (n, save) in saves.iter().enumerate() {
            self.now(Doing::Receiving(saves.len() - n));
            let error = match self.source.save(self.game, &save.key) {
                Ok(bytes) => {
                    in_a_row = 0;
                    let fate = self.keep(save, bytes, done)?;
                    self.set_fate(save, fate)?;
                    continue;
                }
                Err(error) => error,
            };
            let at_fault = match &error {
                SourceError::TooLarge => {
                    self.set_fate(save, passed(error.to_string()))?;
                    continue;
                }
                SourceError::Offline | SourceError::Cut => false,
                SourceError::Unavailable
                | SourceError::Nonsense(_)
                | SourceError::NotFound
                | SourceError::WrongFile
                | SourceError::Refused => true,
                _ => return Err(error.into()),
            };
            let next = {
                let state = lock(&self.sync.state);
                let before = state.there.get(&save.key);
                let before = before.and_then(|there| failed(&there.fate));
                Failed::after(before, at_fault, error.to_string())
            };
            let is_late = next.is_late();
            self.set_fate(save, Fate::Failed(next))?;
            if !is_late {
                return Err(error.into());
            }
            in_a_row += 1;
            if in_a_row == FAILED_IN_A_ROW {
                return Ok(Some(error));
            }
        }
        Ok(None)
    }

    fn set_fate(&mut self, save: &Save, fate: Fate) -> Result<(), Error> {
        self.change(|state| {
            if let Some(there) = state.there.get_mut(&save.key) {
                there.fate = fate;
            }
        })
    }

    /// Makes an entry of a save of the server, unless it has one or cannot have any.
    fn keep(&self, save: &Save, bytes: Vec<u8>, done: &mut Done) -> Result<Fate, Error> {
        let bytes = match unpack(bytes) {
            Ok(bytes) => bytes,
            Err(why) => return Ok(passed(why)),
        };
        let sha256 = hexadecimal(&Sha256::digest(&bytes));
        let ours = self.sync.ours();
        // With an id, it says itself that it is another save than those before the last one.
        let known = if save.id.is_some() { 1 } else { ours.len() };
        let same = ours.iter().rev().take(known).find(|e| e.sha256 == sha256);
        if let Some(entry) = same {
            return Ok(Fate::Here(save_id(&entry.id)));
        }
        let id = save
            .id
            .and_then(|id| entry_id(&id))
            .unwrap_or_else(|| id_of(&sha256, save.made));
        let received = Received {
            id: id.clone(),
            from: origin(save),
            time: save.made,
            save: bytes,
        };
        match self.sync.timeline.receive(received) {
            Ok(()) => {
                done.received += 1;
                Ok(Fate::Here(save_id(&id)))
            }
            Err(error @ cartouche_core::Error::WrongSize { .. }) => Ok(passed(error.to_string())),
            Err(error) => Err(error.into()),
        }
    }

    fn send(&mut self, done: &mut Done) -> Result<(), Error> {
        let mut tried = HashSet::new();
        let mut in_a_row = 0;
        // Looked for again each time: the game may be saving meanwhile.
        while let Some((entry, left)) = self.next(&tried) {
            let id = save_id(&entry.id);
            tried.insert(id);
            self.now(Doing::Sending(left));
            let bytes = match self.sync.timeline.export(&entry.id) {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.unsent(id, true, error.to_string())?;
                    continue;
                }
            };
            let new = NewSave {
                id,
                bytes: &bytes,
                made: entry.time,
            };
            let error = match self.source.send_save(self.game, &new) {
                Ok(save) => {
                    in_a_row = 0;
                    done.sent += 1;
                    let after = newest_order(&self.sync.timeline);
                    self.change(|state| {
                        state.sent.insert(id);
                        state.unsent.remove(&id);
                        let there = state.there.entry(save.key);
                        let there = there.or_insert_with(|| seen(&save, after, Fate::New));
                        there.listed = true;
                        // The server may answer with the same save of another device.
                        if !matches!(there.fate, Fate::Here(_)) {
                            there.fate = Fate::Ours(id);
                        }
                    })?;
                    continue;
                }
                Err(error) => error,
            };
            let at_fault = match &error {
                SourceError::Refused | SourceError::Conflict | SourceError::TooLarge => true,
                // The list has just come: it may be this save that breaks something.
                SourceError::Offline
                | SourceError::Cut
                | SourceError::Unavailable
                | SourceError::Nonsense(_) => false,
                _ => return Err(error.into()),
            };
            let is_late = self.unsent(id, at_fault, error.to_string())?;
            in_a_row += 1;
            if !is_late || in_a_row == FAILED_IN_A_ROW {
                return Err(error.into());
            }
        }
        Ok(())
    }

    /// The next entry to send, and how many there are with it.
    fn next(&self, tried: &HashSet<SaveId>) -> Option<(Entry, usize)> {
        let mut ours = self.sync.ours();
        let state = lock(&self.sync.state);
        ours.retain(|entry| {
            let id = save_id(&entry.id);
            !state.sent.contains(&id) && !tried.contains(&id)
        });
        let left = ours.len();
        let turn = |entry: &Entry| turn(state.unsent.get(&save_id(&entry.id)));
        let next = ours
            .into_iter()
            .min_by_key(|entry| (turn(entry), entry.order))?;
        Some((next, left))
    }

    /// Notes that a save could not be sent, and says whether the others now go before it.
    fn unsent(&mut self, id: SaveId, at_fault: bool, why: String) -> Result<bool, Error> {
        let next = Failed::after(lock(&self.sync.state).unsent.get(&id), at_fault, why);
        let is_late = next.is_late();
        self.change(|state| {
            state.unsent.insert(id, next);
        })?;
        Ok(is_late)
    }
}

fn is_ours(entry: &Entry) -> bool {
    entry.kind == Kind::Save && entry.cause == Cause::Saved && entry.from.is_none()
}

fn newest_order(timeline: &Timeline) -> u64 {
    match timeline.list().first() {
        Some(Listed::Entry(entry)) => entry.order,
        Some(Listed::Unreadable { order, .. }) => *order,
        None => 0,
    }
}

fn seen(save: &Save, after: u64, fate: Fate) -> There {
    There {
        name: save.file_name.clone(),
        from: origin(save),
        made: seconds(save.made),
        listed: true,
        after,
        fate,
    }
}

fn failed(fate: &Fate) -> Option<&Failed> {
    match fate {
        Fate::Failed(failed) => Some(failed),
        _ => None,
    }
}

fn passed(why: String) -> Fate {
    Fate::Passed {
        why,
        reader: READER,
    }
}

fn passed_over(there: &There) -> Option<PassedOver> {
    let (why, again) = match &there.fate {
        Fate::Passed { why, .. } => (why, false),
        Fate::Failed(failed) => (&failed.why, true),
        _ => return None,
    };
    there.listed.then(|| PassedOver {
        name: there.name.clone(),
        made: time(there.made),
        why: why.clone(),
        again,
    })
}

/// The device and the app a save comes from, as far as the server knows them.
fn origin(save: &Save) -> String {
    let known = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    match (known(&save.origin), known(&save.emulator)) {
        (Some(device), Some(app)) => format!("{device} ({app})"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => save.file_name.clone(),
    }
}

/// The id of a save that has none, the same on every device. It is not made from what the server
/// calls it, which changes when the server reads its files again.
fn id_of(sha256: &str, made: SystemTime) -> EntryId {
    let whole = Sha256::digest(format!("{sha256} {}", seconds(made)));
    EntryId::parse(&hexadecimal(&whole[..16])).expect("half a sha256 is an id")
}

/// The timeline and the library do not know each other: the same id has a type in each.
fn save_id(id: &EntryId) -> SaveId {
    id.to_string().parse().expect("both are 32 digits")
}

fn entry_id(id: &SaveId) -> Option<EntryId> {
    EntryId::parse(&id.to_string())
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// As precise as a server keeps it.
fn seconds(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

fn time(seconds: u64) -> SystemTime {
    let time = UNIX_EPOCH.checked_add(Duration::from_secs(seconds));
    time.unwrap_or(UNIX_EPOCH)
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
