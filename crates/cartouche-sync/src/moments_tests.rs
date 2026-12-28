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
pub(crate) fn one_at_a_time() -> MutexGuard<'static, ()> {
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
    /// Only when one is fetched.
    breaks_moments: Option<SourceError>,
    /// How many saves were there each time the snapshots were asked for.
    listed_after: Vec<usize>,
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
            core: None,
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
        let mut inner = self.inner();
        let saves = inner.saves.len();
        inner.listed_after.push(saves);
        match &inner.refuses_moments {
            Some(error) => Err(error.clone()),
            None => Ok(inner.moments.iter().map(|(s, _)| s.clone()).collect()),
        }
    }
    fn moment(&self, _: &Key, key: &SaveKey) -> Result<Vec<u8>, SourceError> {
        let mut inner = self.inner();
        inner.asked.push("moment");
        let error = inner.refuses_moments.as_ref();
        if let Some(error) = error.or(inner.breaks_moments.as_ref()) {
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

    /// The player already said from where the game goes on.
    fn has_answered(&self) {
        let folder = self.folder.path().join("sync");
        std::fs::create_dir_all(&folder).unwrap();
        let answers = br#"{"stayed":[],"first":"Stayed"}"#;
        std::fs::write(folder.join("answers.json"), answers).unwrap();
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
    let session = computer.start(Some(&entry));
    computer.sync().played_from(&entry).unwrap();
    // Should the app be killed from here on, it is where the game goes on already.
    assert_eq!(computer.offer(), None);
    session.leave().unwrap();
    later();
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
        device.has_answered();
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

/// Another app's save and its state, sent together, this long ago.
fn has_both(server: &Server, name: &str, ago: u64, n: u8) {
    let made = SystemTime::now() - Duration::from_secs(ago);
    server.has_save(&format!("{name}.srm"), made, &save(n));
    let state = state_of_another_app(14, &save(n));
    server.has_moment(&format!("{name}.state"), made, &state);
}

#[test]
fn a_moment_left_in_the_middle_of_a_save_never_goes_ahead_of_it() {
    let _one = one_at_a_time();
    // The game writes for longer than it is played: leaving it lets it finish, unseen, after the
    // moment was kept.
    let writes = "save=512\nscreen=ds\nwrite=2-300";
    for goes_away in [false, true] {
        let (server, device) = (Server::default(), Device::with(writes));
        let session = device.start(None);
        std::thread::sleep(Duration::from_millis(500));
        let asked = session.snapshot().unwrap();
        if goes_away {
            session.away().unwrap();
        } else {
            session.leave().unwrap();
        }
        let left = device.moments();
        assert!(left.iter().any(|entry| entry.cause == Cause::Leaving));
        device.shares(&server);
        device.shares(&server);
        // The whole save leaves alone: neither moment holds it.
        assert_eq!(server.inner().asked, ["send save"]);

        // Were they there all the same, nobody would be offered them in place of the save.
        for entry in &left {
            let file = device.timeline.file_of(&entry.id).unwrap();
            let id = entry.id.to_string().parse().unwrap();
            server.has_moment(&entry.id.to_string(), entry.time, &file);
            server.inner().moments.last_mut().unwrap().0.id = Some(id);
        }
        assert!(left.iter().any(|entry| entry.id == asked));
        let other = Device::with(writes);
        other.shares(&server);
        assert!(!other.offers_a_moment());
        assert_eq!(other.moments(), []);
    }
}

#[test]
fn a_moment_kept_just_before_its_save_was_known_leaves_with_it() {
    let _one = one_at_a_time();
    let (server, device) = (
        Server::default(),
        Device::with("save=512\nscreen=ds\nwrite=2-20"),
    );
    let session = device.start(None);
    // It wrote everything, and the silence that says so has not lasted.
    std::thread::sleep(Duration::from_millis(1000));
    session.leave().unwrap();
    device.shares(&server);
    assert_eq!(server.inner().asked, ["send save", "send moment"]);
}

#[test]
fn a_moment_goes_with_no_other_save_than_its_own() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    has_both(&server, "a", 120, 1);
    device.shares(&server);
    assert!(device.offers_a_moment());
    // Another save comes at nearly the same time, without its moment.
    let made = SystemTime::now() - Duration::from_secs(60);
    server.has_save("b.srm", made, &save(2));
    device.shares(&server);
    let offer = device.offer().unwrap();
    assert!(!offer.is_moment);
    let bytes = device.timeline.export(&offer.entry.unwrap()).unwrap();
    assert_eq!(bytes, save(2));
    // And one of the save before is not even kept.
    let state = state_of_another_app(14, &save(1));
    server.has_moment("late.state", SystemTime::now(), &state);
    device.shares(&server);
    assert!(!device.offers_a_moment());
    assert_eq!(device.moments().len(), 1);
}

#[test]
fn only_a_moment_later_than_all_that_is_here_is_offered_with_the_same_save() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    let made = SystemTime::now() - Duration::from_secs(120);
    server.has_save("a.srm", made, &save(1));
    device.shares(&server);
    let entry = device.offer().unwrap().entry.unwrap();
    device.plays(Some(&entry));
    let state = || state_of_another_app(14, &[save(1), vec![0]].concat());
    // It arrives after, and was made before.
    let before = SystemTime::now() - Duration::from_secs(30);
    server.has_moment("before.state", before, &state());
    device.shares(&server);
    assert_eq!(device.offer(), None);
    // By a clock that is an hour ahead.
    let ahead = SystemTime::now() + Duration::from_secs(3600);
    server.has_moment("ahead.state", ahead, &state());
    device.shares(&server);
    assert!(device.offers_a_moment());
    // The player went on here since: it is no news any more, whatever its clock says.
    device.plays(None);
    assert_eq!(device.offer(), None);
    device.shares(&server);
    assert_eq!(device.offer(), None);
}

#[test]
fn a_fresh_start_does_not_send_where_it_was_left_before_the_answer_nor_after() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    let session = device.start(None);
    session.snapshot().unwrap();
    session.leave().unwrap();
    let made = SystemTime::now() - Duration::from_secs(120);
    server.has_save("a.srm", made, &save(1));
    device.shares(&server);
    assert_eq!(server.asked("send moment"), 0);
    // They go to the server's: what was made before never passes for the newest there.
    let entry = device.offer().unwrap().entry.unwrap();
    later();
    device.plays(Some(&entry));
    device.shares(&server);
    device.shares(&server);
    assert_eq!(server.asked("send moment"), 1);
}

