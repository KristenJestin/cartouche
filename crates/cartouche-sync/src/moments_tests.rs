//! The snapshots that go from a device to another, by a made-up server. The game is the fake core's: its
//! state is a frame number, then its save.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cartouche_core::{
    Cause, Entry, EntryId, Kind, Listed as Line, Place, Plays, Session, Timeline,
};
use cartouche_emu::{Output, Picture, System};
use cartouche_library::{
    Body, Error as SourceError, Key, Listing, NewMoment, NewSave, Save, SaveKey, Source,
};

use super::*;

/// There is one core at a time in the program.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Inner {
    saves: Vec<(Save, Vec<u8>)>,
    moments: Vec<(Save, Vec<u8>)>,
    /// Every request about a snapshot or a save sent, in order.
    asked: Vec<&'static str>,
    /// What the server says to any request about snapshots.
    refuses_moments: Option<SourceError>,
    /// Only when one is sent.
    adds_no_moment: Option<SourceError>,
    refuses_saves: Option<SourceError>,
}

#[derive(Default)]
struct Server(Mutex<Inner>);

impl Server {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap()
    }

    fn save_of(name: &str, made: SystemTime, bytes: &[u8]) -> Save {
        Save {
            key: SaveKey::of(&[name, &seconds(made).to_string()]),
            id: None,
            made,
            size: bytes.len() as u64,
            origin: Some("A handheld".into()),
            emulator: None,
            file_name: name.into(),
        }
    }

    /// What another app put there.
    fn has_save(&self, name: &str, made: SystemTime, bytes: &[u8]) {
        let save = Server::save_of(name, made, bytes);
        self.inner().saves.push((save, bytes.to_vec()));
    }

    fn has_moment(&self, name: &str, made: SystemTime, bytes: &[u8]) {
        let moment = Server::save_of(name, made, bytes);
        self.inner().moments.push((moment, bytes.to_vec()));
    }

    fn asked(&self, what: &str) -> usize {
        let inner = self.inner();
        inner.asked.iter().filter(|asked| **asked == what).count()
    }
}

impl Source for Server {
    fn list(&self) -> Result<Listing, SourceError> {
        unreachable!()
    }
    fn game(&self, _: &Key, _: u64) -> Result<Body, SourceError> {
        unreachable!()
    }
    fn cover(&self, _: &Key) -> Result<Vec<u8>, SourceError> {
        unreachable!()
    }
    fn saves(&self, _: &Key) -> Result<Vec<Save>, SourceError> {
        Ok(self.inner().saves.iter().map(|(s, _)| s.clone()).collect())
    }
    fn save(&self, _: &Key, key: &SaveKey) -> Result<Vec<u8>, SourceError> {
        let inner = self.inner();
        let found = inner.saves.iter().find(|(save, _)| save.key == *key);
        Ok(found.ok_or(SourceError::NotFound)?.1.clone())
    }
    fn send_save(&self, _: &Key, new: &NewSave) -> Result<Save, SourceError> {
        let mut inner = self.inner();
        inner.asked.push("send save");
        if let Some(error) = &inner.refuses_saves {
            return Err(error.clone());
        }
        let mut save = Server::save_of(&new.id.to_string(), at(seconds(new.made)), new.bytes);
        save.id = Some(new.id);
        inner.saves.push((save.clone(), new.bytes.to_vec()));
        Ok(save)
    }
    fn moments(&self, _: &Key) -> Result<Vec<Save>, SourceError> {
        let inner = self.inner();
        match &inner.refuses_moments {
            Some(error) => Err(error.clone()),
            None => Ok(inner.moments.iter().map(|(s, _)| s.clone()).collect()),
        }
    }
    fn moment(&self, _: &Key, key: &SaveKey) -> Result<Vec<u8>, SourceError> {
        let mut inner = self.inner();
        inner.asked.push("moment");
        if let Some(error) = &inner.refuses_moments {
            return Err(error.clone());
        }
        let found = inner.moments.iter().find(|(save, _)| save.key == *key);
        Ok(found.ok_or(SourceError::NotFound)?.1.clone())
    }
    fn send_moment(&self, _: &Key, new: &NewMoment) -> Result<Save, SourceError> {
        let mut inner = self.inner();
        inner.asked.push("send moment");
        let error = inner.refuses_moments.as_ref();
        if let Some(error) = error.or(inner.adds_no_moment.as_ref()) {
            return Err(error.clone());
        }
        assert_eq!(new.emulator, ("Fake core", "2.0"));
        let mut save = Server::save_of(&new.id.to_string(), at(seconds(new.made)), new.bytes);
        save.id = Some(new.id);
        inner.moments.push((save.clone(), new.bytes.to_vec()));
        Ok(save)
    }
}

