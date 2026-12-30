//! Made-up saves, a made-up server, temporary folders. Every step of a test closes the app and opens
//! it again, unless it says otherwise.

use std::fs::File;
use std::io::{self, Cursor, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cartouche_core::{Entry, EntryId, Kind, Listed as Line, Place, Session, Timeline};
use cartouche_emu::{Disk, Output, Picture, RealDisk, System};
use cartouche_library::{
    Body, Error as SourceError, Key, Listing, NewSave, Save, SaveId, SaveKey, Source,
};

use super::*;

/// How many steps the app lives: from the last one on, nothing works.
struct Life {
    left: usize,
    dead: bool,
}

#[derive(Clone)]
struct Mortal(Arc<Mutex<Life>>);

impl Mortal {
    fn new(left: usize) -> Self {
        Mortal(Arc::new(Mutex::new(Life { left, dead: false })))
    }

    fn step(&self) -> io::Result<()> {
        let mut life = self.0.lock().unwrap();
        life.dead |= life.left == 0;
        if life.dead {
            return Err(io::Error::other("stopped here"));
        }
        life.left -= 1;
        Ok(())
    }

    fn is_dead(&self) -> bool {
        self.0.lock().unwrap().dead
    }
}

/// A write that is stopped has written half.
impl Disk for Mortal {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let was_dead = self.is_dead();
        if let Err(stopped) = self.step() {
            if !was_dead {
                std::fs::write(path, &bytes[..bytes.len() / 2])?;
            }
            return Err(stopped);
        }
        RealDisk.write(path, bytes)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.remove(path)
    }
}

/// A disk with no space left.
struct Full;

impl Disk for Full {
    fn write(&mut self, _: &Path, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::StorageFull.into())
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        RealDisk.rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        RealDisk.remove(path)
    }
}

type Fails = Box<dyn Fn(&[u8]) -> Option<SourceError> + Send>;

struct There {
    save: Save,
    bytes: Vec<u8>,
}

/// A server as the trait describes it.
#[derive(Default)]
struct Inner {
    saves: Vec<There>,
    forgets_ids: bool,
    /// The whole server.
    down: Option<SourceError>,
    /// For the bytes sent, or fetched.
    refuses: Option<Fails>,
    fails: Option<Fails>,
    /// Every upload that was tried, by its first byte.
    uploads: Vec<u8>,
    downloads: usize,
}

#[derive(Default)]
struct Server(Mutex<Inner>);

impl Server {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap()
    }

    /// A save another app put there.
    fn has(&self, name: &str, seconds: u64, bytes: &[u8]) {
        let mut inner = self.inner();
        let key = SaveKey::of(&[&inner.saves.len().to_string(), name]);
        inner.saves.push(There {
            save: Save {
                key,
                id: None,
                made: at(seconds),
                size: bytes.len() as u64,
                origin: Some("A handheld".into()),
                emulator: Some("melonDS".into()),
                core: None,
                file_name: name.into(),
            },
            bytes: bytes.to_vec(),
        });
    }

    /// The first byte of each save, in the order of arrival.
    fn contents(&self) -> Vec<u8> {
        self.inner()
            .saves
            .iter()
            .map(|there| there.bytes[0])
            .collect()
    }
}

impl Source for Server {
    fn list(&self) -> Result<Listing, SourceError> {
        unreachable!("the saves of one game need no list of games")
    }
    fn game(&self, _: &Key, _: u64) -> Result<Body, SourceError> {
        unreachable!()
    }
    fn cover(&self, _: &Key) -> Result<Vec<u8>, SourceError> {
        unreachable!()
    }

    fn saves(&self, _: &Key) -> Result<Vec<Save>, SourceError> {
        let inner = self.inner();
        match &inner.down {
            Some(error) => Err(error.clone()),
            // In any order.
            None => Ok(inner.saves.iter().rev().map(|t| t.save.clone()).collect()),
        }
    }

    fn save(&self, _: &Key, key: &SaveKey) -> Result<Vec<u8>, SourceError> {
        let mut inner = self.inner();
        inner.downloads += 1;
        let there = inner.saves.iter().find(|there| there.save.key == *key);
        let bytes = there.ok_or(SourceError::NotFound)?.bytes.clone();
        match inner.fails.as_ref().and_then(|fails| fails(&bytes)) {
            Some(error) => Err(error),
            None => Ok(bytes),
        }
    }

    fn send_save(&self, _: &Key, new: &NewSave) -> Result<Save, SourceError> {
        let mut inner = self.inner();
        inner.uploads.push(new.bytes[0]);
        if let Some(error) = inner.refuses.as_ref().and_then(|fails| fails(new.bytes)) {
            return Err(error);
        }
        let made = at(new.made.duration_since(UNIX_EPOCH).unwrap().as_secs());
        let newest = inner.saves.iter().map(|there| there.save.made).max();
        let same = inner.saves.iter().find(|there| {
            there.bytes == new.bytes && (there.save.made == made || Some(there.save.made) == newest)
        });
        if let Some(there) = same {
            return Ok(there.save.clone());
        }
        let save = Save {
            key: SaveKey::of(&["sent", &new.id.to_string()]),
            id: (!inner.forgets_ids).then_some(new.id),
            made,
            size: new.bytes.len() as u64,
            origin: Some("Another Cartouche".into()),
            emulator: None,
            core: None,
            file_name: "sent.sav".into(),
        };
        inner.saves.push(There {
            save: save.clone(),
            bytes: new.bytes.to_vec(),
        });
        Ok(save)
    }
}

/// The way to the server of an app that may be stopped: before a request, or before its answer.
struct Way<'a>(&'a Server, Mortal);

impl Way<'_> {
    fn go<T>(&self, ask: impl FnOnce(&Server) -> Result<T, SourceError>) -> Result<T, SourceError> {
        self.1.step().map_err(|_| SourceError::Cut)?;
        let answer = ask(self.0);
        self.1.step().map_err(|_| SourceError::Cut)?;
        answer
    }
}

impl Source for Way<'_> {
    fn list(&self) -> Result<Listing, SourceError> {
        self.0.list()
    }
    fn game(&self, game: &Key, from: u64) -> Result<Body, SourceError> {
        self.0.game(game, from)
    }
    fn cover(&self, game: &Key) -> Result<Vec<u8>, SourceError> {
        self.0.cover(game)
    }
    fn saves(&self, game: &Key) -> Result<Vec<Save>, SourceError> {
        self.go(|server| server.saves(game))
    }
    fn save(&self, game: &Key, save: &SaveKey) -> Result<Vec<u8>, SourceError> {
        self.go(|server| server.save(game, save))
    }
    fn send_save(&self, game: &Key, save: &NewSave) -> Result<Save, SourceError> {
        self.go(|server| server.send_save(game, save))
    }
}

struct Device(tempfile::TempDir);

impl Device {
    /// On which the player already said from where the game goes on.
    fn new() -> Self {
        let device = Device::fresh();
        device.has_answered();
        device
    }

    fn fresh() -> Self {
        Device(tempfile::tempdir().unwrap())
    }

    fn has_answered(&self) {
        let folder = self.0.path().join("sync");
        std::fs::create_dir_all(&folder).unwrap();
        let answers = br#"{"stayed":[],"first":"Stayed"}"#;
        std::fs::write(folder.join("answers.json"), answers).unwrap();
    }

    fn timeline(&self) -> Timeline {
        Timeline::open(&self.0.path().join("game"), System::Ds).unwrap()
    }

    fn sync(&self) -> Sync {
        Sync::open(&self.timeline(), &self.0.path().join("sync"))
    }

    fn put(&self, name: &str, seconds: u64, bytes: &[u8]) {
        let folder = self.0.path().join("game");
        std::fs::create_dir_all(&folder).unwrap();
        let mut file = File::create(folder.join(name)).unwrap();
        file.write_all(bytes).unwrap();
        file.set_modified(at(seconds)).unwrap();
    }

