//! The snapshots, which only come and go once the saves have. None of them ever makes a run fail.

use cartouche_core::Moment;
use cartouche_emu::may_be_of_format;
use cartouche_library::NewMoment;

use super::*;
use crate::state::{Known, Snapshot};

/// Another app sends the save and the snapshot it makes at the same moment in any order. What the
/// snapshot holds tells the rest.
const TOGETHER: u64 = 10 * 60;

/// What a snapshot of the server has to be, to be offered.
pub(super) struct Wanted {
    /// The sha256 of the save it must hold: with another one it would take the player back behind
    /// that save. `None`: there is no save to go behind, and any will do.
    save: Option<String>,
    /// Not older than this, in seconds since 1970.
    since: u64,
    /// The place of the newest entry made here: what was seen before it is no news.
    order: u64,
    is_first: bool,
    has_unread: bool,
}

/// What the answers and the timeline take away.
struct Refused<'a> {
    stayed: &'a std::collections::BTreeSet<(SaveKey, u64)>,
    /// The entries of those, which the server may call something else since.
    entries: HashSet<SaveId>,
}

impl Sync {
    /// The game did not start from this snapshot, which is not offered again. The save it goes with
    /// is, if it was not taken.
    pub fn does_not_open(&self, id: &EntryId) -> Result<(), Error> {
        let id = save_id(id);
        let known: Vec<_> = {
            let state = lock(&self.state);
            let there = state.moments.there.iter();
            let is_it = |known: &Known| matches!(known, Known::Here { entry, .. } if *entry == id);
            there
                .filter(|(_, there)| is_it(&there.known))
                .map(|(key, there)| (*key, there.made))
                .collect()
        };
        self.answer(|answers| answers.stayed.extend(known))
    }

    /// The best snapshot in place of this save, or the save.
    pub(super) fn or_moment(
        &self,
        save: Option<Newer>,
        answers: &Answers,
    ) -> Result<Option<Newer>, Error> {
        if let Some(save) = &save
            && lock(&self.now).is_unlisted
        {
            // One of them may go with it, and two offers in a row would be one too many.
            return Ok(Some(Newer {
                entry: None,
                ..save.clone()
            }));
        }
        let Some(wanted) = self.wanted(save.as_ref(), answers)? else {
            return Ok(save);
        };
        let here = self.best(&wanted, answers);
        let coming = self.coming(&wanted, answers, here.as_ref().map(|(_, made)| *made));
        let (key, entry) = match (&coming, here) {
            (Some(key), _) => (*key, None),
            (None, Some((key, _))) => (key, self.entry_of(&key)),
            (None, None) => return Ok(save),
        };
        let state = lock(&self.state);
        let there = state.moments.there.get(&key);
        Ok(there.map(|there| Newer {
            entry,
            made: time(there.made),
            from: there.from.clone(),
            is_first: wanted.is_first,
            has_unread: wanted.has_unread,
            is_moment: true,
        }))
    }

    /// `None`: no snapshot is to be offered.
    fn wanted(&self, save: Option<&Newer>, answers: &Answers) -> Result<Option<Wanted>, Error> {
        if self.plays.is_none() {
            return Ok(None);
        }
        let entries: Vec<Entry> = self.all_entries().collect();
        let find = |id: &EntryId| entries.iter().find(|entry| entry.id == *id);
        if let Some(save) = save {
            let entry = save.entry.as_ref().and_then(find);
            return Ok(entry.map(|entry| Wanted {
                save: Some(entry.sha256.clone()),
                since: seconds(save.made).saturating_sub(TOGETHER),
                order: 0,
                is_first: save.is_first,
                has_unread: save.has_unread,
            }));
        }
        if let Some(first) = self.first_moment(answers) {
            return Ok(Some(first));
        }
        let current = self.timeline.current_save()?;
        let current = current.as_ref().and_then(find);
        if current.is_none() {
            let has_saved = entries.iter().any(|entry| entry.kind == Kind::Save);
            if has_saved || self.timeline.has_save()? {
                // Not known yet, or lost: nothing can be compared with it.
                return Ok(None);
            }
        }
        let ours = || entries.iter().filter(|entry| entry.from.is_none());
        let made = ours().map(|entry| seconds(entry.time)).max();
        // The one the game was last taken to, should the app have stopped before it was left.
        let chosen = self.timeline.last_chosen();
        let chosen = chosen.as_ref().and_then(|chosen| find(&chosen.id));
        let chosen = chosen.filter(|chosen| chosen.kind == Kind::Snapshot);
        let chosen = chosen.map(|chosen| seconds(chosen.time));
        // One that cannot be read may be a later save.
        let unread = unread(&lock(&self.state)).map(|unread| seconds(unread.made));
        let later = made.max(chosen).max(unread).map(|made| made + 1);
        let together = current.map(|save| seconds(save.time).saturating_sub(TOGETHER));
        Ok(Some(Wanted {
            save: current.map(|save| save.sha256.clone()),
            since: later.max(together).unwrap_or(0),
            order: ours().map(|entry| entry.order).max().unwrap_or(0),
            is_first: false,
            has_unread: false,
        }))
    }