struct Silent;

impl Output for Silent {
    fn frame(&mut self, _: Vec<Picture>) {}
    fn sound(&mut self, _: &[i16], _: f64) {}
    fn saved(&mut self, _: &[u8]) {}
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &std::io::Error) {}
}

/// A device, its app open all along.
struct Device {
    folder: tempfile::TempDir,
    timeline: Timeline,
    plays: Plays,
}

impl Device {
    fn new() -> Device {
        Device::with("save=512\nscreen=ds")
    }

    fn with(script: &str) -> Device {
        let folder = tempfile::tempdir().unwrap();
        let (prefix, suffix) = (std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX);
        let tests = std::env::current_exe().unwrap();
        let fake = tests.with_file_name(format!("{prefix}cartouche_fake_core{suffix}"));
        let core = format!("{prefix}melondsds_libretro{suffix}");
        std::fs::copy(fake, folder.path().join(core)).unwrap();
        let file = folder.path().join("a.nds");
        std::fs::write(&file, script).unwrap();
        let timeline = Timeline::open(&folder.path().join("game"), System::Ds).unwrap();
        let plays = Plays {
            emulator: cartouche_emu::Emulator {
                name: "Fake core".into(),
                version: "2.0".into(),
            },
            game: cartouche_emu::identify(&file).unwrap().1,
        };
        Device {
            folder,
            timeline,
            plays,
        }
    }

    fn sync(&self) -> Sync {
        let sync = Sync::open(&self.timeline, &self.folder.path().join("sync"));
        sync.with_moments(self.plays.clone())
    }

    fn start(&self, from: Option<&EntryId>) -> Session {
        let place = Place {
            game: self.folder.path().join("a.nds"),
            cores: self.folder.path().to_owned(),
            folder: self.folder.path().join("emulators"),
        };
        Session::start(&self.timeline, place, from, Silent, |_| ()).unwrap()
    }

    /// Plays a little from there, and leaves.
    fn plays(&self, from: Option<&EntryId>) {
        self.start(from).leave().unwrap();
        if let Some(from) = from {
            self.sync().played_from(from).unwrap();
        }
        later();
    }

    /// The game saves this, as if it had while it was played last.
    fn saves(&self, bytes: &[u8]) {
        let received = self.folder.path().join("game/game.sav");
        std::fs::create_dir_all(received.parent().unwrap()).unwrap();
        std::fs::write(received, bytes).unwrap();
        // What the files hold gets its entry when a game starts.
        self.start(None).leave().unwrap();
        later();
    }

    fn shares(&self, server: &Server) -> Done {
        self.sync().run(server, &game(), &|| ()).unwrap()
    }

    fn offer(&self) -> Option<Newer> {
        self.sync().newer().unwrap()
    }

    /// Whether what is offered is a snapshot. Fails when nothing is.
    fn offers_a_moment(&self) -> bool {
        self.offer().expect("an offer").is_moment
    }

    fn moments(&self) -> Vec<Entry> {
        let entries = self.timeline.list().into_iter().map(|line| match line {
            Line::Entry(entry) => entry,
            Line::Unreadable { why, .. } => panic!("{why}"),
        });
        entries.filter(|e| e.kind == Kind::Snapshot).collect()
    }

    fn game_save(&self) -> Vec<u8> {
        std::fs::read(self.folder.path().join("game/game.sav")).unwrap()
    }
}

/// What is shared is dated to the second.
fn later() {
    std::thread::sleep(Duration::from_millis(1100));
}

fn game() -> Key {
    Key::of_place(&["a game"])
}

fn save(n: u8) -> Vec<u8> {
    let mut save = vec![0xff; 512];
    save[100] = n;
    save
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap().as_secs()
}

/// A state as another app sends it: melonDS's own, of this version of its format.
fn state_of_another_app(major: u16, holds: &[u8]) -> Vec<u8> {
    let mut state = b"MELN".to_vec();
    state.extend(major.to_le_bytes());
    state.extend([0, 0]);
    state.extend((holds.len() as u32 + 64).to_le_bytes());
    state.resize(64, 0);
    state.extend(holds);
    state
}