    /// The game saves, and the app is left.
    fn plays(&self, seconds: u64, bytes: &[u8]) {
        self.put("game.sav", seconds, bytes);
        self.timeline();
    }

    fn run(&self, server: &Server) -> Result<Done, Error> {
        self.sync().run(server, &game(), &|| ())
    }

    /// What nothing stops.
    fn shares(&self, server: &Server) -> Done {
        self.run(server).unwrap()
    }

    /// The oldest first. Fails if one cannot be read.
    fn entries(&self) -> Vec<Entry> {
        let list = self.timeline().list().into_iter().rev();
        list.map(|line| match line {
            Line::Entry(entry) => entry,
            Line::Unreadable { why, .. } => panic!("{why}"),
        })
        .collect()
    }

    fn contents(&self) -> Vec<u8> {
        let timeline = self.timeline();
        let entries = timeline.list().into_iter().rev();
        entries
            .map(|line| match line {
                Line::Entry(entry) => timeline.export(&entry.id).unwrap()[0],
                Line::Unreadable { why, .. } => panic!("{why}"),
            })
            .collect()
    }

    /// The file of this entry is gone.
    fn loses(&self, entry: &Entry) {
        let id = entry.id.to_string();
        let files = std::fs::read_dir(self.0.path().join("game/entries")).unwrap();
        let mut paths = files.map(|file| file.unwrap().path());
        let is_it = |path: &std::path::PathBuf| path.to_str().unwrap().contains(&id);
        std::fs::remove_file(paths.find(is_it).unwrap()).unwrap();
    }

    fn forgets_what_was_done(&self) {
        std::fs::remove_dir_all(self.0.path().join("sync")).unwrap();
        self.has_answered();
    }
}

fn game() -> Key {
    Key::of_place(&["a game"])
}

/// A made-up save of 512 bytes.
fn save(n: u8) -> Vec<u8> {
    vec![n; 512]
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

const NOTHING: Done = Done {
    received: 0,
    sent: 0,
};

// What is there comes here.

#[test]
fn a_first_import_makes_an_entry_of_every_save_with_its_time_and_where_it_comes_from() {
    let (server, device) = (Server::default(), Device::new());
    server.has("Comet Drift.sav", 300, &save(3));
    server.has("Comet Drift.srm", 100, &save(1));
    server.has(
        "Comet Drift.zip",
        200,
        &zip_of(&[("x/Comet Drift.sav", &save(2))]),
    );
    assert_eq!(device.shares(&server).received, 3);

    let entries = device.entries();
    let times: Vec<_> = entries.iter().map(|entry| entry.time).collect();
    assert_eq!(times, [at(100), at(200), at(300)], "the oldest first");
    assert_eq!(device.contents(), [1, 2, 3]);
    for entry in &entries {
        assert_eq!(entry.from.as_deref(), Some("A handheld (melonDS)"));
    }
    // The player picks: the game does not start from any of them by itself.
    assert_eq!(device.timeline().current_save().unwrap(), None);
    assert!(!device.0.path().join("game/game.sav").exists());
    // Reading sent nothing, and the next time nothing is fetched again.
    assert!(server.inner().uploads.is_empty());
    assert_eq!(device.shares(&server), NOTHING);
    assert_eq!(server.inner().downloads, 3);
}

#[test]
fn a_save_that_is_not_one_is_passed_over_with_its_reason_and_stops_no_other() {
    let (server, device) = (Server::default(), Device::new());
    let mut damaged = zip_of(&[("a.sav", &save(9))]);
    damaged.truncate(60);
    for (n, (name, bytes)) in [
        ("damaged.zip", damaged),
        (
            "two.zip",
            zip_of(&[("a.sav", &save(1)), ("b.srm", &save(2))]),
        ),
        ("none.zip", zip_of(&[("folder/", b"")])),
        ("huge.zip", zip_of(&[("a.sav", &vec![0; 9 << 20])])),
        ("page.sav", b"<html>".to_vec()),
    ]
    .into_iter()
    .enumerate()
    {
        server.has(name, n as u64, &bytes);
    }
    server.has("good.sav", 50, &save(7));
    assert_eq!(device.shares(&server).received, 1);
    assert_eq!(device.contents(), [7]);

    let status = device.sync().status();
    assert_eq!((status.trouble, status.waiting), (None, 0));
    let passed = status.passed_over;
    let said: Vec<_> = passed
        .iter()
        .map(|p| (&*p.name, &*p.why, p.again))
        .collect();
    assert_eq!(
        said[..4],
        [
            ("damaged.zip", "the zip cannot be read", false),
            ("two.zip", "the zip holds several saves", false),
            ("none.zip", "the zip holds no save", false),
            ("huge.zip", "it is larger than any save", false),
        ]
    );
    assert!(
        said[4].1.contains("not a save of this game: it is 6 bytes"),
        "{said:?}"
    );
    // They are not fetched each time.
    let before = server.inner().downloads;
    device.shares(&server);
    assert_eq!(server.inner().downloads, before);
}

#[test]
fn a_save_of_another_size_than_the_games_own_is_passed_over() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    server.has("other.sav", 5, &[2; 8192]);
    server.has("same.sav", 6, &save(3));
    device.shares(&server);
    assert_eq!(device.contents(), [1, 3]);
    let passed = &device.sync().status().passed_over[0];
    assert!(passed.why.contains("it is 8 KB"), "{}", passed.why);
}

#[test]
fn a_save_that_cannot_be_fetched_is_said_and_tried_again_after_the_others() {
    let (server, device) = (Server::default(), Device::new());
    for n in 1..=5 {
        server.has(&format!("{n}.sav"), u64::from(n), &save(n));
    }
    device.plays(100, &save(9));
    // The four oldest break the server.
    server.inner().fails = Some(Box::new(|b| (b[0] < 5).then_some(SourceError::Unavailable)));
    assert_eq!(device.run(&server), Err(SourceError::Unavailable.into()));
    assert_eq!(
        server.contents()[5..],
        [9],
        "this device's own leaves all the same"
    );
    device.run(&server).unwrap_err();
    assert_eq!(device.contents(), [9, 5]);
    let passed = device.sync().status().passed_over;
    assert_eq!(passed.len(), 4);
    assert!(passed.iter().all(|passed| passed.again));

    server.inner().fails = None;
    assert_eq!(device.shares(&server).received, 4);
    assert_eq!(device.contents().len(), 6);
    assert!(device.sync().status().passed_over.is_empty());
}

#[test]
fn an_import_that_is_cut_goes_on_in_order() {
    let (server, device) = (Server::default(), Device::new());
    for n in 1..=3 {
        server.has(&format!("{n}.sav"), u64::from(n), &save(n));
    }
    server.inner().fails = Some(Box::new(|b| (b[0] == 2).then_some(SourceError::Cut)));
    assert_eq!(device.run(&server), Err(SourceError::Cut.into()));
    assert_eq!(device.contents(), [1, 3], "the newest came first");
    server.inner().fails = None;
    device.shares(&server);
    assert_eq!(device.contents(), [1, 2, 3]);
}

#[test]
fn an_entry_that_was_damaged_here_comes_back_from_the_server() {
    let (server, device) = (Server::default(), Device::new());
    server.has("1.sav", 1, &save(1));
    device.shares(&server);
    let folder = device.0.path().join("game/entries");
    for file in std::fs::read_dir(folder).unwrap() {
        std::fs::write(file.unwrap().path(), b"damaged").unwrap();
    }
    assert_eq!(device.shares(&server).received, 1);
    let list = device.timeline().list();
    assert_eq!(list.len(), 2, "the damaged one is left alone");
    assert!(matches!(&list[0], Line::Entry(entry) if entry.time == at(1)));
}

// What is here goes there.

