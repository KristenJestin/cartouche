//! The saves of the player's games, shared with their server by themselves: when, and what the
//! interface knows of it. How is `cartouche-sync`'s.
//!
//! A game has one run at a time, on a thread that waits for the network in everyone's place. What
//! is asked meanwhile makes it go round once more. Nothing here keeps anyone from playing.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use cartouche_core::layout::Console;
use cartouche_core::{Entry, EntryId, Plays};
use cartouche_emu::{Emulator, System};
use cartouche_library::{self as kept, Error, Key, Source};
use cartouche_sync::{Doing, Error as SyncError, Newer, Status, Sync};

use crate::accounts::Accounts;
use crate::games::{Games, Server, State, lock};
use crate::play::{Folders, Lent, lend, open_folder};
use crate::server::Signed;

/// Where the games of the server and their saves are on this device.
const SHARED: &str = "shared";
/// In there: whose the saves made here are.
const ACCOUNTS: &str = "accounts.json";

/// What is known of the saves of one game.
#[derive(Default)]
pub(crate) struct One {
    is_running: bool,
    /// Something happened during the run: another follows.
    again: bool,
    /// How many runs ended.
    ended: u64,
    status: Option<Status>,
    /// What the server has that is newer, once it is on the device.
    offer: Option<Newer>,
    /// The server has a save to offer, which is on its way.
    is_coming: bool,
    /// Held while the offer is looked for or answered: an old one never comes back.
    deciding: Arc<Mutex<()>>,
}

impl One {
    /// The run that goes on, if any, was for the source before: another follows.
    pub(crate) fn has_new_source(&mut self, is_another: bool) {
        self.again |= self.is_running;
        if is_another {
            // What was shared with another says nothing of this one.
            (self.status, self.offer, self.is_coming) = (None, None, false);
        }
    }

    /// What goes on now.
    pub(crate) fn doing(&self) -> Doing {
        let status = self.status.as_ref().filter(|_| self.is_running);
        status.map_or(Doing::Nothing, |status| status.doing)
    }

    #[cfg(test)]
    pub(crate) fn rests(&self) -> bool {
        !self.is_running
    }
}

/// What the player would want to know of all their saves. All zero when all is well.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Unshared {
    pub waiting: usize,
    /// Why, for each save the server did not take.
    pub refused: Vec<String>,
    /// Why, for each game whose newest save on the server cannot be read.
    pub unread: Vec<String>,
    pub unfinished: usize,
    pub only_here: usize,
}

impl Unshared {
    pub(crate) fn of<'a>(all: impl Iterator<Item = &'a One>) -> Unshared {
        let mut sum = Unshared::default();
        for one in all {
            let Some(status) = &one.status else { continue };
            // One on its way is no news.
            if !one.is_running {
                sum.waiting += status.waiting;
            }
            sum.refused
                .extend(status.refused.iter().map(|unsent| unsent.why.clone()));
            sum.unread
                .extend(status.unread.iter().map(|unread| unread.why.clone()));
            sum.unfinished += status.unfinished;
            sum.only_here += status.only_here;
        }
        sum
    }

    pub(crate) fn is_empty(&self) -> bool {
        *self == Unshared::default()
    }
}

/// The saves of a game of the library, for whoever plays it.
#[derive(Clone)]
pub struct Share {
    games: Games,
    key: Key,
}

impl Share {
    pub(crate) fn new(games: Games, key: Key) -> Share {
        Share { games, key }
    }

    /// Shares them now, on a thread of its own. Returns false when they are not to be shared: the
    /// server does not have the game, or there is no server.
    pub fn go(&self, lent: &Arc<Lent>) -> bool {
        if self.games.listed(&self.key).is_none() {
            return false;
        }
        let (games, key, lent) = (self.games.clone(), self.key, lent.clone());
        thread::spawn(move || games.share(&key, &lent, true));
        true
    }

    /// How many runs ended, to know that another did.
    pub fn ended(&self) -> u64 {
        let state = self.games.state();
        state.shared.get(&self.key).map_or(0, |one| one.ended)
    }

    pub fn offer(&self) -> Option<Newer> {
        self.games.state().shared.get(&self.key)?.offer.clone()
    }

    /// What could be offered now, without waiting for what is still on its way.
    pub fn here(&self, lent: &Lent) -> Option<Newer> {
        let (sync, ..) = self.games.sync(&self.key, lent)?;
        let newer = sync.newer().ok().flatten();
        newer.filter(|newer| newer.entry.is_some())
    }