#[test]
fn a_moment_goes_from_a_device_to_another_and_back() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.saves(&save(1));
    phone.shares(&server);
    assert_eq!(server.inner().asked, ["send save", "send moment"]);

    computer.shares(&server);
    let offer = computer.offer().unwrap();
    assert!(offer.is_moment && offer.is_first);
    let entry = offer.entry.unwrap();
    computer.plays(Some(&entry));
    assert_eq!(computer.game_save(), save(1), "never behind the moment");
    assert_eq!(computer.offer(), None, "it was taken");
    // Nothing was saved in the game there: the moment alone comes back.
    computer.shares(&server);
    assert_eq!(server.asked("send save"), 1);
    assert_eq!(server.asked("send moment"), 2);

    phone.shares(&server);
    let offer = phone.offer().unwrap();
    assert!(offer.is_moment);
    let entry = offer.entry.unwrap();
    phone.plays(Some(&entry));
    assert_eq!((phone.offer(), phone.game_save()), (None, save(1)));
    // And a run that finds nothing new asks for nothing.
    phone.shares(&server);
    computer.shares(&server);
    let asked = server.inner().asked.len();
    phone.shares(&server);
    assert_eq!(server.inner().asked.len(), asked);
}

#[test]
fn a_moment_of_another_app_is_offered_when_it_is_of_our_format_and_holds_the_save() {
    let _one = one_at_a_time();
    let now = SystemTime::now();
    let minute = Duration::from_secs(60);
    for (state, is_offered) in [
        (state_of_another_app(14, &save(5)), true),
        // Another emulator, or another version of it.
        (state_of_another_app(9, &save(5)), false),
        // An older moment, or another game: it does not hold the save.
        (state_of_another_app(14, &save(4)), false),
        (b"not a state at all".to_vec(), false),
        (Vec::new(), false),
    ] {
        let (server, device) = (Server::default(), Device::new());
        server.has_save("a.srm", now - minute, &save(5));
        server.has_moment("a.state", now - minute, &state);
        device.shares(&server);
        assert_eq!(device.offers_a_moment(), is_offered);
        assert_eq!(server.asked("moment"), 1);
        // The save is in the list in both cases, and what cannot be used is asked for once.
        let saves = server.inner().saves.len();
        assert_eq!((saves, device.sync().status().unread), (1, None));
        device.shares(&server);
        assert_eq!(server.asked("moment"), 1);
        assert_eq!(device.moments().len(), usize::from(is_offered));
    }
}

#[test]
fn a_moment_older_than_the_save_is_not_offered() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.saves(&save(1));
    phone.shares(&server);
    server.has_save("newer.srm", SystemTime::now(), &save(2));
    computer.shares(&server);
    let offer = computer.offer().unwrap();
    assert!(!offer.is_moment);
    let entry = offer.entry.unwrap();
    assert_eq!(computer.timeline.export(&entry).unwrap(), save(2));
}

#[test]
fn a_moment_never_takes_the_player_back_behind_a_newer_save_made_here() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.saves(&save(1));
    phone.shares(&server);
    computer.shares(&server);
    let entry = computer.offer().unwrap().entry.unwrap();
    computer.plays(Some(&entry));
    // The phone goes on without saving, and the computer saves meanwhile.
    phone.plays(None);
    phone.shares(&server);
    computer.saves(&save(2));
    later();
    computer.shares(&server);
    assert_eq!(computer.offer(), None);
    assert_eq!(computer.game_save(), save(2));
    // The phone is offered the save with its moment.
    phone.shares(&server);
    let offer = phone.offer().unwrap();
    assert!(offer.is_moment);
    phone.plays(offer.entry.as_ref());
    assert_eq!(phone.game_save(), save(2));
    assert_eq!(server.asked("send save"), 2, "nothing older leaves again");
}

#[test]
fn a_moment_the_server_refuses_holds_back_no_save() {
    let _one = one_at_a_time();
    for error in [
        SourceError::Refused,
        SourceError::TooLarge,
        SourceError::Offline,
        SourceError::Unsupported,
    ] {
        let (server, device) = (Server::default(), Device::new());
        server.inner().refuses_moments = Some(error.clone());
        for n in 1..=4 {
            device.saves(&save(n));
            assert_eq!(device.shares(&server).sent, 1, "{error}");
        }
        assert_eq!(device.sync().status().trouble, None);
        assert_eq!(device.sync().status().waiting, 0);
        // Without the list nobody knows what is there: nothing is sent blindly.
        assert_eq!(server.asked("send moment"), 0);
    }
}

#[test]
fn a_moment_the_server_does_not_add_holds_back_no_save_and_is_not_sent_for_ever() {
    let _one = one_at_a_time();
    for (error, times) in [
        (SourceError::Refused, 1),
        (SourceError::TooLarge, 1),
        (SourceError::Unavailable, 3),
        (SourceError::Offline, 5),
    ] {
        let (server, device) = (Server::default(), Device::new());
        server.inner().adds_no_moment = Some(error.clone());
        device.saves(&save(1));
        assert_eq!(device.shares(&server).sent, 1, "{error}");
        for _ in 0..4 {
            assert_eq!(device.shares(&server).sent, 0, "{error}");
        }
        assert_eq!(server.asked("send moment"), times, "{error}");
        // The next one is another.
        server.inner().adds_no_moment = None;
        device.saves(&save(2));
        assert_eq!(device.shares(&server).sent, 2, "{error}");
    }
}