#[test]
fn what_this_device_sent_never_comes_back_as_a_second_entry() {
    for forgets_ids in [false, true] {
        let (server, device) = (Server::default(), Device::new());
        server.inner().forgets_ids = forgets_ids;
        device.plays(10, &save(1));
        device.plays(20, &save(2));
        assert_eq!(
            device.shares(&server),
            Done {
                received: 0,
                sent: 2
            }
        );
        assert_eq!(server.contents(), [1, 2], "in order");
        assert_eq!(server.inner().saves[1].save.made, at(20));
        let before = device.entries();
        assert_eq!(device.shares(&server), NOTHING);
        // Even when what was done is forgotten.
        device.forgets_what_was_done();
        device.shares(&server);
        assert_eq!(device.shares(&server), NOTHING);
        assert_eq!(device.entries(), before);
        assert_eq!(server.contents(), [1, 2]);
        assert_eq!(device.sync().status().waiting, 0);
    }
}

#[test]
fn an_entry_has_the_same_id_on_every_device() {
    let server = Server::default();
    server.has("elsewhere.sav", 5, &save(5));
    let (phone, computer) = (Device::new(), Device::new());
    phone.plays(10, &save(1));
    phone.shares(&server);
    // The server read its files again: what it calls them is new.
    for (n, there) in server.inner().saves.iter_mut().enumerate() {
        there.save.key = SaveKey::of(&["new", &n.to_string()]);
    }
    computer.shares(&server);
    phone.shares(&server);
    let ids = |device: &Device| {
        let mut ids: Vec<_> = device.entries().iter().map(|e| e.id.to_string()).collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(&phone).len(), 2);
    assert_eq!(ids(&phone), ids(&computer));
}

#[test]
fn two_devices_that_played_apart_both_keep_both_saves() {
    let server = Server::default();
    let (phone, computer) = (Device::new(), Device::new());
    phone.plays(10, &save(1));
    computer.plays(20, &save(2));
    phone.shares(&server);
    computer.shares(&server);
    phone.shares(&server);
    assert_eq!(phone.contents(), [1, 2]);
    assert_eq!(computer.contents(), [2, 1]);
    assert_eq!(server.contents(), [1, 2]);
    assert_eq!(
        phone.entries()[1].from.as_deref(),
        Some("Another Cartouche")
    );
    // Each game still starts from its own save.
    for (device, n) in [(&phone, 1), (&computer, 2)] {
        let timeline = device.timeline();
        let current = timeline.current_save().unwrap().unwrap();
        assert_eq!(timeline.export(&current).unwrap(), save(n));
    }
}

#[test]
fn two_devices_that_make_the_same_save_have_one_entry_each_and_one_on_the_server() {
    let server = Server::default();
    let (phone, computer) = (Device::new(), Device::new());
    phone.plays(10, &save(1));
    computer.plays(20, &save(1));
    phone.shares(&server);
    computer.shares(&server);
    phone.shares(&server);
    computer.shares(&server);
    assert_eq!(server.contents(), [1]);
    for device in [phone, computer] {
        let entries = device.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].from, None);
        assert_eq!(device.sync().status().waiting, 0);
    }
}

#[test]
fn a_save_gone_back_to_on_another_device_is_a_new_entry() {
    let server = Server::default();
    let (phone, computer) = (Device::new(), Device::new());
    phone.plays(10, &save(1));
    phone.shares(&server);
    computer.plays(20, &save(2));
    computer.shares(&server);
    phone.plays(30, &save(3));
    // The computer went back to the first one, and saved it again.
    let id: SaveId = "0123456789abcdef0123456789abcdef".parse().unwrap();
    let bytes = save(1);
    let new = NewSave {
        id,
        bytes: &bytes,
        made: at(40),
    };
    server.send_save(&game(), &new).unwrap();
    phone.shares(&server);
    assert_eq!(phone.contents(), [1, 3, 2, 1]);
    assert_eq!(phone.entries()[3].id.to_string(), id.to_string());
}

#[test]
fn an_unfinished_save_an_imported_one_and_a_received_one_do_not_leave() {
    let (server, device) = (Server::default(), Device::new());
    server.has("theirs.sav", 5, &save(5));
    device.put("game.sav.kept-1", 1, &save(1));
    device.put("game.sav", 2, &save(2));
    device.put("game.sav.unsettled", 3, &save(3));
    device.timeline().import(&save(4)).unwrap();
    assert_eq!(device.sync().status().waiting, 1);
    device.shares(&server);
    device.shares(&server);
    assert_eq!(server.contents(), [5, 2]);
    let mut contents = device.contents();
    contents.sort();
    assert_eq!(contents, [1, 2, 3, 4, 5], "all are still here");
}

#[test]
fn what_waits_survives_days_without_network_and_leaves_in_order() {
    let (server, device) = (Server::default(), Device::new());
    for down in [
        SourceError::Offline,
        SourceError::Unavailable,
        SourceError::SignedOut,
    ] {
        server.inner().down = Some(down.clone());
        let n = device.entries().len() as u8 + 1;
        // A clock that goes back changes nothing to the order.
        device.plays(100 - u64::from(n), &save(n));
        let sync = device.sync();
        for _ in 0..5 {
            assert_eq!(sync.run(&server, &game(), &|| ()), Err(down.clone().into()));
        }
        let status = sync.status();
        assert_eq!(status.trouble, Some(Error::Source(down)));
        assert_eq!((status.waiting, status.refused.len()), (usize::from(n), 0));
    }
    server.inner().down = None;
    assert_eq!(device.shares(&server).sent, 3);
    assert_eq!(server.contents(), [1, 2, 3]);
}

#[test]
fn a_send_that_is_cut_is_tried_again_before_the_others() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    device.plays(20, &save(2));
    server.inner().refuses = Some(Box::new(|_| Some(SourceError::Cut)));
    device.run(&server).unwrap_err();
    assert_eq!(server.inner().uploads, [1]);
    server.inner().refuses = None;
    device.shares(&server);
    assert_eq!(server.contents(), [1, 2]);
}

#[test]
fn a_save_refused_for_good_blocks_no_other_and_is_said() {
    for why in [
        SourceError::Refused,
        SourceError::Conflict,
        SourceError::TooLarge,
    ] {
        let (server, device) = (Server::default(), Device::new());
        for n in 1..=3 {
            device.plays(u64::from(n), &save(n));
        }
        let error = why.clone();
        server.inner().refuses = Some(Box::new(move |b| (b[0] == 1).then(|| error.clone())));
        assert_eq!(device.shares(&server).sent, 2);
        assert_eq!(server.contents(), [2, 3]);
        let status = device.sync().status();
        assert_eq!((status.waiting, status.refused.len()), (0, 1));
        assert_eq!(status.refused[0].entry, device.entries()[0].id);
        assert_eq!(status.refused[0].why, why.to_string());
        // The day the server takes it, it leaves.
        server.inner().refuses = None;
        device.shares(&server);
        assert_eq!(server.contents(), [2, 3, 1]);
        assert!(device.sync().status().refused.is_empty());
    }
}

#[test]
fn a_save_that_breaks_the_server_each_time_ends_up_after_the_others() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(1, &save(1));
    device.plays(2, &save(2));
    server.inner().refuses = Some(Box::new(|b| {
        (b[0] == 1).then_some(SourceError::Unavailable)
    }));
    for _ in 0..2 {
        device.run(&server).unwrap_err();
        assert!(server.contents().is_empty());
    }
    device.shares(&server);
    assert_eq!(server.contents(), [2]);
}

#[test]
fn a_server_that_refuses_everything_is_left_alone_and_nothing_is_given_up() {
    let (server, device) = (Server::default(), Device::new());
    for n in 1..=7 {
        device.plays(u64::from(n), &save(n));
    }
    server.inner().refuses = Some(Box::new(|_| Some(SourceError::Refused)));
    for tries in 1..=4 {
        assert_eq!(device.run(&server), Err(SourceError::Refused.into()));
        assert_eq!(server.inner().uploads.len(), tries * 3, "three each time");
    }
    server.inner().refuses = None;
    assert_eq!(device.shares(&server).sent, 7);
    assert_eq!(device.sync().status().waiting, 0);
}

