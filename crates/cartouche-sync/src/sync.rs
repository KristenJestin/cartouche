use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cartouche_core::{Cause, Entry, EntryId, Kind, Listed, Plays, Received, Timeline};
use cartouche_emu::{Disk, RealDisk};
use cartouche_library::{Error as SourceError, Key, NewSave, Save, SaveId, SaveKey, Source};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::state::{Answers, Failed, Fate, First, READER, State, There, turn};
use crate::unpack::unpack;

mod moments;

const FILE: &str = "sync.json";
const ANSWERS: &str = "answers.json";
/// How many saves in a row may fail before the server is left alone.
const FAILED_IN_A_ROW: usize = 3;

/// Shares the saves of one game with one server.
pub struct Sync {
    timeline: Timeline,
    file: PathBuf,
    /// What the player answered: a file of its own, since a run alone writes the other.
    answers: PathBuf,
    /// Whether an entry made here may be sent to this server.
    may_leave: MayLeave,
    /// `None`: the snapshots are not shared.
    plays: Option<Plays>,
    /// What the file holds.
    state: Mutex<State>,
    now: Mutex<Now>,
    /// Held during a whole run: one at a time.
    disk: Mutex<Box<dyn Disk>>,
}

type MayLeave = Box<dyn Fn(&Entry) -> bool + Send + std::marker::Sync>;