    /// Whether a save to offer is known to be on its way.
    pub fn is_coming(&self) -> bool {
        let state = self.games.state();
        state.shared.get(&self.key).is_some_and(|one| one.is_coming)
    }

    /// Whether the player ever said from where this game goes on, here or on the server.
    pub fn is_answered(&self, lent: &Lent) -> bool {
        let found = self.games.sync(&self.key, lent);
        found.is_none_or(|(sync, ..)| sync.is_answered())
    }

    /// The game was started from this entry, or went back to it: that may be an answer, after which
    /// what was held back leaves.
    pub fn played_from(&self, lent: &Arc<Lent>, id: &EntryId) {
        if let Some((sync, ..)) = self.games.sync(&self.key, lent)
            && !sync.is_answered()
        {
            // Should the disk refuse it, it is asked another day.
            let _ = sync.played_from(id);
            if sync.is_answered() {
                self.go(lent);
            }
        }
    }

    /// The game cannot go on from this moment of the server: the save it goes with is offered
    /// instead.
    pub fn does_not_open(&self, lent: &Lent, id: &EntryId) {
        if let Some((sync, ..)) = self.games.sync(&self.key, lent) {
            // Should the disk refuse it, it is offered once more, and fails again.
            let _ = sync.does_not_open(id);
        }
    }

    /// Looks for what to offer again, in what is known without the network: the game starts from
    /// another save.
    pub fn look_again(&self, lent: &Lent) {
        if let Some((sync, source, _)) = self.games.sync(&self.key, lent) {
            self.games.decide(&self.key, &sync, &source);
        }
    }

    /// The player goes on from what is here.
    pub fn stay(&self, lent: &Arc<Lent>, offered: &Newer) {
        let deciding = self.games.deciding(&self.key);
        let deciding = lock(&deciding);
        if let Some((sync, ..)) = self.games.sync(&self.key, lent) {
            // Should the disk refuse it, the same save is offered another day.
            let _ = sync.stay(offered);
        }
        self.games.change(|state| {
            state.shared.entry(self.key).or_default().offer = None;
        });
        drop(deciding);
        // What waited for the answer.
        self.go(lent);
    }
}

type Found = (Sync, Arc<dyn Source>, Key);

impl Games {
    pub(crate) fn plays_in(&self, folders: Folders) {
        self.state().folders = Some(folders);
    }

    /// What the server calls the game.
    fn listed(&self, key: &Key) -> Option<(Arc<dyn Source>, Key)> {
        let (library, source) = {
            let state = self.state();
            (state.library.clone()?, state.source.clone()?)
        };
        Some((source, listed_in(&library, key)?))
    }

    /// Notes whose the saves made here are, before anything is shared with this account.
    pub(crate) fn turn_to(&self, signed: &Signed) {
        let Some(folders) = self.state().folders.clone() else {
            return;
        };
        let shared = folders.data.join(SHARED);
        let file = shared.join(ACCOUNTS);
        let mut accounts = Accounts::read(&file);
        let other = signed.other_name();
        let account = signed.account().unwrap_or_else(|| other.clone());
        // What was noted before the server said who the player is.
        let has_new_name = accounts.rename(&other, &account);
        move_folders(&shared.join(&other), &shared.join(&account));
        if accounts.turn_to(&account, &folders.saves()) || has_new_name {
            // Should the disk refuse it, this is done again at the next launch: what is made until
            // then stays here, and nothing goes to the wrong one.
            let _ = accounts.write(&file);
        }
        self.state().accounts = accounts;
    }

    fn sync(&self, key: &Key, lent: &Lent) -> Option<Found> {
        // Together: what is of one account never goes to the server of another.
        let (library, source, account, data) = {
            let state = self.state();
            (
                state.library.clone()?,
                state.source.clone()?,
                state.account.clone()?,
                state.folders.as_ref()?.data.clone(),
            )
        };
        let listed = listed_in(&library, key)?;
        let folder = data.join(SHARED).join(&account).join(lent.game());
        let (games, game) = (self.clone(), lent.game().to_string_lossy().into_owned());
        // Asked at each save: the player may sign in to another account during a run.
        let is_theirs =
            move |entry: &Entry| games.state().accounts.is_of(&account, &game, entry.order);
        let plays = Plays {
            emulator: emulator(lent.console),
            game: lent.game().to_string_lossy().into_owned(),
        };
        let sync = Sync::open(&lent.timeline, &folder)
            .sending(is_theirs)
            .with_moments(plays);
        Some((sync, source, listed))
    }