#[test]
fn a_save_gone_from_the_server_leaves_again_once_if_the_game_starts_from_it() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    device.plays(20, &save(2));
    device.shares(&server);
    assert_eq!(device.sync().status().only_here, 0);
    server.inner().saves.clear();
    assert_eq!(device.shares(&server).sent, 1);
    assert_eq!(server.contents(), [2]);
    assert_eq!(device.sync().status().only_here, 1);
    // Gone again: the player does not want it there.
    server.inner().saves.clear();
    assert_eq!(device.shares(&server), NOTHING);
    assert!(server.contents().is_empty());
    let status = device.sync().status();
    assert_eq!((status.waiting, status.only_here), (0, 2));
    assert_eq!(device.contents(), [1, 2], "and all stay here");
}

#[test]
fn a_save_that_is_there_under_another_name_is_not_sent_again() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    device.shares(&server);
    server.inner().saves.clear();
    server.has("copy.sav", 5, &save(1));
    device.shares(&server);
    assert_eq!(device.shares(&server), NOTHING);
    assert_eq!(server.contents(), [1]);
    assert_eq!(device.sync().status().only_here, 0);
}

/// Another device made a newer save since: the server does not see by itself that it has this one.
#[test]
fn a_save_gone_from_the_server_is_not_doubled_when_an_older_copy_is_there_beside_a_newer_save() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    device.shares(&server);
    server.inner().saves.clear();
    server.has("copy.sav", 5, &save(1));
    server.has("newer.sav", 50, &save(2));
    // Until it was read, nobody knows what the copy holds.
    server.inner().fails = Some(Box::new(|b| (b[0] == 1).then_some(SourceError::Cut)));
    device.run(&server).unwrap_err();
    server.inner().fails = None;
    for _ in 0..3 {
        assert_eq!(device.shares(&server).sent, 0);
    }
    assert_eq!(server.contents(), [1, 2]);
    assert_eq!(server.inner().uploads, [1], "the first time only");
    // The copy goes too: now the save is lost.
    server.inner().saves.remove(0);
    assert_eq!(device.shares(&server).sent, 1);
    assert_eq!(device.shares(&server), NOTHING);
    assert_eq!(server.contents(), [2, 1]);
}

/// The player starts the game from this save of the server.
fn takes(device: &Device, seconds: u64, bytes: &[u8]) {
    device.plays(seconds, bytes);
    let timeline = device.timeline();
    let id = timeline.current_save().unwrap().unwrap();
    let sync = Sync::open(&timeline, &device.0.path().join("sync"));
    sync.played_from(&id).unwrap();
    assert!(sync.is_answered());
}

#[test]
fn a_received_save_gone_from_the_server_leaves_again_once_if_the_game_starts_from_it() {
    for forgets_ids in [false, true] {
        // Whether the first answer was this save, or came long before.
        for device in [Device::fresh(), Device::new()] {
            let server = Server::default();
            server.inner().forgets_ids = forgets_ids;
            server.has("older.sav", 10, &save(1));
            server.has("theirs.sav", 20, &save(2));
            device.shares(&server);
            takes(&device, 20, &save(2));
            assert_eq!(device.shares(&server), NOTHING);
            let before = device.entries();

            server.inner().saves.clear();
            assert_eq!(device.shares(&server).sent, 1);
            assert_eq!(server.contents(), [2], "not the older one");
            assert_eq!(server.inner().saves[0].save.made, at(20), "with its date");
            for _ in 0..3 {
                assert_eq!(device.shares(&server), NOTHING);
            }
            assert_eq!(device.entries(), before);
            let status = device.sync().status();
            assert_eq!((status.waiting, status.only_here), (0, 1));

            // Gone again: the player does not want it there.
            server.inner().saves.clear();
            assert_eq!(device.shares(&server), NOTHING);
            assert_eq!(server.inner().uploads, [2]);
            assert_eq!(device.sync().status().only_here, 2);
        }
    }
}

#[test]
fn a_received_save_waits_to_leave_again_and_is_not_doubled_by_a_cut() {
    let (server, device) = (Server::default(), Device::new());
    server.has("theirs.sav", 20, &save(2));
    device.shares(&server);
    takes(&device, 20, &save(2));
    server.inner().saves.clear();
    server.inner().refuses = Some(Box::new(|_| Some(SourceError::Cut)));
    device.run(&server).unwrap_err();
    assert_eq!(device.sync().status().waiting, 1);
    server.inner().refuses = None;
    // It arrived, and the app was stopped before it could note it.
    let id = device.entries()[0].id.to_string().parse().unwrap();
    let bytes = save(2);
    let new = NewSave {
        id,
        bytes: &bytes,
        made: at(20),
    };
    server.send_save(&game(), &new).unwrap();
    server.has("newer.sav", 30, &save(3));
    let before = server.inner().uploads.len();
    device.shares(&server);
    assert_eq!(server.contents(), [2, 3]);
    // Nor does it leave a third time.
    server.inner().saves.clear();
    assert_eq!(device.shares(&server), NOTHING);
    assert_eq!(server.inner().uploads.len(), before);
}

/// The server calls its files something else, and says no id: what they hold is known once read.
#[test]
fn a_received_save_the_server_calls_something_else_does_not_leave() {
    let (server, device) = (Server::default(), Device::new());
    server.has("theirs.sav", 20, &save(2));
    device.shares(&server);
    takes(&device, 20, &save(2));
    server.has("older.sav", 10, &save(3));
    for (n, there) in server.inner().saves.iter_mut().enumerate() {
        there.save.key = SaveKey::of(&["new", &n.to_string()]);
    }
    device.shares(&server);
    device.shares(&server);
    assert!(server.inner().uploads.is_empty());
}

/// Someone removed it on purpose, and kept the one that follows it.
#[test]
fn a_received_save_gone_beside_a_newer_one_does_not_leave() {
    let (server, device) = (Server::default(), Device::new());
    server.has("removed.sav", 20, &save(2));
    server.has("newer.sav", 30, &save(3));
    device.shares(&server);
    takes(&device, 20, &save(2));
    server.inner().saves.remove(0);
    for _ in 0..3 {
        assert_eq!(device.shares(&server), NOTHING);
    }
    assert!(server.inner().uploads.is_empty());
    let status = device.sync().status();
    assert_eq!((status.waiting, status.only_here), (0, 1));

    // One that cannot be read says nothing of it.
    server.inner().saves.clear();
    server.has("page.sav", 40, b"<html>");
    assert_eq!(device.shares(&server).sent, 1);
    assert_eq!(device.shares(&server), NOTHING);
    assert_eq!(server.inner().uploads, [2]);
}

#[test]
fn a_received_save_that_could_not_go_back_yet_stays_once_it_no_longer_should() {
    for plays_on in [false, true] {
        let (server, device) = (Server::default(), Device::new());
        server.has("theirs.sav", 20, &save(2));
        device.shares(&server);
        takes(&device, 20, &save(2));
        server.inner().saves.clear();
        server.inner().refuses = Some(Box::new(|_| Some(SourceError::Cut)));
        device.run(&server).unwrap_err();
        assert_eq!(server.inner().uploads, [2]);
        server.inner().refuses = None;
        if plays_on {
            // The game does not start from it any more.
            device.plays(10, &save(4));
        } else {
            server.has("newer.sav", 30, &save(3));
        }
        device.shares(&server);
        device.shares(&server);
        assert!(!server.contents().contains(&2), "{:?}", server.contents());
    }
}

