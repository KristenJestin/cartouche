//! The snapshots, which only come and go once the saves have. None of them ever makes a run fail.

use cartouche_core::Moment;
use cartouche_library::NewMoment;

use super::*;
use crate::state::{Known, Snapshot};

/// Another app sends the save and the snapshot it makes at the same moment in any order. What the
/// snapshot holds tells the rest.
const TOGETHER: u64 = 10 * 60;

/// What a snapshot of the server has to be, to be offered.
struct Wanted {
    /// The sha256 of the save it must hold: with another one it would take the player back behind
    /// that save. `None`: there is no save at all.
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
        let Some(wanted) = self.wanted(save.as_ref(), answers)? else {
            return Ok(save);
        };
        let here = self.best(&wanted, answers);
        let coming = self.coming(&wanted, answers, here.as_ref().map(|(_, made)| *made));
        let (key, entry) = match (&coming, here) {
            // Two offers in a row would be one too many.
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
        let current = self.timeline.current_save()?;
        let current = current.as_ref().and_then(find);
        if current.is_none() {
            let has_saved = entries.iter().any(|entry| entry.kind == Kind::Save);
            if has_saved || self.timeline.has_save()? {
                // Not known yet, or lost: nothing can be compared with it.
                return Ok(None);
            }
            if answers.first.is_none() {
                return Ok(self.first_moment());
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

    /// As for the saves: until the first answer it is the newest of the server, whatever is here,
    /// unless that one was made here.
    fn first_moment(&self) -> Option<Wanted> {
        let state = lock(&self.state);
        let listed = state.moments.there.values().filter(|there| there.listed);
        let newest = listed.max_by_key(|there| there.made)?;
        (newest.known != Known::Ours).then_some(Wanted {
            save: None,
            since: 0,
            order: 0,
            is_first: true,
            has_unread: unread(&state).is_some(),
        })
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

    /// The newest that is here, and when it was made.
    fn best(&self, wanted: &Wanted, answers: &Answers) -> Option<(SaveKey, u64)> {
        let plays = self.plays.as_ref()?;
        let loads = |entry: &Entry| entry.emulator.as_ref() == Some(&plays.emulator);
        let here: HashSet<SaveId> = self
            .all_entries()
            .filter(|entry| entry.kind == Kind::Snapshot && entry.from.is_some() && loads(entry))
            .map(|entry| save_id(&entry.id))
            .collect();
        let state = lock(&self.state);
        let refused = self.refused(&state, answers);
        let fits = |(key, there): &(&SaveKey, &Snapshot)| match &there.known {
            Known::Here { entry, save } => {
                *save == wanted.save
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
        let state = lock(&self.state);
        let refused = self.refused(&state, answers);
        let fits = |(key, there): &(&SaveKey, &Snapshot)| {
            coming.contains(key)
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
            None if self.newer()?.is_some() => return Ok(None),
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

impl Run<'_> {
    /// Asks what the server has, before the saves come: they are not offered alone when a snapshot
    /// may come with them.
    pub(super) fn list_moments(&mut self) -> Result<(), Error> {
        let Some(plays) = &self.sync.plays else {
            return Ok(());
        };
        let emulator = named(&plays.emulator);
        let moments = match self.source.moments(self.game) {
            Ok(moments) => moments,
            Err(error) => return signed_out(error),
        };
        let after = newest_order(&self.sync.timeline);
        let entries: Vec<Entry> = self.sync.all_entries().collect();
        let ours = |id: &SaveId| {
            let is_it = |entry: &&Entry| entry.from.is_none() && save_id(&entry.id) == *id;
            entries.iter().any(|entry| is_it(&entry))
        };
        let has = |id: &SaveId| entries.iter().any(|entry| save_id(&entry.id) == *id);
        self.change(|state| {
            for there in state.moments.there.values_mut() {
                there.listed = false;
            }
            for moment in &moments {
                let seen = |known| Snapshot {
                    from: origin(moment),
                    made: seconds(moment.made),
                    listed: true,
                    after,
                    known,
                };
                let there = state.moments.there.entry(moment.key);
                let there = there.or_insert_with(|| seen(Known::Nothing));
                if there.made != seconds(moment.made) {
                    *there = seen(there.known.clone());
                }
                there.listed = true;
                if let Some(id) = moment.id.filter(ours) {
                    // The app may have been stopped before it could note it.
                    there.known = Known::Ours;
                    state.moments.sent.insert(id);
                }
                let is_done = match &there.known {
                    Known::Nothing => true,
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
            let is_new = |moment: &&Save| {
                let there = state.moments.there.get(&moment.key);
                there.is_some_and(|there| there.known == Known::Nothing)
            };
            let new = moments.iter().filter(is_new);
            new.map(|moment| moment.key).collect()
        };
        lock(&self.sync.now).coming = coming;
        self.moments = Some(moments);
        Ok(())
    }

    /// Fetches the newest one that may be offered. The others stay where they are: each is as large as
    /// many saves.
    pub(super) fn receive_moments(&mut self, done: &mut Done) -> Result<(), Error> {
        let Some(moments) = self.moments.take() else {
            return Ok(());
        };
        while let Some(moment) = self.next_moment(&moments)? {
            self.now(Doing::Receiving(1));
            let known = match self.source.moment(self.game, &moment.key) {
                Ok(bytes) => Some(self.keep_moment(moment, bytes, done)?),
                Err(error @ SourceError::TooLarge) => Some(self.useless(error.to_string())),
                Err(SourceError::Offline | SourceError::Cut | SourceError::Unavailable) => break,
                Err(error) => {
                    signed_out(error)?;
                    None
                }
            };
            if let Some(known) = known {
                self.change(|state| {
                    if let Some(there) = state.moments.there.get_mut(&moment.key) {
                        there.known = known;
                    }
                })?;
            }
            lock(&self.sync.now).coming.remove(&moment.key);
        }
        lock(&self.sync.now).coming.clear();
        self.moments = Some(moments);
        Ok(())
    }

    fn next_moment<'a>(&self, moments: &'a [Save]) -> Result<Option<&'a Save>, Error> {
        let answers = Answers::read(&self.sync.answers);
        let save = self.sync.newer_save(&answers)?;
        let Some(wanted) = self.sync.wanted(save.as_ref(), &answers)? else {
            return Ok(None);
        };
        if wanted.save.is_none() {
            // Only a save in it proves the game of one another app made.
            let mut now = lock(&self.sync.now);
            let others = moments.iter().filter(|moment| moment.id.is_none());
            for moment in others {
                now.coming.remove(&moment.key);
            }
        }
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
        if wanted.is_none_or(|wanted| wanted.save != save) {
            return Ok(self.useless("it does not go with the newest save".into()));
        }
        let id = match moment.id() {
            Some(id) => id.clone(),
            None if save.is_none() => {
                return Ok(self.useless("nothing says it is of this game".into()));
            }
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
        while let Some((entry, left)) = self.sync.moment_to_send()? {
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
                        let ours = Snapshot {
                            from: origin(&moment),
                            made: seconds(moment.made),
                            listed: true,
                            after,
                            known: Known::Ours,
                        };
                        state.moments.there.insert(moment.key, ours);
                    })?;
                }
                Err(
                    error @ (SourceError::Refused | SourceError::Conflict | SourceError::TooLarge),
                ) => self.unsent_moment(id, true, error.to_string())?,
                Err(error @ (SourceError::Unavailable | SourceError::Nonsense(_))) => {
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