#[test]
fn no_to_a_moment_is_no_to_it_alone() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    let made = SystemTime::now() - Duration::from_secs(120);
    server.has_save("a.srm", made, &save(1));
    device.shares(&server);
    let entry = device.offer().unwrap().entry.unwrap();
    device.plays(Some(&entry));
    let state = |n: u8| state_of_another_app(14, &[save(1), vec![n]].concat());
    server.has_moment("b.state", SystemTime::now(), &state(1));
    device.shares(&server);
    let offer = device.offer().unwrap();
    device.sync().stay(&offer).unwrap();
    assert_eq!(device.offer(), None);
    device.shares(&server);
    assert_eq!(device.offer(), None);
    later();
    server.has_moment("c.state", SystemTime::now(), &state(2));
    device.shares(&server);
    assert!(device.offers_a_moment(), "a newer one is another");
}

#[test]
fn a_fresh_start_of_a_game_that_never_saves_waits_for_the_answer_too() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.plays(None);
    phone.shares(&server);
    assert_eq!(server.asked("send moment"), 1);
    let session = computer.start(None);
    session.snapshot().unwrap();
    session.leave().unwrap();
    computer.shares(&server);
    let entry = computer.offer().unwrap().entry.unwrap();
    computer.shares(&server);
    assert_eq!(server.asked("send moment"), 1);
    // They go where the phone is: what was made before does not leave, what follows does.
    later();
    computer.plays(Some(&entry));
    computer.shares(&server);
    computer.shares(&server);
    assert_eq!(server.asked("send moment"), 2);
}