/// Three saves the server refuses to give, and an older copy that this run does not come to.
#[test]
fn a_lost_save_waits_for_what_is_still_to_be_read_and_not_for_what_never_comes() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    device.shares(&server);
    server.inner().saves.clear();
    server.has("copy.sav", 5, &save(1));
    for n in 30..33 {
        server.has("broken.sav", n, &save(9));
    }
    server.inner().fails = Some(Box::new(|b| (b[0] == 9).then_some(SourceError::Refused)));
    device.run(&server).unwrap_err();
    assert_eq!(server.inner().uploads, [1], "the copy was not read yet");
    device.run(&server).unwrap_err();
    assert_eq!(server.inner().uploads, [1], "it is the same save");
    // Lost for good, beside those three.
    server.inner().saves.remove(0);
    device.run(&server).unwrap_err();
    device.run(&server).unwrap_err();
    assert_eq!(server.inner().uploads, [1, 1]);
    assert_eq!(server.contents(), [9, 9, 9, 1]);
}

#[test]
fn a_save_received_from_another_server_never_leaves() {
    let (first, second, device) = (Server::default(), Server::default(), Device::new());
    first.has("theirs.sav", 5, &save(5));
    device.shares(&first);
    takes(&device, 5, &save(5));
    device.forgets_what_was_done();
    device.shares(&second);
    device.shares(&second);
    assert!(second.inner().uploads.is_empty());
}

#[test]
fn the_saves_that_never_leave_are_counted() {
    let (first, second, device) = (Server::default(), Server::default(), Device::new());
    first.has("theirs.sav", 5, &save(5));
    device.plays(10, &save(1));
    device.put("game.sav.unsettled", 20, &save(2));
    device.shares(&first);
    let status = device.sync().status();
    assert_eq!((status.unfinished, status.only_here), (1, 0));
    // Another account: what came from the first stays here, and it is said.
    device.forgets_what_was_done();
    device.shares(&second);
    assert_eq!(second.contents(), [1]);
    let status = device.sync().status();
    assert_eq!((status.waiting, status.only_here), (0, 1));
    // Finished since, though the app was killed before the entry.
    std::fs::remove_file(device.0.path().join("game/game.sav.unsettled")).unwrap();
    device.plays(21, &save(2));
    assert_eq!(device.sync().status().unfinished, 0);
    device.shares(&second);
    assert_eq!(second.contents(), [1, 2]);
}

/// A save as DeSmuME writes it.
fn dsv(save: &[u8]) -> Vec<u8> {
    let mut dsv = save.to_vec();
    dsv.extend(
        b"|<--Snip above here to create a raw sav by excluding this DeSmuME savedata footer:",
    );
    dsv.extend([7; 24]);
    dsv.extend(b"|-DESMUME SAVE-|");
    assert_eq!(dsv.len(), save.len() + 122);
    dsv
}

/// `save`, then `n` times this byte.
fn padded(save: &[u8], byte: u8, n: usize) -> Vec<u8> {
    [save, &vec![byte; n]].concat()
}

#[test]
fn a_save_that_other_apps_made_longer_is_cut_for_the_game() {
    for has_played in [false, true] {
        let (server, device) = (Server::default(), Device::new());
        if has_played {
            device.plays(500, &save(9));
        }
        server.has("1.dsv", 1, &dsv(&save(1)));
        server.has("2.srm", 2, &padded(&save(2), 0xFF, 100));
        server.has("3.sav", 3, &padded(&save(3), 0, 1000));
        server.has(
            "4.zip",
            4,
            &zip_of(&[("4.dsv", &dsv(&save(4))), ("a.txt", b"a")]),
        );
        server.has("5.dsv", 5, &dsv(&padded(&save(5), 0xFF, 700)));
        // More of the save, or of something else: nobody knows.
        server.has("no.sav", 6, &padded(&save(6), 1, 100));
        server.has(
            "neither.sav",
            7,
            &padded(&padded(&save(7), 0, 50), 0xFF, 50),
        );
        assert_eq!(device.shares(&server).received, 5);
        let entries = device.entries();
        assert!(entries.iter().all(|entry| entry.size == 512), "{entries:?}");
        let contents = device.contents();
        assert_eq!(contents[contents.len() - 5..], [1, 2, 3, 4, 5]);
        assert_eq!(device.sync().status().passed_over.len(), 2);
    }
}

#[test]
fn a_longer_copy_of_this_devices_own_save_is_no_second_entry() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    device.plays(20, &save(2));
    server.has("copy.srm", 30, &padded(&save(1), 0xFF, 7680));
    assert_eq!(device.shares(&server).received, 0);
    assert_eq!(device.contents(), [1, 2]);
}

#[test]
fn a_save_refused_for_its_size_is_tried_again_when_the_games_size_changes() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    server.has("real.sav", 5, &[7; 8192]);
    device.shares(&server);
    assert_eq!(device.sync().status().passed_over.len(), 1);
    // The emulator learnt the size of the memory.
    device.plays(20, &[8; 8192]);
    assert_eq!(device.shares(&server).received, 1);
    assert!(device.sync().status().passed_over.is_empty());
}

/// The emulator took the memory for a smaller one at first.
#[test]
fn a_save_cut_too_short_is_taken_again_whole_when_the_games_size_changes() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    let whole = padded(&save(7), 0xFF, 8192 - 512);
    server.has("theirs.sav", 500, &whole);
    device.shares(&server);
    assert_eq!(device.entries()[1].size, 512);
    let cut = device.entries()[1].clone();
    // The same size changes nothing.
    assert_eq!(device.shares(&server), NOTHING);

    device.plays(20, &[8; 8192]);
    assert_eq!(device.shares(&server).received, 1);
    let entries = device.entries();
    assert!(entries.contains(&cut), "the first one stays");
    assert_eq!(entries.len(), 4);
    let is_again = |entry: &&Entry| entry.time == cut.time && entry.id != cut.id;
    let again = entries.iter().find(is_again).unwrap();
    assert_eq!(again.from, cut.from);
    let id = again.id.clone();
    assert_eq!(device.timeline().export(&id).unwrap(), whole);
    // Nothing was fetched for that, nothing is sent back, and it is done once.
    assert_eq!(server.inner().downloads, 1);
    assert_eq!(device.shares(&server), NOTHING);
    assert_eq!(server.contents(), [7, 1, 8]);
    assert_eq!(device.sync().status().only_here, 0);

    // The server reads its files again, or what was done is forgotten: still once.
    server.inner().saves[0].save.key = SaveKey::of(&["new"]);
    device.shares(&server);
    device.forgets_what_was_done();
    device.shares(&server);
    device.shares(&server);
    assert_eq!(device.entries(), entries);
    assert_eq!(device.sync().newer().unwrap().unwrap().entry, Some(id));
    assert_eq!(server.contents(), [7, 1, 8]);
}

/// Never has space for the first entry it is asked to write.
#[derive(Clone, Default)]
struct Refuses(Arc<Mutex<Option<String>>>);

impl Disk for Refuses {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if path.parent().unwrap().ends_with("entries") {
            let name = path.file_name().unwrap().to_str().unwrap();
            // Its place may change, and its id does not.
            let id = name.split_once('-').unwrap().1;
            let mut refused = self.0.lock().unwrap();
            if refused.get_or_insert_with(|| id.to_owned()) == id {
                return Err(io::ErrorKind::StorageFull.into());
            }
        }
        RealDisk.write(path, bytes)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        RealDisk.rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        RealDisk.remove(path)
    }
}