#[derive(Default)]
struct Now {
    doing: Doing,
    trouble: Option<Error>,
    /// Which snapshots the server has is still to be asked.
    is_unlisted: bool,
    /// The snapshots this run may still fetch.
    coming: HashSet<SaveKey>,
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
    /// How many saves the game may not have finished, since its last finished one. They never leave.
    pub unfinished: usize,
    /// How many saves are not on the server, as the last run saw it, and will not be sent: those
    /// that were removed from it, those that were imported, and those that came from another
    /// server, or were made for one.
    pub only_here: usize,
    /// The saves of the server that made no entry, the oldest first.
    pub passed_over: Vec<PassedOver>,
    /// The newest of them, when it is later than all the saves of the server that could be read.
    pub unread: Option<PassedOver>,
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

/// A save of the server that is later than what this device has, or the newest one there as long
/// as the player never answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newer {
    /// To go back to, or to start from. `None` while it is not here yet.
    pub entry: Option<EntryId>,
    pub made: SystemTime,
    /// The device or the app it comes from.
    pub from: String,
    /// The player never answered: it may be older than what is here.
    pub is_first: bool,
    /// A more recent one cannot be read: see [`Status::unread`].
    pub has_unread: bool,
    /// It is a snapshot, which goes on from that very moment, with the newest save in it.
    pub is_moment: bool,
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
            answers: folder.join(ANSWERS),
            may_leave: Box::new(|_| true),
            plays: None,
            now: Mutex::default(),
            disk: Mutex::new(disk),
        }
    }

    /// Sends only the entries that `may_leave`, which is asked each time: the others stay here, as
    /// those made for another player.
    pub fn sending(
        self,
        may_leave: impl Fn(&Entry) -> bool + Send + std::marker::Sync + 'static,
    ) -> Sync {
        Sync {
            may_leave: Box::new(may_leave),
            ..self
        }
    }

    /// Shares the snapshots too: those that load in what `plays` the game here.
    pub fn with_moments(self, plays: Plays) -> Sync {
        Sync {
            plays: Some(plays),
            ..self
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
            moments: None,
            tried: HashSet::new(),
            lists_early: false,
        };
        let done = run.whole();
        *lock(&self.now) = Now {
            doing: Doing::Nothing,
            trouble: done.clone().err(),
            ..Now::default()
        };
        on_change();
        done
    }

    /// Waits neither for the network nor for the disk.
    pub fn status(&self) -> Status {
        let entries = self.entries();
        let state = lock(&self.state);
        let there = there_now(&state, &entries);
        let (mut waiting, mut unfinished, mut only_here) = (0, 0, 0);
        let mut refused = Vec::new();
        for entry in &entries {
            let id = save_id(&entry.id);
            if entry.cause == Cause::Unfinished {
                unfinished += 1;
            } else if !self.waits(entry, &state, &there) {
                only_here += usize::from(!there.contains(&*entry.sha256));
            } else if let Some(failed) = state.unsent.get(&id).filter(|f| f.is_late()) {
                refused.push(Unsent {
                    entry: entry.id.clone(),
                    why: failed.why.clone(),
                });
            } else {
                waiting += 1;
            }
            if is_ours(entry) {
                unfinished = 0;
            }
        }
        let mut passed_over: Vec<_> = state.there.values().filter_map(passed_over).collect();
        let unread = unread(&state);
        drop(state);
        passed_over.sort_by_key(|passed| passed.made);
        let now = lock(&self.now);
        Status {
            doing: now.doing,
            waiting,
            refused,
            unfinished,
            only_here,
            passed_over,
            unread,
            trouble: now.trouble.clone(),
        }
    }

    /// The newest save of the server, as the last run saw it, when it is later than what the game
    /// would start from and than anything it saved here. To be offered before the game starts:
    /// nothing starts from it by itself. It reads the disk, and asks nothing of the network.
    ///
    /// The clocks of two devices differ, so this may be wrong: that is why it is only an offer. It is
    /// not made again once the game has saved here after the save was seen, nor after
    /// [`Sync::stay`].
    ///
    /// Until the first answer it is the newest save of the server, whatever is here: a game that
    /// was opened from nothing, and saved by itself, says nothing of weeks of play elsewhere.
    ///
    /// When a snapshot of the server goes with that save, or with the one that is here, and is later
    /// than all this device made, it is offered instead.
    pub fn newer(&self) -> Result<Option<Newer>, Error> {
        let answers = Answers::read(&self.answers);
        let save = self.newer_save(&answers)?;
        self.or_moment(save, &answers)
    }

    fn newer_save(&self, answers: &Answers) -> Result<Option<Newer>, Error> {
        let news = match answers.first {
            None => self.first_news()?,
            Some(_) => self.news(answers)?,
        };
        let newest = news.found.into_iter().max_by_key(|(there, _)| there.made);
        let Some((there, entry)) = newest else {
            return Ok(None);
        };
        if entry.as_ref().map(|entry| &entry.sha256) == news.current.as_ref() && entry.is_some() {
            return Ok(None);
        }
        Ok(Some(Newer {
            entry: entry.map(|entry| entry.id),
            made: time(there.made),
            from: there.from,
            is_first: answers.first.is_none(),
            has_unread: unread(&lock(&self.state)).is_some(),
            is_moment: false,
        }))
    }

    /// Whether the player ever said from where this game goes on: from a save of the server
    /// ([`Sync::played_from`]), or from what is here ([`Sync::stay`]).
    pub fn is_answered(&self) -> bool {
        Answers::read(&self.answers).first.is_some()
    }

    /// The game was started from this entry, or went back to it. What came from the server is an
    /// answer.
    pub fn played_from(&self, id: &EntryId) -> Result<(), Error> {
        let is_it = |entry: &Entry| entry.id == *id && entry.from.is_some();
        if !self.all_entries().any(|entry| is_it(&entry)) {
            return Ok(());
        }
        // The game may have saved since.
        let chosen = self
            .timeline
            .last_chosen()
            .filter(|chosen| chosen.id == *id);
        let after = chosen.map_or_else(|| newest_order(&self.timeline), |chosen| chosen.after);
        let took = First::Took(after);
        self.answer(|answers| {
            answers.first.get_or_insert(took);
        })
    }

    /// The player goes on from what is here: neither this save nor those before it are offered
    /// again. They stay in the list. It waits for the disk, and for no run.
    pub fn stay(&self, offered: &Newer) -> Result<(), Error> {
        let refused: Vec<_> = {
            let state = lock(&self.state);
            let there = state.there.iter();
            let saves = there.map(|(key, there)| (*key, there.made));
            let moments = state.moments.there.iter();
            let all = saves.chain(moments.map(|(key, there)| (*key, there.made)));
            all.filter(|(_, made)| *made <= seconds(offered.made))
                .collect()
        };
        self.answer(|answers| {
            answers.stayed.extend(refused);
            answers.first = Some(First::Stayed);
        })
    }

    fn answer(&self, change: impl FnOnce(&mut Answers)) -> Result<(), Error> {
        let before = Answers::read(&self.answers);
        let mut answers = before.clone();
        change(&mut answers);
        if answers == before {
            return Ok(());
        }
        if let Some(folder) = self.answers.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let bytes = serde_json::to_vec(&answers).map_err(std::io::Error::from)?;
        // Not the disk of the runs, which one of them may hold for as long as the network takes.
        RealDisk.write_atomic(&self.answers, &bytes)?;
        Ok(())
    }

    /// The newest save of the server that can be read, unless it is one made here.
    fn first_news(&self) -> Result<News, Error> {
        let current = self.timeline.current_save()?;
        let entries = self.entries();
        let find = |id: &EntryId| entries.iter().find(|entry| entry.id == *id);
        let current = current.as_ref().and_then(find);
        let state = lock(&self.state);
        let newest = can_be_read(&state).max_by_key(|there| there.made);
        let found = newest.and_then(|there| {
            let entry = holder(there).as_ref().and_then(find).cloned();
            let is_from_here = entry.as_ref().is_some_and(|entry| entry.from.is_none());
            (!is_from_here).then(|| (there.clone(), entry))
        });
        Ok(News {
            found: found.into_iter().collect(),
            current: current.map(|entry| entry.sha256.clone()),
        })
    }

    /// Whether what was made here has to wait. A fresh start must not pass for the newest save on
    /// the other devices: it waits for the first answer, and when the player went away from it, for
    /// the game to save again.
    fn is_held(&self) -> Result<bool, Error> {
        let answers = Answers::read(&self.answers);
        Ok(match answers.first {
            None => {
                self.newer_save(&answers)?.is_some()
                    || self.may_have_a_moment()
                    || self.first_moment(&answers).is_some()
            }
            Some(First::Stayed) => false,
            Some(First::Took(after)) => {
                let mut entries = self.entries().into_iter();
                !entries.any(|entry| self.leaves(&entry) && entry.order > after)
            }
        })
    }

    /// The saves of the server that are later than all this device made, and not refused.
    fn news(&self, answers: &Answers) -> Result<News, Error> {
        let current = self.timeline.current_save()?;
        let stayed = &answers.stayed;
        let entries = self.entries();
        let find = |id: &EntryId| entries.iter().find(|entry| entry.id == *id);
        let current = current.as_ref().and_then(find);
        if current.is_none() && self.timeline.has_save()? {
            // The game is just making it: its entry comes, and all this is looked at again.
            return Ok(News {
                found: Vec::new(),
                current: None,
            });
        }
        let last = entries.iter().rev().find(|entry| entry.from.is_none());

        let state = lock(&self.state);
        let holder = |there: &There| holder(there).as_ref().and_then(find);
        // The server may call the same save something else since.
        let refused = |(key, made): &(SaveKey, u64)| {
            let there = state.there.get(key).filter(|there| there.made == *made)?;
            Some((*made, &holder(there)?.id))
        };
        let refused: HashSet<_> = stayed.iter().filter_map(refused).collect();
        let is_refused = |key: &SaveKey, there: &There| {
            stayed.contains(&(*key, there.made))
                || holder(there).is_some_and(|entry| refused.contains(&(there.made, &entry.id)))
        };
        // All that is no news goes first: a save dated in the future must hide no other.
        let is_news = |(key, there): &(&SaveKey, &There)| {
            let is_later = |entry: &Entry| seconds(entry.time) < there.made;
            there.listed
                && !matches!(there.fate, Fate::Passed { .. })
                && current.into_iter().chain(last).all(is_later)
                && last.is_none_or(|last| last.order <= there.after)
                && !(matches!(there.fate, Fate::Ours(_)) && !holder(there).is_some_and(is_later))
                && !is_refused(key, there)
        };
        let found = state.there.iter().filter(is_news);
        Ok(News {
            found: found
                .map(|(_, there)| (there.clone(), holder(there).cloned()))
                .collect(),
            current: current.map(|entry| entry.sha256.clone()),
        })
    }

    /// Every save that can be read, the oldest first.
    fn entries(&self) -> Vec<Entry> {
        let is_save = |entry: &Entry| entry.kind == Kind::Save;
        self.all_entries().filter(is_save).collect()
    }

    /// The snapshots too.
    fn all_entries(&self) -> impl Iterator<Item = Entry> {
        let list = self.timeline.list().into_iter().rev();
        list.filter_map(|listed| match listed {
            Listed::Entry(entry) => Some(entry),
            Listed::Unreadable { .. } => None,
        })
    }

    /// What this device made, in order.
    fn ours(&self) -> Vec<Entry> {
        let mut entries = self.entries();
        entries.retain(is_ours);
        entries
    }

    /// Whether this device sends it.
    fn leaves(&self, entry: &Entry) -> bool {
        is_ours(entry) && (self.may_leave)(entry)
    }

    /// Whether it is still to be sent: what this device made, or what goes back to the server that
    /// had it, as long as nothing newer came there. `there` is what [`there_now`] says.
    fn waits(&self, entry: &Entry, state: &State, there: &HashSet<&str>) -> bool {
        let id = save_id(&entry.id);
        let goes_back = || {
            entry.from.is_some()
                && state.again.contains(&id)
                && !there.contains(&*entry.sha256)
                && !has_newer(state, entry)
        };
        !state.sent.contains(&id) && (self.leaves(entry) || goes_back())
    }
}