#[test]
fn where_the_player_left_before_a_later_save_does_not_leave() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    device.saves(&save(1));
    // They play again, the game saves, and the program is killed.
    let Device {
        folder,
        timeline,
        plays,
    } = device;
    drop(timeline);
    std::fs::write(folder.path().join("game/game.sav"), save(2)).unwrap();
    let device = Device {
        timeline: Timeline::open(&folder.path().join("game"), System::Ds).unwrap(),
        folder,
        plays,
    };
    device.shares(&server);
    assert_eq!(server.inner().asked, ["send save", "send save"]);
}

#[test]
fn a_moment_the_server_calls_something_else_is_still_refused() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    has_both(&server, "a", 120, 1);
    device.shares(&server);
    let offer = device.offer().unwrap();
    assert!(offer.is_moment);
    device
        .sync()
        .does_not_open(offer.entry.as_ref().unwrap())
        .unwrap();
    server.inner().moments[0].0.key = SaveKey::of(&["another name"]);
    device.shares(&server);
    assert!(!device.offers_a_moment());
}

// The saves go first.

#[test]
fn a_save_that_waits_leaves_before_the_moments_are_asked_for() {
    let _one = one_at_a_time();
    for has_answered in [false, true] {
        let (server, device) = (Server::default(), Device::new());
        if has_answered {
            device.has_answered();
        } else {
            // It is alone with its server: there was never anything to answer.
            device.saves(&save(1));
            device.shares(&server);
        }
        device.saves(&save(2));
        server.inner().listed_after.clear();
        device.shares(&server);
        let all = server.inner().saves.len();
        assert_eq!(server.inner().listed_after, [all], "{has_answered}");
        assert_eq!(server.asked("send save"), all);
    }
}

#[test]
fn a_save_made_while_a_moment_comes_or_goes_does_not_wait_for_the_others() {
    let _one = one_at_a_time();
    // While one comes.
    let (server, device) = (Server::default(), Device::new());
    device.has_answered();
    device.saves(&save(1));
    device.shares(&server);
    let later = SystemTime::now() + Duration::from_secs(60);
    server.has_moment("a.state", later, &state_of_another_app(9, &save(1)));
    server.inner().asked.clear();
    let saves = std::cell::Cell::new(false);
    let sync = device.sync();
    let game_saves = || {
        if sync.status().doing == Doing::Receiving(1) && !saves.replace(true) {
            device.saves(&save(2));
        }
    };
    sync.run(&server, &game(), &game_saves).unwrap();
    assert_eq!(server.inner().asked[..2], ["moment", "send save"]);

    // While two leave.
    let (server, device) = (Server::default(), Device::new());
    device.has_answered();
    let session = device.start(None);
    for _ in 0..2 {
        session.snapshot().unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    session.leave().unwrap();
    let saves = std::cell::Cell::new(false);
    let sync = device.sync();
    let game_saves = || {
        if matches!(sync.status().doing, Doing::Sending(_)) && !saves.replace(true) {
            device.saves(&save(2));
        }
    };
    sync.run(&server, &game(), &game_saves).unwrap();
    assert_eq!(server.inner().asked[..2], ["send moment", "send save"]);
}

#[test]
fn a_save_the_server_refuses_is_not_sent_again_before_each_moment() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    device.has_answered();
    let session = device.start(None);
    for _ in 0..3 {
        session.snapshot().unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    session.leave().unwrap();
    device.shares(&server);
    device.saves(&save(1));
    let later = SystemTime::now() + Duration::from_secs(60);
    for (n, name) in ["a.state", "b.state"].iter().enumerate() {
        let made = later + Duration::from_secs(n as u64);
        server.has_moment(name, made, &state_of_another_app(9, &save(1)));
    }
    server.inner().asked.clear();
    server.inner().refuses_saves = Some(SourceError::Refused);
    let _ = device.sync().run(&server, &game(), &|| ());
    assert_eq!(server.asked("send save"), 1);
    assert_eq!(server.asked("moment"), 2);
}

#[test]
fn a_save_that_is_here_can_be_offered_while_its_moment_is_still_on_its_way() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.saves(&save(1));
    phone.shares(&server);
    let sync = computer.sync();
    let seen = std::cell::Cell::new(false);
    let look = || {
        let offer = sync.newer().unwrap();
        if offer.is_some_and(|offer| offer.entry.is_none()) && computer.timeline.list().len() == 1 {
            // Whoever waited long enough looks for themselves.
            let offer = computer.offer().unwrap();
            assert!(!offer.is_moment && offer.entry.is_some());
            seen.set(true);
        }
    };
    sync.run(&server, &game(), &look).unwrap();
    assert!(seen.get());
}