#[test]
fn a_save_that_cannot_be_taken_again_now_stops_neither_the_others_nor_the_sending() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    for n in [6, 7] {
        let whole = padded(&save(n), 0xFF, 8192 - 512);
        server.has("theirs.sav", u64::from(n), &whole);
    }
    device.shares(&server);
    device.plays(20, &[8; 8192]);
    let disk = Refuses::default();
    {
        let folder = device.0.path();
        let timeline =
            Timeline::open_on(&folder.join("game"), System::Ds, Box::new(disk.clone())).unwrap();
        let sync = Sync::open(&timeline, &folder.join("sync"));
        let done = sync.run(&server, &game(), &|| ()).unwrap();
        assert_eq!((done.received, done.sent), (1, 1));
    }
    assert!(disk.0.lock().unwrap().is_some());
    assert_eq!(server.contents(), [6, 7, 1, 8]);
    assert_eq!(device.entries().len(), 5);
    // There is space again.
    assert_eq!(device.shares(&server).received, 1);
    let mut contents = device.contents();
    contents.sort();
    assert_eq!(contents, [1, 6, 6, 7, 7, 8]);
    assert_eq!(device.shares(&server), NOTHING);
}

#[test]
fn a_save_taken_again_whole_is_not_sent_while_the_server_has_it() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    let whole = padded(&save(7), 0xFF, 8192 - 512);
    server.has("theirs.sav", 500, &whole);
    device.shares(&server);
    device.plays(20, &[8; 8192]);
    device.shares(&server);
    takes(&device, 500, &whole);
    device.shares(&server);
    server.has("newer.sav", 900, &[9; 8192]);
    server.inner().saves[0].save.key = SaveKey::of(&["new"]);
    device.shares(&server);
    device.shares(&server);
    assert_eq!(server.contents(), [7, 1, 8, 9]);
}

#[test]
fn of_a_sav_and_a_dsv_that_hold_the_same_save_the_sav_is_read() {
    let (server, device) = (Server::default(), Device::new());
    let both = [("x/a.dsv", &*dsv(&save(2))), ("x/a.SAV", &save(2))];
    server.has("both.zip", 1, &zip_of(&both));
    device.shares(&server);
    assert_eq!(device.contents(), [2]);
    assert!(device.sync().status().passed_over.is_empty());
}

/// The player exported one, and went on playing on the other.
#[test]
fn a_sav_and_a_dsv_that_hold_other_bytes_are_several_saves() {
    are_several(&[("a.sav", &save(1)), ("a.dsv", &dsv(&save(2)))]);
    // Without its footer, nothing says that it is a `.dsv`.
    are_several(&[("a.sav", &save(1)), ("a.dsv", &save(1))]);
}

#[test]
fn a_sav_and_a_dsv_of_another_name_are_several_saves() {
    are_several(&[("a.sav", &save(1)), ("b.dsv", &dsv(&save(1)))]);
    are_several(&[("x/a.sav", &save(1)), ("y/a.dsv", &dsv(&save(1)))]);
    let three = [
        ("a.sav", &*save(1)),
        ("a.dsv", &dsv(&save(1))),
        ("b.sav", &save(1)),
    ];
    are_several(&three);
}

fn are_several(files: &[(&str, &[u8])]) {
    let why = "the zip holds several saves".to_owned();
    assert_eq!(unpack(zip_of(files)), Err(why));
}

#[test]
fn a_zip_that_an_older_version_passed_over_is_read_again() {
    let (server, device) = (Server::default(), Device::new());
    let both = zip_of(&[("a.dsv", &dsv(&save(2))), ("a.sav", &save(2))]);
    server.has("both.zip", 1, b"<html>");
    device.shares(&server);
    server.inner().saves[0].bytes = both;
    let file = device.0.path().join("sync/sync.json");
    let state = std::fs::read_to_string(&file).unwrap();
    let reader = format!("\"reader\":{}", crate::state::READER);
    let older = state.replace(&reader, "\"reader\":1");
    assert_ne!(state, older, "it reads more than the first version");
    std::fs::write(&file, older).unwrap();
    assert_eq!(device.shares(&server).received, 1);
    assert_eq!(device.contents(), [2]);
}

// Saying it.

#[test]
fn the_newest_save_of_the_server_is_offered_when_it_is_later() {
    let (server, device) = (Server::default(), Device::new());
    let newer = |device: &Device| device.sync().newer().unwrap();
    assert_eq!(newer(&device), None);
    server.has("old.sav", 10, &save(1));
    server.has("new.sav", 30, &save(3));
    device.shares(&server);
    // Nothing was ever played here.
    let offered = newer(&device).unwrap();
    assert_eq!(offered.made, at(30));
    assert_eq!(offered.from, "A handheld (melonDS)");
    assert_eq!(offered.entry, Some(device.entries()[1].id.clone()));

    // The player took it: the game's save is the same.
    device.plays(5, &save(3));
    assert_eq!(newer(&device), None);
    // They played on.
    device.plays(40, &save(4));
    device.shares(&server);
    assert_eq!(newer(&device), None);
    // Another device did, later, then one that was late.
    server.has("later.sav", 50, &save(5));
    server.has("late.sav", 35, &save(6));
    device.shares(&server);
    assert_eq!(newer(&device).unwrap().made, at(50));
    // The game saved here since, with a clock that is behind: it is not offered for ever.
    device.plays(45, &save(7));
    assert_eq!(newer(&device), None);
}

/// The file is written, and its entry is not yet: other saves are coming meanwhile.
#[test]
fn a_save_the_game_is_just_making_is_later_than_those_of_the_server() {
    let (server, device) = (Server::default(), Device::new());
    server.has("new.sav", 30, &save(3));
    device.shares(&server);
    device.plays(30, &save(3));
    let sync = device.sync();
    assert_eq!(sync.newer().unwrap(), None);
    device.put("game.sav", 40, &save(4));
    assert_eq!(sync.newer().unwrap(), None);
}

// The first use.

/// Weeks of play elsewhere, and a game that wrote a save by itself when it was opened here.
#[test]
fn the_newest_save_there_is_offered_until_the_first_answer_and_nothing_leaves_before() {
    let (server, device) = (Server::default(), Device::fresh());
    device.plays(1000, &save(9));
    for n in 1..=5 {
        server.has(&format!("{n}.sav"), u64::from(n), &save(n));
    }
    let sync = device.sync();
    let offers = Mutex::new(Vec::new());
    let look = || {
        let newer = sync.newer().unwrap();
        let mut offers = offers.lock().unwrap();
        offers.push(newer.map(|newer| (newer.made, newer.entry.is_some())));
    };
    sync.run(&server, &game(), &look).unwrap();
    let offers = offers.into_inner().unwrap();
    assert_eq!(offers[1..3], [Some((at(5), false)), Some((at(5), true))]);
    assert_eq!(server.contents(), [1, 2, 3, 4, 5]);
    assert_eq!(sync.status().waiting, 1);
    drop(sync);
    assert_eq!(device.contents(), [9, 1, 2, 3, 4, 5], "by their dates");

    // It saves again, and it is still no answer.
    device.plays(2000, &save(8));
    assert_eq!(device.shares(&server).sent, 0);
    let sync = device.sync();
    let newer = sync.newer().unwrap().unwrap();
    assert_eq!((newer.made, newer.is_first), (at(5), true));
    sync.stay(&newer).unwrap();
    assert_eq!(sync.newer().unwrap(), None);
    drop(sync);
    assert_eq!(device.shares(&server).sent, 2);
    assert_eq!(server.contents(), [1, 2, 3, 4, 5, 9, 8]);
}

#[test]
fn a_fresh_start_the_player_went_away_from_leaves_with_the_next_save() {
    let (server, device) = (Server::default(), Device::fresh());
    device.plays(1000, &save(9));
    server.has("weeks.sav", 5, &save(5));
    device.shares(&server);
    let timeline = device.timeline();
    let sync = Sync::open(&timeline, &device.0.path().join("sync"));
    let newer = sync.newer().unwrap().unwrap();
    // What was made here is no answer.
    sync.played_from(&made_here(&timeline, 9)).unwrap();
    assert!(!sync.is_answered());
    sync.played_from(&newer.entry.unwrap()).unwrap();
    assert!(sync.is_answered());
    assert_eq!(sync.run(&server, &game(), &|| ()).unwrap().sent, 0);
    drop((sync, timeline));
    device.plays(2000, &save(6));
    assert_eq!(device.shares(&server).sent, 2);
    assert_eq!(server.contents(), [5, 9, 6]);
}