    /// Until the first answer, a snapshot is offered as a save would be when the server has no save:
    /// the newest there, whatever is here, unless that one was made here.
    pub(super) fn first_moment(&self, answers: &Answers) -> Option<Wanted> {
        if answers.first.is_some() || self.plays.is_none() {
            return None;
        }
        let coming = lock(&self.now).coming.clone();
        let here = self.moments_here();
        let state = lock(&self.state);
        if can_be_read(&state).next().is_some() {
            return None;
        }
        let refused = self.refused(&state, answers);
        let may_open = |(key, there): &(&SaveKey, &Snapshot)| match &there.known {
            Known::Ours => true,
            _ if refused.stayed.contains(&(**key, there.made)) => false,
            Known::Here { entry, .. } => here.contains(entry) && !refused.entries.contains(entry),
            Known::Failed(failed) => there.says_its_game && !failed.is_late(),
            _ => there.says_its_game && coming.contains(key),
        };
        let listed = state.moments.there.iter().filter(|(_, there)| there.listed);
        let (_, newest) = listed
            .filter(may_open)
            .max_by_key(|(_, there)| there.made)?;
        (newest.known != Known::Ours).then_some(Wanted {
            save: None,
            since: 0,
            order: 0,
            is_first: true,
            has_unread: unread(&state).is_some(),
        })
    }

    /// Whether the server may have a snapshot nobody here heard of, which would hold what was made
    /// here. Once anything left from here, it is too late to ask: the saves of a player who has one
    /// device would wait each time.
    pub(super) fn may_have_a_moment(&self) -> bool {
        let state = lock(&self.state);
        let is_unknown = match &state.moments.silent {
            Some(failed) => !failed.is_late(),
            None => lock(&self.now).is_unlisted,
        };
        is_unknown && state.sent.is_empty() && state.moments.sent.is_empty()
    }

    /// The saves the server has, as far as they are known here: a snapshot that went with none of
    /// them is judged again once they are others.
    fn saves_there(&self) -> String {
        let entries = self.entries();
        let state = lock(&self.state);
        let mut saves: Vec<_> = there_now(&state, &entries).into_iter().collect();
        saves.sort_unstable();
        hexadecimal(&Sha256::digest(saves.concat()))
    }