struct News {
    /// With the entry that holds each, once it is here.
    found: Vec<(There, Option<Entry>)>,
    /// The sha256 of the save the game starts from.
    current: Option<String>,
}

/// One run, which alone writes the state.
struct Run<'a> {
    sync: &'a Sync,
    disk: &'a mut dyn Disk,
    source: &'a dyn Source,
    game: &'a Key,
    on_change: &'a dyn Fn(),
    /// The snapshots of the server, once it said which.
    moments: Option<Vec<Save>>,
    /// The entries it tried to send: once each.
    tried: HashSet<SaveId>,
    /// Whether the snapshots are asked for as soon as the newest save is here.
    lists_early: bool,
}

impl Run<'_> {
    fn whole(&mut self) -> Result<Done, Error> {
        self.now(Doing::Looking);
        lock(&self.sync.now).is_unlisted = self.sync.plays.is_some();
        let mut done = Done::default();
        let saves = self.source.saves(self.game)?;
        self.take(&saves)?;
        self.take_whole(&mut done)?;
        // The server may take its time to say which snapshots it has: a save that may leave does not
        // wait for that. One that is held until the first answer does, since they may hold it.
        self.lists_early = self.next()?.is_none();
        let failed = self.receive(saves, &mut done)?;
        // One that was here under another name was only known by its bytes.
        self.take_whole(&mut done)?;
        self.send_back()?;
        if self.lists_early {
            self.list_moments()?;
        }
        // Saves that cannot be fetched must not keep those of this device from leaving.
        self.send(&mut done)?;
        self.list_moments()?;
        // Last: whatever becomes of them, the saves are done.
        self.receive_moments(&mut done)?;
        self.send_moments(&mut done)?;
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
        let size = self.sync.timeline.save_size();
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
                if there.made != seconds(save.made) {
                    // The same bytes came back: what the server says now is what counts.
                    *there = There {
                        cut: std::mem::take(&mut there.cut),
                        ..seen(save, after, there.fate.clone())
                    };
                }
                there.listed = true;
                let is_done = match &there.fate {
                    // An entry that was lost or damaged comes back from the server.
                    Fate::Here(id) | Fate::Ours(id) => holder(id).is_some(),
                    Fate::Passed {
                        reader, size: then, ..
                    } => (*reader, *then) == (READER, size),
                    Fate::New | Fate::Failed(_) => false,
                };
                if is_done {
                    continue;
                }
                there.fate = match save.id.as_ref().and_then(holder) {
                    // The app was stopped before it could note it.
                    Some(entry)
                        if entry.from.is_none() || state.again.contains(&save_id(&entry.id)) =>
                    {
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

    /// Saves that were cut while the game's own were still smaller are taken again from what was
    /// received, as other entries: the server is asked for nothing.
    fn take_whole(&mut self, done: &mut Done) -> Result<(), Error> {
        let timeline = &self.sync.timeline;
        let Some(size) = timeline.save_size() else {
            return Ok(());
        };
        let entries = self.sync.entries();
        let find = |id: &EntryId| entries.iter().find(|entry| entry.id == *id);
        let there = lock(&self.sync.state).there.clone();
        for (key, there) in there {
            let entry = holder(&there).as_ref().and_then(find);
            let Some(entry) = entry.filter(|entry| entry.size < size) else {
                continue;
            };
            let Some(from) = entry.from.clone() else {
                continue;
            };
            // A damaged one, or one that is really smaller, stays as it is.
            let Ok(save) = timeline.as_received(&entry.id) else {
                continue;
            };
            if !matches!(timeline.save_in(&save), Ok(fits) if fits.len() as u64 > entry.size) {
                continue;
            }
            // The same on every device, and each time.
            let id = id_of(&entry.id.to_string(), entry.time);
            let whole = Received {
                id: id.clone(),
                from,
                time: entry.time,
                save,
            };
            // Without space for it, the next run tries again: the others, and what is to be sent, do
            // not wait for it.
            if timeline.receive(whole).is_err() {
                continue;
            }
            done.received += usize::from(find(&id).is_none());
            self.change(|state| {
                if let Some(there) = state.there.get_mut(&key) {
                    there.cut.push(save_id(&entry.id));
                    there.fate = Fate::Here(save_id(&id));
                }
            })?;
        }
        Ok(())
    }

    /// The server lost the save the game starts from: it leaves again, once. The older ones do not:
    /// the player may have removed them. Nor does one that came from there, once a newer one is
    /// there: every device that has it would bring it back.
    fn send_back(&mut self) -> Result<(), Error> {
        let current = self.sync.timeline.current_save()?;
        let entries = self.sync.entries();
        let find = |id: &EntryId| entries.iter().find(|entry| entry.id == *id);
        let current = current.as_ref().and_then(find);
        let sync = self.sync;
        self.change(|state| {
            // Those that came from there and have not left yet are chosen again each time: the player
            // may have gone on since.
            for entry in entries.iter().filter(|entry| entry.from.is_some()) {
                let id = save_id(&entry.id);
                if !state.sent.contains(&id) {
                    state.again.remove(&id);
                }
            }
            let Some(current) = current else {
                return;
            };
            let same = || {
                let entries = entries.iter().rev();
                entries.filter(|entry| entry.sha256 == current.sha256)
            };
            // One that is still to be read may be an older copy of it.
            let is_all_read = can_be_read(state).all(|there| holder(there).is_some());
            if !is_all_read || there_now(state, &entries).contains(&*current.sha256) {
                return;
            }
            if let Some(entry) = same().find(|entry| sync.leaves(entry)) {
                let id = save_id(&entry.id);
                if state.sent.contains(&id) && state.again.insert(id) {
                    state.sent.remove(&id);
                }
                return;
            }
            let mut ids = same().map(|entry| save_id(&entry.id));
            if !sync.is_answered()
                || has_newer(state, current)
                || ids.clone().any(|id| state.again.contains(&id))
            {
                return;
            }
            // Never one of another server, or of another player there.
            let came: HashSet<_> = state.there.values().flat_map(There::holders).collect();
            if let Some(id) = ids.find(|id| came.contains(id)) {
                state.again.insert(id);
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
            // The oldest first, but for the newest: it is the one the player may want to play from.
            saves.sort_by_key(|save| (turn(fate(save).and_then(failed)), save.made, save.key));
            saves.dedup_by_key(|save| save.key);
        }
        let is_in_turn = |save: &Save| {
            let state = lock(&self.sync.state);
            let there = state.there.get(&save.key);
            turn(there.and_then(|there| failed(&there.fate))) == 0
        };
        // Those that failed are at the end. As long as one cannot be read, the next newest follows.
        let mut newest: Vec<_> = saves.iter().filter(|save| is_in_turn(save)).collect();
        let mut has_newest = false;
        let mut saves: VecDeque<_> = saves.iter().collect();
        let mut in_a_row = 0;
        while !saves.is_empty() {
            self.now(Doing::Receiving(saves.len()));
            let next = if has_newest { None } else { newest.pop() };
            let at = next.and_then(|next| saves.iter().position(|save| save.key == next.key));
            let save = saves.remove(at.unwrap_or(0)).expect("one is left");
            let error = match self.source.save(self.game, &save.key) {
                Ok(bytes) => {
                    in_a_row = 0;
                    let fate = self.keep(save, bytes, done)?;
                    has_newest |= matches!(fate, Fate::Here(_));
                    self.set_fate(save, fate)?;
                    if has_newest && self.lists_early {
                        self.list_moments()?;
                    }
                    continue;
                }
                Err(error) => error,
            };
            let at_fault = match &error {
                SourceError::TooLarge => {
                    self.set_fate(save, self.passed(error.to_string()))?;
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
            Err(why) => return Ok(self.passed(why)),
        };
        let for_the_game = match self.sync.timeline.save_in(&bytes) {
            Ok(save) => hexadecimal(&Sha256::digest(save)),
            Err(error) => return Ok(self.passed(error.to_string())),
        };
        let ours = self.sync.ours();
        // With an id, it says itself that it is another save than those before the last one.
        let known = if save.id.is_some() { 1 } else { ours.len() };
        let same = ours
            .iter()
            .rev()
            .take(known)
            .find(|e| e.sha256 == for_the_game);
        if let Some(entry) = same {
            return Ok(Fate::Here(save_id(&entry.id)));
        }
        let id = save
            .id
            .and_then(|id| entry_id(&id))
            .unwrap_or_else(|| id_of(&hexadecimal(&Sha256::digest(&bytes)), save.made));
        let received = Received {
            id: id.clone(),
            from: origin(save),
            time: save.made,
            save: bytes,
        };
        self.sync.timeline.receive(received)?;
        done.received += 1;
        Ok(Fate::Here(save_id(&id)))
    }

    fn passed(&self, why: String) -> Fate {
        Fate::Passed {
            why,
            reader: READER,
            size: self.sync.timeline.save_size(),
        }
    }

    fn send(&mut self, done: &mut Done) -> Result<(), Error> {
        let mut in_a_row = 0;
        // Looked for again each time: the game may be saving meanwhile.
        while let Some((entry, left)) = self.next()? {
            let id = save_id(&entry.id);
            self.tried.insert(id);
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
    fn next(&self) -> Result<Option<(Entry, usize)>, Error> {
        // What goes back to the server was never a fresh start.
        let is_held = self.sync.is_held()?;
        let entries = self.sync.entries();
        let state = lock(&self.sync.state);
        let there = there_now(&state, &entries);
        let leaves = |entry: &&Entry| {
            self.sync.waits(entry, &state, &there)
                && !self.tried.contains(&save_id(&entry.id))
                && (!is_held || entry.from.is_some())
        };
        let leaving: Vec<_> = entries.iter().filter(leaves).collect();
        let left = leaving.len();
        let turn = |entry: &Entry| turn(state.unsent.get(&save_id(&entry.id)));
        let next = leaving
            .into_iter()
            .min_by_key(|entry| (turn(entry), entry.order));
        Ok(next.map(|next| (next.clone(), left)))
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
        cut: Vec::new(),
    }
}

/// The saves of the server that this app reads, as far as it knows.
fn can_be_read(state: &State) -> impl Iterator<Item = &There> {
    let can_be = |there: &&There| match &there.fate {
        Fate::Passed { .. } => false,
        Fate::Failed(failed) => !failed.is_late(),
        _ => true,
    };
    let listed = state.there.values().filter(|there| there.listed);
    listed.filter(can_be)
}

/// Whether the server has a save that is later than this entry, and that can be read.
fn has_newer(state: &State, entry: &Entry) -> bool {
    can_be_read(state).any(|there| there.made > seconds(entry.time))
}

/// The entry that holds a save of the server.
fn holder(there: &There) -> Option<EntryId> {
    match &there.fate {
        Fate::Here(id) | Fate::Ours(id) => entry_id(id),
        _ => None,
    }
}

/// See [`Status::unread`]. One that failed once or twice is still on its way.
fn unread(state: &State) -> Option<PassedOver> {
    let is_read = |there: &&There| there.listed && holder(there).is_some();
    let read = state.there.values().filter(is_read);
    let newest = read.map(|there| there.made).max();
    let is_unread = |there: &&There| {
        let is_given_up = match &there.fate {
            Fate::Passed { .. } => true,
            Fate::Failed(failed) => failed.is_late(),
            _ => false,
        };
        is_given_up && newest.is_none_or(|newest| there.made > newest)
    };
    let unread = state.there.values().filter(is_unread);
    unread
        .filter_map(passed_over)
        .max_by_key(|unread| unread.made)
}

fn failed(fate: &Fate) -> Option<&Failed> {
    match fate {
        Fate::Failed(failed) => Some(failed),
        _ => None,
    }
}

/// The sha256 of the saves that are on the server, as far as their bytes are known here.
fn there_now<'a>(state: &State, entries: &'a [Entry]) -> HashSet<&'a str> {
    let listed = state.there.values().filter(|there| there.listed);
    let ids: HashSet<SaveId> = listed.flat_map(There::holders).copied().collect();
    let is_there = |entry: &&Entry| ids.contains(&save_id(&entry.id));
    let there = entries.iter().filter(is_there);
    there.map(|entry| &*entry.sha256).collect()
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