fn made_here(timeline: &Timeline, byte: u8) -> EntryId {
    let mut list = timeline.list().into_iter();
    let found = list.find_map(|line| match line {
        Line::Entry(entry) if timeline.export(&entry.id).unwrap()[0] == byte => Some(entry.id),
        _ => None,
    });
    found.unwrap()
}

#[test]
fn a_server_without_a_save_that_can_be_read_holds_nothing_back() {
    let (server, device) = (Server::default(), Device::fresh());
    device.plays(1000, &save(9));
    server.has("page.sav", 5, b"<html>");
    server.has("gone.sav", 6, &save(6));
    server.inner().fails = Some(Box::new(|b| (b[0] == 6).then_some(SourceError::NotFound)));
    assert_eq!(device.shares(&server).sent, 1);
}

#[test]
fn a_newest_save_that_cannot_be_read_is_said_until_a_newer_one_can() {
    let (server, device) = (Server::default(), Device::fresh());
    server.has("1.sav", 10, &save(1));
    server.has("2.sav", 20, &save(2));
    server.has("page.sav", 30, b"<html>");
    device.shares(&server);
    let sync = device.sync();
    let newer = sync.newer().unwrap().unwrap();
    assert_eq!(newer.made, at(20), "the newest that can be read");
    assert!(newer.has_unread);
    assert_eq!(sync.status().unread.unwrap().name, "page.sav");
    drop(sync);
    server.has("3.sav", 40, &save(3));
    device.shares(&server);
    let sync = device.sync();
    assert!(!sync.newer().unwrap().unwrap().has_unread);
    let status = sync.status();
    assert_eq!((status.unread, status.passed_over.len()), (None, 1));
}

#[test]
fn what_was_made_for_another_player_stays_and_is_counted() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(10, &save(1));
    let theirs = device.entries()[0].order;
    device.plays(20, &save(2));
    let sync = device.sync().sending(move |entry| entry.order > theirs);
    assert_eq!(sync.status().waiting, 1);
    sync.run(&server, &game(), &|| ()).unwrap();
    assert_eq!(server.contents(), [2]);
    let status = sync.status();
    assert_eq!((status.waiting, status.only_here), (0, 1));
}

struct Silent;

impl Output for Silent {
    fn frame(&mut self, _: Vec<Picture>) {}
    fn sound(&mut self, _: &[i16], _: f64) {}
    fn saved(&mut self, _: &[u8]) {}
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &io::Error) {}
}

/// Plays a game that never saves, and keeps this many snapshots of it.
fn plays_without_saving(device: &Device, snapshots: usize) {
    let _one = crate::moments_tests::one_at_a_time();
    let folder = device.0.path().join("program");
    std::fs::create_dir_all(&folder).unwrap();
    let (prefix, suffix) = (std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX);
    let tests = std::env::current_exe().unwrap();
    let fake = tests.with_file_name(format!("{prefix}cartouche_fake_core{suffix}"));
    std::fs::copy(
        fake,
        folder.join(format!("{prefix}melondsds_libretro{suffix}")),
    )
    .unwrap();
    std::fs::write(folder.join("a.nds"), "save=512\nscreen=ds").unwrap();
    let place = Place {
        game: folder.join("a.nds"),
        cores: folder.clone(),
        folder: folder.join("emulators"),
    };
    let timeline = device.timeline();
    let session = Session::start(&timeline, place, None, Silent, |_| ()).unwrap();
    for _ in 1..snapshots {
        session.snapshot().unwrap();
    }
    session.leave().unwrap();
}

#[test]
fn the_save_of_the_server_is_offered_where_the_game_was_never_opened() {
    let (server, device) = (Server::default(), Device::fresh());
    server.has("weeks.sav", 1000, &save(7));
    device.shares(&server);
    let newer = device.sync().newer().unwrap().unwrap();
    assert_eq!(newer.made, at(1000));
    assert_eq!(
        device.timeline().export(&newer.entry.unwrap()).unwrap(),
        save(7)
    );
}

/// The game was opened here from nothing, and left: the later snapshots hide nothing.
#[test]
fn the_save_of_the_server_is_offered_where_there_are_only_snapshots() {
    let (server, device) = (Server::default(), Device::fresh());
    plays_without_saving(&device, 5);
    let entries = device.entries();
    assert_eq!(entries.len(), 5);
    assert!(entries.iter().all(|entry| entry.kind == Kind::Snapshot));
    // Long before those snapshots.
    server.has("weeks.sav", 1000, &save(7));
    assert_eq!(
        device.shares(&server),
        Done {
            received: 1,
            sent: 0
        }
    );
    let newer = device.sync().newer().unwrap().unwrap();
    assert_eq!(newer.made, at(1000));
    assert!(newer.entry.is_some());
}

#[test]
fn a_save_the_player_stayed_away_from_is_not_offered_again() {
    let (server, device) = (Server::default(), Device::new());
    let newer = |device: &Device| device.sync().newer().unwrap().map(|newer| newer.made);
    device.plays(5, &save(1));
    server.has("older.sav", 20, &save(2));
    server.has("newest.sav", 30, &save(3));
    device.shares(&server);
    let sync = device.sync();
    let offered = sync.newer().unwrap().unwrap();
    sync.stay(&offered).unwrap();
    assert_eq!(sync.newer().unwrap(), None, "nor the ones before it");
    drop(sync);
    device.shares(&server);
    assert_eq!(newer(&device), None, "after a restart too");
    assert_eq!(device.contents(), [1, 2, 3], "all are in the list");

    // The server reads its files again, and calls them something else.
    let forgotten = std::mem::take(&mut server.inner().saves);
    for (n, mut there) in forgotten.into_iter().enumerate() {
        there.save.key = SaveKey::of(&["again", &n.to_string()]);
        server.inner().saves.push(there);
    }
    device.shares(&server);
    assert_eq!(newer(&device), None);

    // Another one is news.
    server.has("later.sav", 40, &save(4));
    device.shares(&server);
    assert_eq!(newer(&device), Some(at(40)));
}

#[test]
fn staying_does_not_hide_an_earlier_save_that_comes_later() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(5, &save(1));
    // Made with a clock that was wrong.
    server.has("future.sav", 4_000_000_000, &save(2));
    device.shares(&server);
    let sync = device.sync();
    sync.stay(&sync.newer().unwrap().unwrap()).unwrap();
    drop(sync);
    server.has("true.sav", 40, &save(3));
    device.shares(&server);
    assert_eq!(device.sync().newer().unwrap().unwrap().made, at(40));
}

/// A run may wait for the network for a minute: the player's answer does not.
#[test]
fn staying_does_not_wait_for_a_run() {
    let (server, device) = (Server::default(), Device::new());
    device.plays(5, &save(1));
    server.has("new.sav", 30, &save(3));
    device.shares(&server);
    device.plays(6, &save(2));
    server.has("newer.sav", 40, &save(4));
    let sync = device.sync();
    // Called from inside a run, which holds all that a run holds.
    let stay = || {
        if let Some(newer) = sync.newer().unwrap() {
            sync.stay(&newer).unwrap();
        }
    };
    sync.run(&server, &game(), &stay).unwrap();
    assert_eq!(sync.newer().unwrap(), None);
}

