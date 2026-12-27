//! Whose the saves made on this device are: what was made while signed in to one account is not sent
//! to another.
//!
//! Entries never move in the list of a game. So it is enough to keep, each time another account
//! takes the place of one, how far the list of each game went.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use cartouche_core::newest_place;
use cartouche_emu::{Disk, RealDisk};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Accounts {
    /// The last one signed in to. `None` before the first, which takes all that was made until then.
    now: Option<String>,
    /// Those before, the oldest first.
    before: Vec<Ended>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Ended {
    account: String,
    /// The place of the newest entry of each game then.
    until: BTreeMap<String, u64>,
}

impl Accounts {
    /// One that cannot be read says nothing of what was made before: it belongs to nobody. Nor does
    /// one that is gone while the folders of the accounts, beside it, are there.
    pub(crate) fn read(file: &Path) -> Accounts {
        let nobody = || Accounts {
            now: Some(String::new()),
            before: Vec::new(),
        };
        match std::fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| nobody()),
            Err(error) if error.kind() == io::ErrorKind::NotFound && !has_folders(file) => {
                Accounts::default()
            }
            Err(_) => nobody(),
        }
    }

    pub(crate) fn write(&self, file: &Path) -> io::Result<()> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let bytes = serde_json::to_vec(self).map_err(io::Error::from)?;
        RealDisk.write_atomic(file, &bytes)
    }

    /// The player is signed in to this one. `saves` holds a folder for each game. Returns whether
    /// anything changed.
    pub(crate) fn turn_to(&mut self, account: &str, saves: &Path) -> bool {
        if self.now.as_deref() == Some(account) {
            return false;
        }
        if let Some(ended) = self.now.replace(account.to_owned()) {
            let games = std::fs::read_dir(saves).into_iter().flatten().flatten();
            let until = games.map(|game| {
                let name = game.file_name().to_string_lossy().into_owned();
                // What cannot be counted now is not sent to someone else for that.
                (name, newest_place(&game.path()).unwrap_or(u64::MAX))
            });
            self.before.push(Ended {
                account: ended,
                until: until.collect(),
            });
        }
        true
    }

    /// The two are the same player: the first name is not used any more. Returns whether anything
    /// changed.
    pub(crate) fn rename(&mut self, old: &str, new: &str) -> bool {
        let names = self.now.iter_mut();
        let names = names.chain(self.before.iter_mut().map(|ended| &mut ended.account));
        let mut changes = false;
        for name in names.filter(|name| *name == old && old != new) {
            new.clone_into(name);
            changes = true;
        }
        changes
    }

    /// Whether the entry at this place of a game was made for this account.
    pub(crate) fn is_of(&self, account: &str, game: &str, place: u64) -> bool {
        let was_there = |ended: &&Ended| ended.until.get(game).is_some_and(|end| place <= *end);
        match self.before.iter().find(was_there) {
            Some(ended) => ended.account == account,
            None => self.now.as_deref() == Some(account),
        }
    }
}

fn has_folders(file: &Path) -> bool {
    match file.parent().map(std::fs::read_dir) {
        Some(Ok(mut beside)) => beside.any(|it| it.is_ok_and(|it| it.path().is_dir())),
        Some(Err(error)) => error.kind() != io::ErrorKind::NotFound,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_entries(saves: &Path, game: &str, count: u64) {
        let entries = saves.join(game).join("entries");
        std::fs::create_dir_all(&entries).unwrap();
        for n in 1..=count {
            std::fs::write(entries.join(format!("{n:08}-{n:032x}.zip")), b"").unwrap();
        }
    }

    #[test]
    fn each_account_has_what_was_made_while_it_was_there() {
        let folder = tempfile::tempdir().unwrap();
        let (saves, file) = (folder.path().join("saves"), folder.path().join("a/b.json"));
        has_entries(&saves, "old", 2);
        let mut accounts = Accounts::read(&file);
        assert!(accounts.turn_to("first", &saves));
        assert!(accounts.is_of("first", "old", 1), "all from before it");
        has_entries(&saves, "old", 3);
        assert!(accounts.turn_to("second", &saves));
        accounts.write(&file).unwrap();

        let mut accounts = Accounts::read(&file);
        assert!(!accounts.turn_to("second", &saves), "a launch is no change");
        has_entries(&saves, "old", 5);
        has_entries(&saves, "new", 1);
        assert!(accounts.turn_to("first", &saves));
        let whose = |game: &str, place| {
            let is_of = |account: &&str| accounts.is_of(account, game, place);
            ["first", "second"]
                .into_iter()
                .filter(is_of)
                .collect::<Vec<_>>()
        };
        let of_old: Vec<_> = (1..=6).flat_map(|place| whose("old", place)).collect();
        assert_eq!(
            of_old,
            ["first", "first", "first", "second", "second", "first"]
        );
        assert_eq!(
            (whose("new", 1), whose("new", 2)),
            (vec!["second"], vec!["first"])
        );
    }

    #[test]
    fn a_player_who_gets_another_name_keeps_all_that_is_theirs() {
        let folder = tempfile::tempdir().unwrap();
        let saves = folder.path().join("saves");
        has_entries(&saves, "game", 1);
        let mut accounts = Accounts::default();
        accounts.turn_to("player", &saves);
        accounts.turn_to("device", &saves);
        has_entries(&saves, "game", 2);
        accounts.turn_to("other", &saves);
        has_entries(&saves, "game", 3);
        assert!(accounts.rename("device", "player"));
        assert!(!accounts.rename("device", "player"), "only once");
        let is_theirs = |place| accounts.is_of("player", "game", place);
        assert_eq!([1, 2, 3].map(is_theirs), [true, true, false]);
        assert!(accounts.is_of("other", "game", 3));
    }

    #[test]
    fn a_file_that_is_gone_is_a_first_use_only_without_any_account_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        let file = shared.join("accounts.json");
        assert_eq!(Accounts::read(&file), Accounts::default());
        std::fs::create_dir(&shared).unwrap();
        assert_eq!(Accounts::read(&file), Accounts::default());
        std::fs::create_dir(shared.join("someone")).unwrap();
        assert_eq!(Accounts::read(&file).now.as_deref(), Some(""));
    }

    #[test]
    fn a_damaged_file_gives_nothing_away() {
        let folder = tempfile::tempdir().unwrap();
        let (saves, file) = (folder.path().join("saves"), folder.path().join("b.json"));
        has_entries(&saves, "game", 2);
        std::fs::write(&file, b"{\"now\":").unwrap();
        let mut accounts = Accounts::read(&file);
        accounts.turn_to("someone", &saves);
        assert!(!accounts.is_of("someone", "game", 2));
        assert!(accounts.is_of("someone", "game", 3));
    }
}