#[test]
fn nothing_is_asked_about_the_moments_unless_they_are_shared() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    device.saves(&save(1));
    let sync = Sync::open(&device.timeline, &device.folder.path().join("sync"));
    sync.run(&server, &game(), &|| ()).unwrap();
    assert_eq!(server.inner().asked, ["send save"]);
}

#[test]
fn a_moment_leaves_after_its_save_and_not_without_it() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    device.saves(&save(1));
    server.inner().refuses_saves = Some(SourceError::Refused);
    let _ = device.sync().run(&server, &game(), &|| ());
    assert_eq!(server.inner().asked, ["send save"]);
    server.inner().refuses_saves = None;
    device.shares(&server);
    assert_eq!(server.inner().asked[1..], ["send save", "send moment"]);
}

#[test]
fn only_where_the_player_left_and_their_own_snapshots_leave() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    // Left twice without network: the last one says it all.
    device.plays(None);
    let session = device.start(None);
    let asked = session.snapshot().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    session.reset().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // While the game runs nothing takes the network from its saves.
    assert_eq!(device.shares(&server).sent, 0);
    // The app left the screen: it may never come back.
    session.away().unwrap();
    assert_eq!(device.shares(&server).sent, 2);
    let left = device
        .moments()
        .into_iter()
        .find(|entry| entry.cause == Cause::Leaving);
    let ids: Vec<_> = {
        let inner = server.inner();
        let ids = inner.moments.iter().map(|(there, _)| there.id.unwrap());
        ids.map(|id| id.to_string()).collect()
    };
    assert_eq!(ids, [left.unwrap().id.to_string(), asked.to_string()]);
    session.leave().unwrap();
    assert_eq!(device.shares(&server).sent, 0);
}

#[test]
fn a_moment_the_player_stayed_away_from_is_not_offered_again() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.saves(&save(1));
    phone.shares(&server);
    computer.shares(&server);
    let offer = computer.offer().unwrap();
    computer.sync().stay(&offer).unwrap();
    assert_eq!(computer.offer(), None, "neither the moment nor its save");
    phone.plays(None);
    phone.shares(&server);
    computer.shares(&server);
    // They play on there: it is a new one, but it goes with a save the player did not want.
    assert_eq!(computer.offer(), None);
}

#[test]
fn a_moment_that_does_not_open_leaves_its_save_to_be_offered() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    let now = SystemTime::now();
    server.has_save("a.srm", now, &save(5));
    server.has_moment("a.state", now, &state_of_another_app(14, &save(5)));
    device.shares(&server);
    let entry = device.offer().unwrap().entry.unwrap();
    device.sync().does_not_open(&entry).unwrap();
    let offer = device.offer().unwrap();
    assert!(!offer.is_moment);
    assert_eq!(device.timeline.save_with(&entry), offer.entry);
}

#[test]
fn a_game_that_never_saved_goes_on_elsewhere_too() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.plays(None);
    phone.shares(&server);
    computer.shares(&server);
    let offer = computer.offer().unwrap();
    assert!(offer.is_moment && offer.is_first);
    computer.plays(offer.entry.as_ref());
    assert_eq!(computer.offer(), None);
}

#[test]
fn a_save_waits_for_its_moment_only_while_that_one_is_on_its_way() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.saves(&save(1));
    phone.shares(&server);
    let sync = computer.sync();
    let seen = Mutex::new(Vec::new());
    let look = || {
        let offer = sync.newer().unwrap();
        seen.lock()
            .unwrap()
            .push(offer.map(|offer| (offer.is_moment, offer.entry.is_some())));
    };
    sync.run(&server, &game(), &look).unwrap();
    let mut seen = seen.into_inner().unwrap();
    seen.dedup();
    // Never the save alone, then something better: one offer.
    assert_eq!(seen.last(), Some(&Some((true, true))));
    assert!(!seen.contains(&Some((false, true))), "{seen:?}");

    // The network goes away between the two: the save is there to play from.
    let other = Device::new();
    let sync = other.sync();
    let cuts = || {
        if server.asked("moment") == 1 {
            server.inner().refuses_moments = Some(SourceError::Cut);
        }
    };
    sync.run(&server, &game(), &cuts).unwrap();
    let offer = sync.newer().unwrap().unwrap();
    assert!(!offer.is_moment && offer.entry.is_some());
}