#[test]
fn what_this_device_already_has_is_not_offered() {
    let (server, device) = (Server::default(), Device::new());
    let newer = |device: &Device| device.sync().newer().unwrap();
    // The very save the game starts from, that another app put there later.
    device.plays(5, &save(1));
    server.has("copy.sav", 30, &save(1));
    device.shares(&server);
    assert_eq!(newer(&device), None);
    // The player went back to it on purpose: what this device made since is no news.
    device.plays(40, &save(2));
    device.shares(&server);
    server.has("older.sav", 35, &save(3));
    device.shares(&server);
    device.plays(41, &save(1));
    assert_eq!(
        device.contents(),
        [1, 2, 3],
        "no entry of its own for a save gone back to"
    );
    assert_eq!(newer(&device), None);
    server.inner().saves.retain(|there| there.bytes[0] != 2);
    device.shares(&server);
    assert_eq!(
        newer(&device),
        None,
        "the newest there is older than the last one here"
    );
}

#[test]
fn a_newer_save_that_is_not_here_yet_is_said_too() {
    let (server, device) = (Server::default(), Device::new());
    server.has("1.sav", 10, &save(1));
    server.has("2.sav", 20, &save(2));
    server.has("page.sav", 30, b"<html>");
    server.inner().fails = Some(Box::new(|b| (b[0] == 2).then_some(SourceError::Cut)));
    device.run(&server).unwrap_err();
    let newer = device.sync().newer().unwrap().unwrap();
    assert_eq!(
        (newer.made, newer.entry),
        (at(20), None),
        "the newest came first, and was no save"
    );
    server.inner().fails = None;
    device.shares(&server);
    let newer = device.sync().newer().unwrap().unwrap();
    assert_eq!(newer.made, at(20), "what was passed over is no save");
    assert!(newer.entry.is_some());
}

#[test]
fn the_status_says_what_is_going_on() {
    let (server, device) = (Server::default(), Device::new());
    server.has("1.sav", 1, &save(1));
    server.has("2.sav", 2, &save(2));
    device.plays(10, &save(3));
    let sync = device.sync();
    let said = Mutex::new(Vec::new());
    let on_change = || said.lock().unwrap().push(sync.status().doing);
    assert_eq!(sync.status().waiting, 1);
    sync.run(&server, &game(), &on_change).unwrap();
    assert_eq!(
        *said.lock().unwrap(),
        [
            Doing::Looking,
            Doing::Receiving(2),
            Doing::Receiving(1),
            Doing::Sending(1),
            Doing::Nothing,
        ]
    );
    assert_eq!(sync.status().waiting, 0);
}

// What goes wrong on the device.

#[test]
fn a_full_disk_is_said_and_nothing_is_lost() {
    let (server, device) = (Server::default(), Device::new());
    server.has("1.sav", 1, &save(1));
    device.plays(10, &save(2));
    {
        let sync = Sync::open_on(
            &device.timeline(),
            &device.0.path().join("sync"),
            Box::new(Full),
        );
        let why = "there is no space left on this device".to_owned();
        assert_eq!(sync.run(&server, &game(), &|| ()), Err(Error::Device(why)));
    }
    device.shares(&server);
    assert_eq!(device.contents(), [2, 1]);
    assert_eq!(server.contents(), [1, 2]);
}

#[test]
fn a_damaged_file_of_what_was_done_doubles_nothing() {
    let (server, device) = (Server::default(), Device::new());
    server.has("1.sav", 1, &save(1));
    device.plays(10, &save(2));
    device.shares(&server);
    std::fs::write(device.0.path().join("sync/sync.json"), b"{\"there\":").unwrap();
    device.shares(&server);
    assert_eq!(device.contents(), [2, 1]);
    assert_eq!(server.contents(), [1, 2]);
}

#[test]
fn the_app_stopped_at_any_step_loses_and_doubles_nothing() {
    for forgets_ids in [false, true] {
        let mut steps = 0;
        for left in 0.. {
            let (server, device) = (Server::default(), Device::new());
            server.inner().forgets_ids = forgets_ids;
            server.has("1.sav", 1, &save(1));
            server.has("2.zip", 2, &zip_of(&[("2.sav", &save(2))]));
            // Neither has an entry yet.
            device.put("game.sav.previous", 10, &save(3));
            device.put("game.sav", 20, &save(4));
            let life = Mortal::new(left);
            {
                let (game_folder, folder) =
                    (device.0.path().join("game"), device.0.path().join("sync"));
                let disk = Box::new(life.clone());
                let timeline = Timeline::open_on(&game_folder, System::Ds, disk).unwrap();
                let sync = Sync::open_on(&timeline, &folder, Box::new(life.clone()));
                let _ = sync.run(&Way(&server, life.clone()), &game(), &|| ());
            }
            let was_stopped = life.is_dead();
            // The next launch.
            device.shares(&server);
            let mut contents = device.contents();
            contents.sort();
            assert_eq!(contents, [1, 2, 3, 4], "step {left}: here");
            // The two of the game leave in order.
            assert_eq!(server.contents()[2..], [3, 4], "step {left}: there");
            assert_eq!(device.shares(&server), NOTHING, "step {left}");
            assert!(
                device
                    .entries()
                    .iter()
                    .all(|entry| entry.kind == Kind::Save)
            );
            if !was_stopped {
                break;
            }
            steps = left + 1;
        }
        // Four entries, five requests of two steps, and what is noted after each.
        assert!(steps >= 4 * 2 + 5 * 2 + 5 * 2, "{steps}");
    }
}

/// One save to take again whole, and one to send back.
#[test]
fn the_app_stopped_at_any_step_takes_whole_and_sends_back_once() {
    for forgets_ids in [false, true] {
        for left in 0.. {
            if !takes_whole_and_sends_back(forgets_ids, left) {
                assert!(left > 8, "{left}");
                break;
            }
        }
    }
}

/// Whether the app was stopped before the end.
fn takes_whole_and_sends_back(forgets_ids: bool, left: usize) -> bool {
    let (server, device) = (Server::default(), Device::new());
    server.inner().forgets_ids = forgets_ids;
    let whole = |n: u8| padded(&save(n), 0xFF, 8192 - 512);
    device.plays(10, &save(1));
    server.has("cut.sav", 500, &whole(7));
    server.has("theirs.sav", 600, &whole(6));
    device.shares(&server);
    device.plays(20, &[8; 8192]);
    device.shares(&server);
    takes(&device, 600, &whole(6));
    let entries = device.entries();
    assert_eq!(entries.len(), 6);
    // One whole save is gone from here, and from the server the one the game starts from.
    let is_it = |entry: &&Entry| entry.time == at(500) && entry.size == 8192;
    device.loses(entries.iter().find(is_it).unwrap());
    server.inner().saves.retain(|there| there.bytes[0] != 6);
    server.has("older.sav", 400, &[9; 8192]);
    let before = server.inner().uploads.clone();

    let life = Mortal::new(left);
    {
        let folder = device.0.path();
        let disk = Box::new(life.clone());
        let timeline = Timeline::open_on(&folder.join("game"), System::Ds, disk).unwrap();
        let sync = Sync::open_on(&timeline, &folder.join("sync"), Box::new(life.clone()));
        let _ = sync.run(&Way(&server, life.clone()), &game(), &|| ());
    }
    device.shares(&server);
    assert_eq!(device.shares(&server), NOTHING, "step {left}");
    let mut contents = device.contents();
    contents.sort();
    assert_eq!(contents, [1, 6, 6, 7, 7, 8, 9], "step {left}: here");
    let mut there = server.contents();
    there.sort();
    assert_eq!(there, [1, 6, 7, 8, 9], "step {left}: there");
    // The server merges equal saves: what it holds does not tell that one left twice.
    let uploads = server.inner().uploads[before.len()..].to_vec();
    assert_eq!(uploads, [6], "step {left}: sent");
    life.is_dead()
}

#[test]
fn the_two_kinds_of_ids_are_the_same_digits() {
    let text = "00112233445566778899aabbccddeeff";
    let id: SaveId = text.parse().unwrap();
    assert_eq!(EntryId::parse(&id.to_string()).unwrap().to_string(), text);
}