    fn deciding(&self, key: &Key) -> Arc<Mutex<()>> {
        let mut state = self.state();
        state.shared.entry(*key).or_default().deciding.clone()
    }

    fn decide(&self, key: &Key, sync: &Sync, source: &Arc<dyn Source>) {
        let deciding = self.deciding(key);
        let _deciding = lock(&deciding);
        let newer = sync.newer().ok().flatten();
        let is_coming = newer.as_ref().is_some_and(|newer| newer.entry.is_none());
        // Nobody can play from one that is still on its way.
        let offer = newer.filter(|newer| newer.entry.is_some());
        self.tell(key, source, |one| {
            let changes = one.offer != offer;
            (one.offer, one.is_coming) = (offer, is_coming);
            changes
        });
    }

    /// Wakes the interface only for what it does not know. What a source before this one still has
    /// to say is for nobody.
    fn tell(&self, key: &Key, source: &Arc<dyn Source>, tell: impl FnOnce(&mut One) -> bool) {
        let changes = {
            let mut state = self.state();
            state.is_from(source) && tell(state.shared.entry(*key).or_default())
        };
        if changes {
            self.change(|_| ());
        }
    }

    /// `insists`: asks the server even if it did not answer the last time.
    fn share(&self, key: &Key, lent: &Lent, insists: bool) {
        {
            let mut state = self.state();
            let one = state.shared.entry(*key).or_default();
            if one.is_running {
                one.again = true;
                return;
            }
            one.is_running = true;
        }
        loop {
            self.share_once(key, lent, insists);
            let again = self.change(|state| {
                let one = state.shared.entry(*key).or_default();
                one.ended += 1;
                one.is_running = std::mem::take(&mut one.again);
                one.is_running
            });
            if !again {
                return;
            }
        }
    }

    fn share_once(&self, key: &Key, lent: &Lent, insists: bool) {
        let Some((sync, source, listed)) = self.sync(key, lent) else {
            return;
        };
        let asks = match self.look().server {
            // Asking again would only say it again.
            Server::SignedOut => false,
            Server::Unreachable => insists,
            Server::Silent | Server::Reached => true,
        };
        let see = || {
            let status = Some(sync.status());
            self.tell(key, &source, |one| {
                let changes = one.status != status;
                one.status = status;
                changes
            });
        };
        // What is known already does not wait for the network.
        see();
        self.decide(key, &sync, &source);
        if !asks {
            return;
        }
        let done = sync.run(&*source, &listed, &|| {
            see();
            // The newest comes first: what follows, and what leaves then, may take its time.
            if matches!(sync.status().doing, Doing::Receiving(_) | Doing::Sending(_)) {
                self.decide(key, &sync, &source);
            }
        });
        self.decide(key, &sync, &source);
        self.change(|state| {
            if !state.is_from(&source) {
                return;
            }
            match done {
                Ok(_) => state.look.server = Server::Reached,
                Err(SyncError::Source(Error::SignedOut)) => state.look.server = Server::SignedOut,
                Err(SyncError::Source(Error::Offline)) => state.look.server = Server::Unreachable,
                // Of one save or of this device: the saves say it.
                Err(_) => {}
            }
        });
    }

    /// Shares the saves of these games, one after the other, if they were ever opened here.
    fn share_all(&self, which: impl Fn(&kept::Game) -> bool) {
        let (library, folders) = {
            let state = self.state();
            match (&state.library, &state.folders) {
                (Some(library), Some(folders)) => (library.clone(), folders.clone()),
                _ => return,
            }
        };
        let is_it = |game: &kept::Game| {
            game.listed.is_some()
                && folder_of(game, &folders).is_some_and(|folder| folder.is_dir())
                && which(game)
        };
        let games = library.games();
        let keys = games.iter().filter(|game| is_it(game)).map(|game| game.key);
        let starts = {
            let mut state = self.state();
            for key in keys {
                if !state.to_share.contains(&key) {
                    state.to_share.push_back(key);
                }
            }
            let starts = !state.is_sharing && !state.to_share.is_empty();
            state.is_sharing |= starts;
            starts
        };
        if starts {
            let games = self.clone();
            thread::spawn(move || while games.share_next(&library, &folders) {});
        }
    }