#[test]
fn a_save_is_not_offered_alone_before_the_moments_are_known() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    device.has_answered();
    let made = SystemTime::now() + Duration::from_secs(60);
    server.has_save("a.srm", made, &save(5));
    server.has_moment("a.state", made, &state_of_another_app(14, &save(5)));
    // One of its own waits: the moments are asked for after it.
    device.saves(&save(1));
    let sync = device.sync();
    let alone = std::cell::Cell::new(false);
    let look = || {
        let offer = sync.newer().unwrap();
        alone.set(alone.get() | offer.is_some_and(|o| !o.is_moment && o.entry.is_some()));
    };
    sync.run(&server, &game(), &look).unwrap();
    assert!(!alone.get(), "one offer, not two");
    assert!(device.offers_a_moment());
}

// The first use, when the server only has a moment.

/// A phone left a game that never saved, and a computer played it from nothing without network.
fn played_apart() -> (Server, Device, Device) {
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.plays(None);
    phone.shares(&server);
    computer.saves(&save(1));
    server.inner().asked.clear();
    (server, phone, computer)
}

#[test]
fn a_moment_alone_on_the_server_is_offered_and_holds_what_was_made_here() {
    let _one = one_at_a_time();
    for takes in [false, true] {
        let (server, _phone, computer) = played_apart();
        for _ in 0..2 {
            assert_eq!(computer.shares(&server).sent, 0);
            let offer = computer.offer().unwrap();
            assert!(offer.is_moment && offer.is_first && offer.entry.is_some());
        }
        assert_eq!(server.inner().asked, ["moment"]);
        let offer = computer.offer().unwrap();
        if takes {
            computer.plays(offer.entry.as_ref());
            computer.shares(&server);
            // What was made before never passes for the newest.
            assert_eq!(server.asked("send save"), 0);
        } else {
            computer.sync().stay(&offer).unwrap();
            computer.shares(&server);
            assert_eq!(server.asked("send save"), 1);
        }
        assert_eq!(computer.offer(), None);
    }
}

#[test]
fn a_moment_is_offered_even_when_it_holds_a_save_that_is_only_here() {
    let _one = one_at_a_time();
    // The game writes the same blank save wherever it starts, and the phone was not left since.
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.saves(&save(1));
    phone.shares(&server);
    server.inner().saves.clear();
    computer.saves(&save(1));
    assert_eq!(computer.shares(&server).sent, 0);
    assert!(computer.offers_a_moment());
}