    fn refused<'a>(&self, state: &State, answers: &'a Answers) -> Refused<'a> {
        let entry = |(key, made): &(SaveKey, u64)| {
            let there = state.moments.there.get(key);
            match &there.filter(|there| there.made == *made)?.known {
                Known::Here { entry, .. } => Some(*entry),
                _ => None,
            }
        };
        let entries = answers.stayed.iter().filter_map(entry).collect();
        Refused {
            stayed: &answers.stayed,
            entries,
        }
    }

    /// Those of the server that are here and that this version of the emulator loads: the app may have
    /// been updated since they came.
    fn moments_here(&self) -> HashSet<SaveId> {
        let emulator = self.plays.as_ref().map(|plays| &plays.emulator);
        let loads = |entry: &Entry| emulator.is_some() && entry.emulator.as_ref() == emulator;
        self.all_entries()
            .filter(|entry| entry.kind == Kind::Snapshot && entry.from.is_some() && loads(entry))
            .map(|entry| save_id(&entry.id))
            .collect()
    }

    /// The newest that is here, and when it was made.
    fn best(&self, wanted: &Wanted, answers: &Answers) -> Option<(SaveKey, u64)> {
        let here = self.moments_here();
        let state = lock(&self.state);
        let refused = self.refused(&state, answers);
        let fits = |(key, there): &(&SaveKey, &Snapshot)| match &there.known {
            Known::Here { entry, save } => {
                (wanted.save.is_none() || *save == wanted.save)
                    && here.contains(entry)
                    && !refused.entries.contains(entry)
                    && wanted.is_in_time(key, there, &refused)
            }
            _ => false,
        };
        let there = state.moments.there.iter().filter(fits);
        there
            .max_by_key(|(_, there)| there.made)
            .map(|(key, there)| (*key, there.made))
    }

    /// The newest that this run may still fetch, when it is newer than the one there is.
    fn coming(&self, wanted: &Wanted, answers: &Answers, than: Option<u64>) -> Option<SaveKey> {
        let coming = lock(&self.now).coming.clone();
        let saves = self.saves_there();
        let state = lock(&self.state);
        let refused = self.refused(&state, answers);
        let fits = |(key, there): &(&SaveKey, &Snapshot)| {
            coming.contains(key)
                && there.may_go_with(wanted.save.as_ref(), &saves)
                && than.is_none_or(|than| there.made > than)
                && wanted.is_in_time(key, there, &refused)
        };
        let there = state.moments.there.iter().filter(fits);
        there
            .max_by_key(|(_, there)| there.made)
            .map(|(key, _)| *key)
    }

    fn entry_of(&self, key: &SaveKey) -> Option<EntryId> {
        match &lock(&self.state).moments.there.get(key)?.known {
            Known::Here { entry, .. } => entry_id(entry),
            _ => None,
        }
    }

    /// The next snapshot to send, and how many there are with it: where the player last left the
    /// game, and those they made. Each only once the save it goes with is there, since no other device
    /// would offer it without.
    fn moment_to_send(&self) -> Result<Option<(Entry, usize)>, Error> {
        let answers = Answers::read(&self.answers);
        // As for the saves: see `is_held`.
        let after = match answers.first {
            None if self.is_held()? || self.newer()?.is_some() => return Ok(None),
            None | Some(First::Stayed) => 0,
            Some(First::Took(after)) => after,
        };
        let entries: Vec<Entry> = self.all_entries().collect();
        let ours = || entries.iter().filter(|entry| entry.from.is_none());
        let is_left = |entry: &&Entry| entry.cause == Cause::Leaving;
        // While the game runs, the network is for its saves. But the app may never come back once it
        // left the screen.
        if self.timeline.is_playing() && !ours().next_back().as_ref().is_some_and(is_left) {
            return Ok(None);
        }
        let last_left = ours().rfind(is_left).map(|entry| entry.order);
        let last_saved = ours().rfind(|entry| is_ours(entry));
        let mut leaving: Vec<&Entry> = {
            let state = lock(&self.state);
            let leaves = |entry: &&Entry| {
                let id = save_id(&entry.id);
                let is_wanted = match entry.cause {
                    Cause::Leaving => Some(entry.order) == last_left,
                    Cause::Asked => true,
                    _ => false,
                };
                is_wanted
                    && entry.kind == Kind::Snapshot
                    // What was made before the player went to the save of the server never leaves.
                    && entry.order > after
                    && !state.moments.sent.contains(&id)
                    // The next one the player leaves goes instead.
                    && !state.moments.unsent.get(&id).is_some_and(Failed::is_late)
                    && (self.may_leave)(entry)
            };
            ours().filter(leaves).collect()
        };
        if leaving.is_empty() {
            return Ok(None);
        }
        let has_saved =
            entries.iter().any(|entry| entry.kind == Kind::Save) || self.timeline.has_save()?;
        let is_there = |sha256: &str| there_now(&lock(&self.state), &entries).contains(sha256);
        // What it holds is looked at, not its place in the list: a game that is left finishes its
        // save after the moment was kept, which may hold all of it, or half.
        leaving.retain(|moment| {
            let save = self.timeline.save_with(&moment.id);
            let save = entries
                .iter()
                .find(|entry| Some(&entry.id) == save.as_ref());
            let is_past = moment.cause == Cause::Leaving
                && last_saved.is_some_and(|last| {
                    last.order > moment.order && save.is_none_or(|save| save.sha256 != last.sha256)
                });
            !is_past && save.map_or(!has_saved, |save| is_there(&save.sha256))
        });
        let left = leaving.len();
        Ok(leaving.pop().map(|entry| (entry.clone(), left)))
    }
}