    pub(crate) fn share_everything(&self) {
        self.share_all(|_| true);
    }

    /// The app is in front again, or there is a network again: what waits leaves, and what the
    /// player is about to play, or plays, is looked for.
    pub(crate) fn share_what_matters(&self) {
        let (waiting, last) = {
            let state = self.state();
            let waits = |one: &One| one.status.as_ref().is_some_and(|s| s.waiting > 0);
            let waiting = state.shared.iter().filter(|(_, one)| waits(one));
            let waiting: Vec<Key> = waiting.map(|(key, _)| *key).collect();
            let games = state.library.as_ref().map(kept::Library::games);
            let games = games.unwrap_or_default();
            let last = games.iter().max_by_key(|game| game.last_played);
            (waiting, last.map(|game| game.key))
        };
        let folders = self.state().folders.clone();
        self.share_all(|game| {
            let folder = folders.as_ref().and_then(|it| folder_of(game, it));
            waiting.contains(&game.key)
                || last == Some(game.key)
                || folder.is_some_and(|folder| Lent::is_lent(&folder))
        });
    }

    /// Returns whether there was one.
    fn share_next(&self, library: &kept::Library, folders: &Folders) -> bool {
        let key = {
            let mut state = self.state();
            let key = state.to_share.pop_front();
            state.is_sharing = key.is_some();
            key
        };
        let Some(key) = key else { return false };
        let games = library.games();
        let game = games.iter().find(|game| game.key == key);
        let folder = game.and_then(|game| Some((game.console, folder_of(game, folders)?)));
        if let Some((console, folder)) = folder {
            // Whoever has them open now shares them, or the next time does.
            if let Ok((console, timeline)) = open_folder(&folder, system_of(console)) {
                self.share(&key, &lend(folder, console, timeline), false);
            }
        }
        true
    }
}

/// What plays the games of this console here.
fn emulator(console: Console) -> Emulator {
    if cfg!(test) {
        // The tests play with a core of their own.
        return Emulator {
            name: "Fake core".into(),
            version: "2.0".into(),
        };
    }
    cartouche_emu::pinned(match console {
        Console::Gba => System::Gba,
        Console::Ds => System::Ds,
    })
}

/// Moves each folder of `from` that `to` does not have. Done again at each launch, so that one that
/// was cut short goes on.
fn move_folders(from: &Path, to: &Path) {
    let folders = match std::fs::read_dir(from) {
        Ok(folders) if from != to => folders,
        _ => return,
    };
    // One that stays only makes the server be read again, and the question be asked again.
    let _ = std::fs::create_dir_all(to);
    for folder in folders.flatten() {
        let to = to.join(folder.file_name());
        if !to.exists() {
            let _ = std::fs::rename(folder.path(), to);
        }
    }
}

/// What the server calls the game, if it has it.
fn listed_in(library: &kept::Library, key: &Key) -> Option<Key> {
    let games = library.games();
    games.iter().find(|game| game.key == *key)?.listed
}

impl Games {
    /// Where the saves of a game that is here are, whether it was ever played or not.
    pub(crate) fn saves_of(&self, key: &Key) -> Option<(System, std::path::PathBuf)> {
        let (library, folders) = {
            let state = self.state();
            (state.library.clone()?, state.folders.clone()?)
        };
        let games = library.games();
        let game = games.iter().find(|game| game.key == *key)?;
        Some((system_of(game.console), folder_of(game, &folders)?))
    }
}

fn system_of(console: kept::Console) -> System {
    match console {
        kept::Console::Gba => System::Gba,
        kept::Console::Ds => System::Ds,
    }
}

pub(crate) fn folder_of(game: &kept::Game, folders: &Folders) -> Option<std::path::PathBuf> {
    match &game.place {
        kept::Place::OnDevice { game, .. } => Some(folders.saves_of(&game.to_string())),
        kept::Place::Elsewhere { .. } => None,
    }
}

impl State {
    pub(crate) fn is_from(&self, source: &Arc<dyn Source>) -> bool {
        let is_it = |now: &Arc<dyn Source>| Arc::ptr_eq(now, source);
        self.source.as_ref().is_some_and(is_it)
    }
}