#[test]
fn a_moment_that_is_useless_here_holds_nothing() {
    let _one = one_at_a_time();
    let (server, _phone, computer) = played_apart();
    // It says it is one of ours, and is not.
    server.inner().moments[0].1 = b"PK\x03\x04 and nothing".to_vec();
    computer.shares(&server);
    assert_eq!(server.inner().asked[..2], ["moment", "send save"]);
    // Nothing proves that this one is of this game.
    let (server, device) = (Server::default(), Device::new());
    let state = state_of_another_app(14, &save(1));
    server.has_moment("a.state", SystemTime::now(), &state);
    device.saves(&save(1));
    device.shares(&server);
    assert_eq!(server.asked("send save"), 1);
}

#[test]
fn a_moment_of_another_app_is_not_even_fetched_when_no_save_can_prove_its_game() {
    let _one = one_at_a_time();
    let (server, _phone, computer) = played_apart();
    let later = SystemTime::now() + Duration::from_secs(60);
    server.has_moment("a.state", later, &state_of_another_app(14, &save(1)));
    computer.shares(&server);
    assert_eq!(server.asked("moment"), 1);
    // The save it holds was made here, and may be the blank one of any game.
    let ours = server.inner().moments[0].0.id.unwrap().to_string();
    let offer = computer.offer().unwrap().entry.unwrap();
    assert_eq!(offer.to_string(), ours);
}

#[test]
fn a_moment_that_does_not_open_holds_nothing_any_more() {
    let _one = one_at_a_time();
    let (server, _phone, computer) = played_apart();
    computer.shares(&server);
    let entry = computer.offer().unwrap().entry.unwrap();
    computer.sync().does_not_open(&entry).unwrap();
    assert_eq!(computer.offer(), None);
    computer.shares(&server);
    assert_eq!(server.asked("send save"), 1);
}

#[test]
fn a_moment_an_update_of_the_emulator_cannot_load_holds_nothing_any_more() {
    let _one = one_at_a_time();
    let (server, _phone, mut computer) = played_apart();
    computer.shares(&server);
    assert!(computer.offers_a_moment());
    // The app was closed without an answer, then updated.
    computer.plays.emulator.version = "3.0".into();
    assert_eq!(computer.offer(), None);
    computer.shares(&server);
    assert_eq!(server.asked("send save"), 1);
}

#[test]
fn a_server_that_cannot_say_which_moments_it_has_holds_no_save_for_ever() {
    let _one = one_at_a_time();
    for (error, runs) in [
        (SourceError::Refused, 1),
        (SourceError::Unsupported, 1),
        (SourceError::Unavailable, 3),
        (SourceError::Cut, 3),
        (SourceError::Offline, 3),
    ] {
        // Of all of them, then of one.
        for is_one in [false, true] {
            if is_one && runs == 1 {
                continue;
            }
            let (server, _phone, computer) = played_apart();
            if is_one {
                server.inner().breaks_moments = Some(error.clone());
            } else {
                server.inner().refuses_moments = Some(error.clone());
            }
            for run in 1..=runs {
                assert_eq!(server.asked("send save"), 0, "{error} {is_one}");
                computer.shares(&server);
                let sent = usize::from(run == runs);
                assert_eq!(server.asked("send save"), sent, "{error} {is_one}");
            }
        }
    }
}

#[test]
fn a_server_that_says_it_again_in_time_loses_no_moment() {
    let _one = one_at_a_time();
    let (server, _phone, computer) = played_apart();
    server.inner().refuses_moments = Some(SourceError::Cut);
    computer.shares(&server);
    server.inner().refuses_moments = None;
    computer.shares(&server);
    assert_eq!(server.asked("send save"), 0);
    assert!(computer.offers_a_moment());
}

// What is judged again, and what is not.

#[test]
fn a_moment_seen_before_its_save_is_offered_once_the_save_is_there() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    device.has_answered();
    device.saves(&save(1));
    device.shares(&server);
    let made = SystemTime::now() + Duration::from_secs(60);
    server.has_moment("b.state", made, &state_of_another_app(14, &save(2)));
    for _ in 0..3 {
        device.shares(&server);
        assert_eq!(device.offer(), None);
        assert_eq!(server.asked("moment"), 1, "it is fetched once");
    }
    server.has_save("b.srm", made, &save(2));
    device.shares(&server);
    assert!(device.offers_a_moment());
    assert_eq!(server.asked("moment"), 2);
}