impl Wanted {
    fn is_in_time(&self, key: &SaveKey, there: &Snapshot, refused: &Refused) -> bool {
        there.listed
            && there.made >= self.since
            && there.after >= self.order
            && !refused.stayed.contains(&(*key, there.made))
    }
}

impl Snapshot {
    /// Whether it is worth fetching, for the game to go on from this save.
    fn may_go_with(&self, wanted: Option<&String>, saves: &str) -> bool {
        match (&self.known, wanted) {
            // Nothing else would prove that it is of this game.
            (_, None) => self.says_its_game,
            (Known::Unfit { save: Some(save) }, Some(wanted)) => save == wanted,
            (Known::Unfit { save: None }, _) => self.saves != saves,
            _ => true,
        }
    }
}

impl Run<'_> {
    /// Asks what the server has, once.
    pub(super) fn list_moments(&mut self) -> Result<(), Error> {
        if !lock(&self.sync.now).is_unlisted {
            return Ok(());
        }
        let done = match self.source.moments(self.game) {
            Ok(moments) => self.know(moments),
            Err(error) => self.is_silent(error),
        };
        lock(&self.sync.now).is_unlisted = false;
        done
    }

    fn is_silent(&mut self, error: SourceError) -> Result<(), Error> {
        let may_pass = may_pass(&error);
        let why = error.to_string();
        signed_out(error)?;
        self.change(|state| {
            let silent = &mut state.moments.silent;
            *silent = Some(Failed::after(silent.as_ref(), !may_pass, why));
        })
    }

    fn know(&mut self, moments: Vec<Save>) -> Result<(), Error> {
        let Some(plays) = &self.sync.plays else {
            return Ok(());
        };
        let emulator = named(&plays.emulator);
        let after = newest_order(&self.sync.timeline);
        let entries: Vec<Entry> = self.sync.all_entries().collect();
        let ours = |id: &SaveId| {
            let is_it = |entry: &&Entry| entry.from.is_none() && save_id(&entry.id) == *id;
            entries.iter().any(|entry| is_it(&entry))
        };
        let has = |id: &SaveId| entries.iter().any(|entry| save_id(&entry.id) == *id);
        self.change(|state| {
            state.moments.silent = None;
            for there in state.moments.there.values_mut() {
                there.listed = false;
            }
            for moment in &moments {
                let seen = |known| seen_moment(moment, after, known);
                let there = state.moments.there.entry(moment.key);
                let there = there.or_insert_with(|| seen(Known::Nothing));
                if (there.made, there.size) != (seconds(moment.made), moment.size) {
                    let (known, saves) = (there.known.clone(), there.saves.clone());
                    *there = seen(known);
                    there.saves = saves;
                    if matches!(there.known, Known::Failed(_)) {
                        there.known = Known::Nothing;
                    }
                }
                there.listed = true;
                if let Some(id) = moment.id.filter(ours) {
                    // The app may have been stopped before it could note it.
                    there.known = Known::Ours;
                    state.moments.sent.insert(id);
                }
                let is_done = match &there.known {
                    Known::Nothing | Known::Failed(_) | Known::Unfit { .. } => true,
                    Known::Useless { emulator: then, .. } => *then == emulator,
                    Known::Here { entry, .. } => has(entry),
                    Known::Ours => true,
                };
                if !is_done {
                    there.known = Known::Nothing;
                }
            }
        })?;
        let coming = {
            let state = lock(&self.sync.state);
            let may_come = |moment: &&Save| {
                let there = state.moments.there.get(&moment.key);
                let is_open = there.is_some_and(|there| match &there.known {
                    Known::Nothing | Known::Unfit { .. } => true,
                    Known::Failed(failed) => !failed.is_late(),
                    _ => false,
                });
                is_open && self.may_load(moment)
            };
            let coming = moments.iter().filter(may_come);
            coming.map(|moment| moment.key).collect()
        };
        lock(&self.sync.now).coming = coming;
        self.moments = Some(moments);
        Ok(())
    }

    /// What the list says is enough to leave most of those of other emulators where they are. The
    /// next list may say better: nothing is noted.
    fn may_load(&self, moment: &Save) -> bool {
        let Some(plays) = &self.sync.plays else {
            return false;
        };
        let (system, core) = (self.sync.timeline.system(), moment.core.as_deref());
        // What this app sends is compressed, and says what made it once it is here.
        moment.id.is_some() || may_be_of_format(&plays.emulator, system, moment.size, core)
    }

    /// Fetches the newest one that may be offered. The others stay where they are: each is as large as
    /// many saves.
    pub(super) fn receive_moments(&mut self, done: &mut Done) -> Result<(), Error> {
        let Some(moments) = self.moments.take() else {
            return Ok(());
        };
        self.join_saves()?;
        loop {
            // The game may be saving meanwhile, and each of these takes its time.
            self.send(done)?;
            let Some(moment) = self.next_moment(&moments)? else {
                break;
            };
            self.now(Doing::Receiving(1));
            let mut is_over = false;
            let known = match self.source.moment(self.game, &moment.key) {
                Ok(bytes) => self.keep_moment(moment, bytes, done)?,
                Err(error @ SourceError::TooLarge) => self.useless(error.to_string()),
                Err(error) => {
                    is_over = may_pass(&error);
                    let is_wrong = matches!(error, SourceError::WrongFile | SourceError::NotFound);
                    let why = error.to_string();
                    signed_out(error)?;
                    let state = lock(&self.sync.state);
                    let there = state.moments.there.get(&moment.key);
                    let before = there.and_then(|there| match &there.known {
                        Known::Failed(failed) => Some(failed),
                        _ => None,
                    });
                    Known::Failed(Failed::after(before, is_wrong, why))
                }
            };
            let saves = self.sync.saves_there();
            self.change(|state| {
                if let Some(there) = state.moments.there.get_mut(&moment.key) {
                    (there.known, there.saves) = (known, saves);
                }
            })?;
            lock(&self.sync.now).coming.remove(&moment.key);
            if is_over {
                break;
            }
        }
        lock(&self.sync.now).coming.clear();
        self.moments = Some(moments);
        Ok(())
    }

    /// A snapshot that came before any save may hold one that is here since.
    fn join_saves(&mut self) -> Result<(), Error> {
        let saves = self.sync.saves_there();
        let alone: Vec<_> = {
            let state = lock(&self.sync.state);
            let there = state
                .moments
                .there
                .iter()
                .filter(|(_, it)| it.saves != saves);
            let alone = there.filter_map(|(key, there)| match &there.known {
                Known::Here { entry, save: None } => Some((*key, *entry)),
                _ => None,
            });
            alone.collect()
        };
        let entries = self.sync.entries();
        for (key, entry) in alone {
            let held = entry_id(&entry).and_then(|id| self.sync.timeline.save_with(&id));
            let held = entries
                .iter()
                .find(|entry| Some(&entry.id) == held.as_ref());
            let save = held.map(|held| held.sha256.clone());
            self.change(|state| {
                if let Some(there) = state.moments.there.get_mut(&key) {
                    there.known = Known::Here { entry, save };
                    there.saves = saves.clone();
                }
            })?;
        }
        Ok(())
    }

    fn next_moment<'a>(&self, moments: &'a [Save]) -> Result<Option<&'a Save>, Error> {
        let answers = Answers::read(&self.sync.answers);
        let save = self.sync.newer_save(&answers)?;
        let Some(wanted) = self.sync.wanted(save.as_ref(), &answers)? else {
            return Ok(None);
        };
        let here = self.sync.best(&wanted, &answers).map(|(_, made)| made);
        let next = self.sync.coming(&wanted, &answers, here);
        Ok(next.and_then(|next| moments.iter().find(|moment| moment.key == next)))
    }

    /// Makes an entry of a snapshot of the server, when it may be offered.
    fn keep_moment(&self, there: &Save, bytes: Vec<u8>, done: &mut Done) -> Result<Known, Error> {
        let timeline = &self.sync.timeline;
        let plays = self.sync.plays.as_ref().expect("they are shared");
        let moment = match Moment::read(bytes, timeline.system(), plays) {
            Ok(moment) => moment,
            Err(why) => return Ok(self.useless(why)),
        };
        let entries: Vec<Entry> = self.sync.all_entries().collect();
        let find = |id: &EntryId| entries.iter().find(|entry| entry.id == *id);
        if moment
            .id()
            .and_then(find)
            .is_some_and(|entry| entry.from.is_none())
        {
            return Ok(Known::Ours);
        }
        let save = timeline.save_of(&moment);
        let save = save.as_ref().and_then(find).map(|save| save.sha256.clone());
        let answers = Answers::read(&self.sync.answers);
        let newer = self.sync.newer_save(&answers)?;
        let wanted = self.sync.wanted(newer.as_ref(), &answers)?;
        if wanted.is_none_or(|wanted| wanted.save.is_some() && wanted.save != save) {
            return Ok(Known::Unfit { save });
        }
        let id = match moment.id() {
            Some(id) => id.clone(),
            // Nothing says that it is of this game.
            None if save.is_none() => return Ok(Known::Unfit { save }),
            None => id_of(&moment.sha256(), there.made),
        };
        timeline.receive_moment(&moment, id.clone(), origin(there), there.made)?;
        done.received += 1;
        Ok(Known::Here {
            entry: save_id(&id),
            save,
        })
    }

    fn useless(&self, why: String) -> Known {
        let plays = self.sync.plays.as_ref();
        Known::Useless {
            why,
            emulator: plays.map_or_else(String::new, |plays| named(&plays.emulator)),
        }
    }

    pub(super) fn send_moments(&mut self, done: &mut Done) -> Result<(), Error> {
        // Without the list, nobody knows what is there already.
        if self.moments.is_none() {
            return Ok(());
        }
        loop {
            self.send(done)?;
            let Some((entry, left)) = self.sync.moment_to_send()? else {
                break;
            };
            self.now(Doing::Sending(left));
            let id = save_id(&entry.id);
            let bytes = match self.sync.timeline.file_of(&entry.id) {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.unsent_moment(id, true, error.to_string())?;
                    continue;
                }
            };
            let emulator = entry.emulator.as_ref();
            let new = NewMoment {
                id,
                bytes: &bytes,
                made: entry.time,
                emulator: emulator.map_or(("", ""), |it| (&*it.name, &*it.version)),
            };
            match self.source.send_moment(self.game, &new) {
                Ok(moment) => {
                    done.sent += 1;
                    let after = newest_order(&self.sync.timeline);
                    self.change(|state| {
                        state.moments.sent.insert(id);
                        state.moments.unsent.remove(&id);
                        let ours = seen_moment(&moment, after, Known::Ours);
                        state.moments.there.insert(moment.key, ours);
                    })?;
                }
                Err(
                    error @ (SourceError::Refused | SourceError::Conflict | SourceError::TooLarge),
                ) => self.unsent_moment(id, true, error.to_string())?,
                Err(
                    error
                    @ (SourceError::Cut | SourceError::Unavailable | SourceError::Nonsense(_)),
                ) => {
                    // It may be this one that breaks something.
                    self.unsent_moment(id, false, error.to_string())?;
                    break;
                }
                Err(error) => {
                    signed_out(error)?;
                    break;
                }
            }
        }
        Ok(())
    }

    fn unsent_moment(&mut self, id: SaveId, at_fault: bool, why: String) -> Result<(), Error> {
        self.change(|state| {
            let unsent = &mut state.moments.unsent;
            let next = Failed::after(unsent.get(&id), at_fault, why);
            unsent.insert(id, next);
        })
    }
}

fn seen_moment(moment: &Save, after: u64, known: Known) -> Snapshot {
    Snapshot {
        from: origin(moment),
        made: seconds(moment.made),
        size: moment.size,
        listed: true,
        after,
        says_its_game: moment.id.is_some(),
        known,
        saves: String::new(),
    }
}

/// Whether the same request may well do better another time.
fn may_pass(error: &SourceError) -> bool {
    matches!(
        error,
        SourceError::Offline | SourceError::Cut | SourceError::Unavailable
    )
}

fn named(emulator: &cartouche_emu::Emulator) -> String {
    format!("{} {}", emulator.name, emulator.version)
}

/// The only thing about a snapshot the player has to hear: nothing else will work either.
fn signed_out(error: SourceError) -> Result<(), Error> {
    match error {
        SourceError::SignedOut => Err(error.into()),
        _ => Ok(()),
    }
}
