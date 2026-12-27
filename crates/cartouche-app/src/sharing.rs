//! The saves of the player's games, shared with their server by themselves: when, and what the
//! interface knows of it. How is `cartouche-sync`'s.
//!
//! A game has one run at a time, on a thread that waits for the network in everyone's place. What
//! is asked meanwhile makes it go round once more. Nothing here keeps anyone from playing.

use std::sync::{Arc, Mutex};
use std::thread;

use cartouche_library::{self as kept, Error, Key, Source};
use cartouche_sync::{Doing, Error as SyncError, Newer, Status, Sync};

use crate::games::{Games, Server, State, lock};
use crate::play::{Folders, Lent, lend, open_folder};

/// Where the games of the server and their saves are on this device.
const SHARED: &str = "shared";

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
    /// Held while the offer is looked for or answered: an old one never comes back.
    deciding: Arc<Mutex<()>>,
}

#[cfg(test)]
impl One {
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

    /// Looks for what to offer again, in what is known without the network: the game starts from
    /// another save.
    pub fn look_again(&self, lent: &Lent) {
        if let Some((sync, ..)) = self.games.sync(&self.key, lent) {
            self.games.decide(&self.key, &sync);
        }
    }

    /// The player goes on from what is here.
    pub fn stay(&self, lent: &Lent, offered: &Newer) {
        let deciding = self.games.deciding(&self.key);
        let _deciding = lock(&deciding);
        if let Some((sync, ..)) = self.games.sync(&self.key, lent) {
            // Should the disk refuse it, the same save is offered another day.
            let _ = sync.stay(offered);
        }
        self.games.change(|state| {
            state.shared.entry(self.key).or_default().offer = None;
        });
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
        let games = library.games();
        Some((source, games.iter().find(|game| game.key == *key)?.listed?))
    }

    fn sync(&self, key: &Key, lent: &Lent) -> Option<Found> {
        let (source, listed) = self.listed(key)?;
        let folder = {
            let state = self.state();
            let data = &state.folders.as_ref()?.data;
            data.join(SHARED).join(state.account.as_ref()?)
        };
        let sync = Sync::open(&lent.timeline, &folder.join(lent.game()));
        Some((sync, source, listed))
    }

    fn deciding(&self, key: &Key) -> Arc<Mutex<()>> {
        let mut state = self.state();
        state.shared.entry(*key).or_default().deciding.clone()
    }

    fn decide(&self, key: &Key, sync: &Sync) {
        let deciding = self.deciding(key);
        let _deciding = lock(&deciding);
        let newer = sync.newer().ok().flatten();
        // Nobody can play from one that is still on its way.
        let offer = newer.filter(|newer| newer.entry.is_some());
        self.tell(key, |one| {
            let changes = one.offer != offer;
            one.offer = offer;
            changes
        });
    }

    /// Wakes the interface only for what it does not know.
    fn tell(&self, key: &Key, tell: impl FnOnce(&mut One) -> bool) {
        let changes = tell(self.state().shared.entry(*key).or_default());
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
            self.tell(key, |one| {
                let changes = one.status != status;
                one.status = status;
                changes
            });
        };
        // What is known already does not wait for the network.
        see();
        self.decide(key, &sync);
        if !asks {
            return;
        }
        let done = sync.run(&*source, &listed, &|| {
            see();
            // All that came is here: what leaves now may take its time.
            if matches!(sync.status().doing, Doing::Sending(_)) {
                self.decide(key, &sync);
            }
        });
        self.decide(key, &sync);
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
            let system = match console {
                kept::Console::Gba => cartouche_emu::System::Gba,
                kept::Console::Ds => cartouche_emu::System::Ds,
            };
            // Whoever has them open now shares them, or the next time does.
            if let Ok((console, timeline)) = open_folder(&folder, system) {
                self.share(&key, &lend(folder, console, timeline), false);
            }
        }
        true
    }
}

fn folder_of(game: &kept::Game, folders: &Folders) -> Option<std::path::PathBuf> {
    match &game.place {
        kept::Place::OnDevice { game, .. } => Some(folders.saves_of(&game.to_string())),
        kept::Place::Elsewhere { .. } => None,
    }
}

impl State {
    fn is_from(&self, source: &Arc<dyn Source>) -> bool {
        let is_it = |now: &Arc<dyn Source>| Arc::ptr_eq(now, source);
        self.source.as_ref().is_some_and(is_it)
    }
}