#[test]
fn a_moment_of_ours_kept_before_its_save_came_goes_with_it_afterwards() {
    let _one = one_at_a_time();
    let (server, phone, computer) = (Server::default(), Device::new(), Device::new());
    phone.saves(&save(1));
    phone.shares(&server);
    let saves = std::mem::take(&mut server.inner().saves);
    computer.shares(&server);
    assert!(computer.offers_a_moment());
    server.inner().saves = saves;
    computer.shares(&server);
    assert!(computer.offers_a_moment(), "with its save");
    assert_eq!(server.asked("moment"), 1);
}

#[test]
fn what_the_bytes_say_and_a_save_that_is_known_are_not_judged_again() {
    let _one = one_at_a_time();
    for state in [
        state_of_another_app(9, &save(1)),
        state_of_another_app(14, &save(1)),
    ] {
        let (server, device) = (Server::default(), Device::new());
        let ago = |seconds| SystemTime::now() - Duration::from_secs(seconds);
        server.has_save("a.srm", ago(300), &save(1));
        server.has_save("b.srm", ago(200), &save(2));
        server.has_moment("c.state", ago(100), &state);
        device.shares(&server);
        assert_eq!(server.asked("moment"), 1);
        server.has_save("c.srm", ago(90), &save(3));
        device.shares(&server);
        assert_eq!(server.asked("moment"), 1);
        assert!(!device.offers_a_moment());
    }
}

#[test]
fn a_moment_the_listing_says_cannot_load_is_not_fetched() {
    let _one = one_at_a_time();
    let mib = 1 << 20;
    for (size, core, is_fetched) in [
        (7 * mib, None, false),
        (20 * mib, None, true),
        (20 * mib, Some(""), true),
        (20 * mib, Some("melonDS DS"), true),
        (20 * mib, Some("melondsds_libretro"), true),
        (20 * mib, Some("DeSmuME"), false),
    ] {
        let (server, mut device) = (Server::default(), Device::new());
        device.plays.emulator = cartouche_emu::pinned(System::Ds);
        let made = SystemTime::now();
        server.has_save("a.srm", made, &save(5));
        server.has_moment("a.state", made, &state_of_another_app(14, &save(5)));
        {
            let mut inner = server.inner();
            let there = &mut inner.moments[0].0;
            (there.size, there.core) = (size, core.map(str::to_owned));
        }
        device.shares(&server);
        assert_eq!(server.asked("moment"), usize::from(is_fetched), "{core:?}");
        assert_eq!(device.offers_a_moment(), is_fetched);
        // It was not refused for good: the server may say better.
        {
            let mut inner = server.inner();
            let there = &mut inner.moments[0].0;
            (there.size, there.core) = (20 * mib, None);
        }
        device.shares(&server);
        assert!(device.offers_a_moment());
    }
}

#[test]
fn a_moment_that_is_not_what_was_listed_is_not_fetched_again_until_it_changes() {
    let _one = one_at_a_time();
    let (server, device) = (Server::default(), Device::new());
    let made = SystemTime::now();
    server.has_save("a.srm", made, &save(5));
    server.has_moment("a.state", made, &state_of_another_app(14, &save(5)));
    server.inner().breaks_moments = Some(SourceError::WrongFile);
    for _ in 0..3 {
        device.shares(&server);
        assert_eq!(server.asked("moment"), 1);
        assert!(!device.offers_a_moment(), "the save is");
    }
    server.inner().breaks_moments = None;
    server.inner().moments[0].0.size += 1;
    device.shares(&server);
    assert!(device.offers_a_moment());
}
