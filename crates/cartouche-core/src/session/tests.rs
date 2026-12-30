//! The timeline with a game running: the fake core of `cartouche-emu`, at its real speed.

use std::io::{BufRead, BufReader, Write};
use std::ops::Range;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::{MutexGuard, Weak};

use cartouche_emu::{Disk, RealDisk, System};

use super::*;
use crate::{Kind, Listed, MadeBy, Moment, Plays};

/// There is one core at a time in the program, and `cargo test` runs the tests on several threads.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    lock(&ONE)
}

#[derive(Default)]
struct Seen {
    frames: AtomicU64,
    news: Mutex<Vec<News>>,
}

struct App(Arc<Seen>);

impl Output for App {
    fn frame(&mut self, _: Vec<Picture>) {}
    fn sound(&mut self, _: &[i16], _: f64) {
        self.0.frames.fetch_add(1, Ordering::Relaxed);
    }
    fn saved(&mut self, _: &[u8]) {}
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &io::Error) {}
}

/// Waits for what happens on another thread.
fn until(what: &str, mut happened: impl FnMut() -> bool) {
    let start = Instant::now();
    while !happened() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct Device {
    folder: PathBuf,
    seen: Arc<Seen>,
}

const QUIET_GAME: &str = "save=512\nscreen=ds";

impl Device {
    fn new(folder: &Path) -> Device {
        // Cargo leaves the fake core beside the program of the tests.
        let (prefix, suffix) = (std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX);
        let tests = std::env::current_exe().unwrap();
        let fake = tests.with_file_name(format!("{prefix}cartouche_fake_core{suffix}"));
        let core = folder.join(format!("{prefix}melondsds_libretro{suffix}"));
        std::fs::copy(fake, core).unwrap();
        Device {
            folder: folder.to_owned(),
            seen: Arc::default(),
        }
    }

    fn game(&self, script: &str) {
        std::fs::write(self.folder.join("a.nds"), script).unwrap();
    }

    fn place(&self) -> Place {
        Place {
            game: self.folder.join("a.nds"),
            cores: self.folder.clone(),
            folder: self.folder.join("emulators"),
        }
    }

    fn saves(&self) -> PathBuf {
        self.folder.join("saves")
    }

    fn open(&self) -> Timeline {
        Timeline::open(&self.saves(), System::Ds).unwrap()
    }

    fn start(&self, timeline: &Timeline, from: Option<&EntryId>) -> Result<Session, Error> {
        let seen = self.seen.clone();
        let news = move |news| lock(&seen.news).push(news);
        Session::start(timeline, self.place(), from, App(self.seen.clone()), news)
    }

    fn game_save(&self) -> Vec<u8> {
        std::fs::read(self.saves().join("game.sav")).unwrap()
    }

    /// Waits for a few frames.
    fn play(&self) {
        let from = self.seen.frames.load(Ordering::Relaxed);
        until("the game goes on", || {
            self.seen.frames.load(Ordering::Relaxed) > from + 3
        });
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.folder.join("emulators/files/log.txt")).unwrap()
    }

    /// What the game did first since it was last started: went back to a moment, or was late for a
    /// frame. The log goes on while the game plays, so its end says nothing of the start.
    fn first_move(&self) -> Option<String> {
        let log = self.log();
        let (_, started) = log.rsplit_once("load ").unwrap();
        let mut moves = started
            .lines()
            .filter(|l| l.starts_with("back to ") || l.starts_with("frame "));
        moves.next().map(str::to_owned)
    }
}

fn save(n: u8) -> Vec<u8> {
    vec![n; 512]
}

fn entries(timeline: &Timeline) -> Vec<Entry> {
    let entry = |listed| match listed {
        Listed::Entry(entry) => entry,
        Listed::Unreadable { file, why, .. } => panic!("{file}: {why}"),
    };
    timeline.list().into_iter().map(entry).collect()
}

fn causes(timeline: &Timeline) -> Vec<Cause> {
    entries(timeline).iter().map(|e| e.cause).collect()
}

/// Where they are in a state of the fake core, which looks like melonDS's, with a save of 512 bytes.
const FRAME: Range<usize> = 32..36;
const MEMORY: Range<usize> = 59..59 + 512;

/// The frame and the save memory of a snapshot of the fake core.
fn moment(timeline: &Timeline, id: &EntryId) -> (u32, Vec<u8>) {
    match timeline.content(id).unwrap() {
        Content::Snapshot(state) => {
            let frame = state.data[FRAME].try_into().unwrap();
            (u32::from_le_bytes(frame), state.data[MEMORY].to_vec())
        }
        Content::Save(_) => panic!("not a snapshot"),
    }
}

/// Adds a snapshot of the running game with another content.
fn forge(session: &Session, change: impl FnOnce(&mut Emulator, &mut State)) -> EntryId {
    let mut emulator = session.emulator.clone();
    let mut state = session.with_player(Player::state).unwrap();
    change(&mut emulator, &mut state);
    let new = New::snapshot(Cause::Asked, &emulator, &state, "forged");
    session.timeline.add(new).unwrap().id
}

#[test]
fn going_back_first_keeps_the_present_so_that_it_can_be_undone() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    let first = session.snapshot().unwrap();
    device.play();
    session.pause().unwrap();
    session.go_back(&first).unwrap();

    assert_eq!(causes(&timeline), [Cause::BeforeGoingBack, Cause::Asked]);
    let present = entries(&timeline)[0].clone();
    assert_eq!(present.cause.made_by(), MadeBy::Automatic);
    assert_eq!(timeline.picture(&present.id).unwrap().len(), 2);
    let (then, now) = (
        moment(&timeline, &first).0,
        moment(&timeline, &present.id).0,
    );
    assert!(then < now);
    // Undone. Nothing moved since, so nothing more is kept.
    session.go_back(&present.id).unwrap();
    assert_eq!(entries(&timeline).len(), 2);
    let log = device.log();
    let back: Vec<_> = log.lines().filter(|l| l.starts_with("back to")).collect();
    assert_eq!(
        back,
        [
            format!("back to frame {then}"),
            format!("back to frame {now}")
        ]
    );
}

#[test]
fn going_back_to_a_save_restarts_the_game_with_it() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    // The game never stops writing: there is always an unfinished save.
    device.game("save=512\nwrite=2-1000000\nscreen=ds");
    let timeline = device.open();
    let older = timeline.import(&save(1)).unwrap();
    std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.go_back(&older).unwrap();
    assert_eq!(device.game_save(), save(1));
    let list = entries(&timeline);
    let said: Vec<_> = list.iter().map(|e| e.cause).collect();
    assert_eq!(
        said,
        [
            Cause::Unfinished,
            Cause::BeforeGoingBack,
            Cause::Saved,
            Cause::Imported
        ]
    );
    // What the game was writing did not come back with the restart.
    let id = session.snapshot().unwrap();
    let (_, memory) = moment(&timeline, &id);
    assert_eq!(memory[511], 1);
    device.play();
    session.leave().unwrap();
    assert_eq!(timeline.export(&list[2].id).unwrap(), save(2));
}

#[test]
fn a_game_paused_when_it_goes_back_stays_paused() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let older = timeline.import(&save(1)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.pause().unwrap();
    session.go_back(&older).unwrap();
    let frames = device.seen.frames.load(Ordering::Relaxed);
    // An absence cannot be shown without waiting.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(device.seen.frames.load(Ordering::Relaxed), frames);
    session.resume().unwrap();
    device.play();
}

#[test]
fn after_a_ds_snapshot_only_what_the_game_then_saves_is_its_newest_save() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game("save=512\nwrite=100000-100001\nscreen=ds");
    let timeline = device.open();
    std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    // A moment from when the game's save was another one, just before it saves again.
    let old = forge(&session, |_, state| {
        state.data[FRAME].copy_from_slice(&99_990u32.to_le_bytes());
        state.data[MEMORY].fill(1);
    });
    session.go_back(&old).unwrap();
    assert_eq!(
        device.game_save(),
        save(2),
        "the game's save is still there"
    );
    let current = timeline.current_save().unwrap().unwrap();
    assert_eq!(timeline.export(&current).unwrap(), save(2));

    until("the game saves", || {
        let news = lock(&device.seen.news);
        news.iter()
            .any(|n| matches!(n, News::Added(e) if e.cause == Cause::Saved))
    });
    let mut newest = save(1);
    newest[0] = 0x5a;
    assert_eq!(device.game_save(), newest);
    let current = timeline.current_save().unwrap().unwrap();
    assert_eq!(timeline.export(&current).unwrap(), newest);
    let entry = entries(&timeline)
        .into_iter()
        .find(|e| e.id == current)
        .unwrap();
    assert_eq!(entry.emulator.unwrap().version, "2.0");
    assert_eq!(timeline.picture(&current).unwrap().len(), 2);
    session.leave().unwrap();
    // The one it replaced is one entry, not two.
    let same = entries(&timeline)
        .into_iter()
        .filter(|e| e.kind == Kind::Save && timeline.export(&e.id).unwrap() == save(2));
    assert_eq!(same.count(), 1);
}

#[test]
fn an_automatic_entry_comes_before_a_reset_and_on_leaving() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.reset().unwrap();
    assert!(device.log().contains("reset"));
    assert_eq!(causes(&timeline), [Cause::BeforeReset]);
    device.play();
    // In the background, then closed from there: one moment, one entry.
    session.away().unwrap();
    assert_eq!(causes(&timeline), [Cause::Leaving, Cause::BeforeReset]);
    session.leave().unwrap();
    assert_eq!(causes(&timeline), [Cause::Leaving, Cause::BeforeReset]);
    // Dropping it is leaving too.
    let session = device.start(&timeline, None).unwrap();
    device.play();
    drop(session);
    assert_eq!(entries(&timeline).len(), 3);
}

#[test]
fn a_snapshot_that_cannot_load_says_why_and_the_game_goes_on() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    let other = forge(&session, |emulator, _| emulator.version = "1.0".into());
    let broken = forge(&session, |_, state| state.data.truncate(100));
    let error = session.go_back(&other).unwrap_err().to_string();
    assert_eq!(
        error,
        "this state was made by Fake core 1.0 and cannot be loaded by Fake core 2.0"
    );
    let error = session.go_back(&broken).unwrap_err();
    assert!(matches!(error, Error::Game(cartouche_emu::Error::State)));
    assert!(
        device.log().contains("back to frame"),
        "the present is back"
    );
    device.play();

    // The game's save is always a way in.
    session.start_from_save().unwrap();
    device.play();
    session.leave().unwrap();
    let Err(error) = device.start(&timeline, Some(&other)) else {
        panic!("it cannot load");
    };
    assert!(error.to_string().contains("Fake core 1.0"));
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.leave().unwrap();
}

#[test]
fn a_game_starts_from_the_entry_it_is_given() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
    let older = timeline.import(&save(1)).unwrap();
    let session = device.start(&timeline, Some(&older)).unwrap();
    assert!(matches!(
        device.start(&timeline, None),
        Err(Error::Game(cartouche_emu::Error::AlreadyPlaying))
    ));
    device.play();
    session.leave().unwrap();
    assert_eq!(device.game_save(), save(1));
    let place = entries(&timeline)[0].id.clone();
    let frame = moment(&timeline, &place).0;
    let session = device.start(&timeline, Some(&place)).unwrap();
    assert_eq!(device.first_move(), Some(format!("back to frame {frame}")));
    session.leave().unwrap();
    // The save that was replaced is still in the list.
    let mut saves = entries(&timeline)
        .into_iter()
        .filter(|e| e.kind == Kind::Save);
    assert!(saves.any(|e| timeline.export(&e.id).unwrap() == save(2)));
}

/// An output that takes longer than a frame: the game is always late.
struct Late;

impl Output for Late {
    fn frame(&mut self, _: Vec<Picture>) {}
    fn sound(&mut self, _: &[i16], _: f64) {
        std::thread::sleep(Duration::from_millis(50));
    }
    fn saved(&mut self, _: &[u8]) {}
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &io::Error) {}
}

#[test]
fn a_start_returns_once_the_game_is_back_at_its_moment_however_slow_that_is() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game("save=512\nscreen=ds\nload=slow");
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    let place = session.snapshot().unwrap();
    session.leave().unwrap();
    let back = format!("back to frame {}", moment(&timeline, &place).0);
    let session = Session::start(&timeline, device.place(), Some(&place), Late, |_| {}).unwrap();
    assert_eq!(device.first_move(), Some(back.clone()));
    // The game plays on from there, and says more when it is late.
    until("the game is late", || {
        let log = device.log();
        log.rsplit_once("back to").unwrap().1.contains("not drawn")
    });
    assert_eq!(device.first_move(), Some(back));
    session.leave().unwrap();
}

/// A disk that writes nothing until it may, or that has no space.
#[derive(Clone, Default)]
struct Slow {
    waits: Arc<AtomicBool>,
    full: Arc<AtomicBool>,
    /// When not zero, how many writes are left before it is full.
    until_full: Arc<AtomicU64>,
}

impl Disk for Slow {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        while self.waits.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if self.full.load(Ordering::Acquire) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        if self.until_full.load(Ordering::Acquire) > 0
            && self.until_full.fetch_sub(1, Ordering::AcqRel) == 1
        {
            self.full.store(true, Ordering::Release);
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
fn a_slow_or_full_disk_neither_stops_the_game_nor_loses_its_save() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game("save=512\nwrite=5-6\nscreen=ds");
    let slow = Slow::default();
    let (waits, full) = (slow.waits.clone(), slow.full.clone());
    waits.store(true, Ordering::Release);
    full.store(true, Ordering::Release);
    let disk = Box::new(slow);
    let timeline = Timeline::open_on(&device.saves(), System::Ds, disk).unwrap();
    let session = device.start(&timeline, None).unwrap();
    until("the game saves", || {
        device.saves().join("game.sav").exists()
    });
    // The writer is stuck, the game is not, and the list can still be read.
    device.play();
    assert_eq!(timeline.list(), []);
    waits.store(false, Ordering::Release);
    until("the failure is said", || {
        !lock(&device.seen.news).is_empty()
    });
    assert!(matches!(
        lock(&device.seen.news)[0],
        News::Failed(Error::Disk(_))
    ));
    assert!(session.snapshot().is_err());
    assert!(session.reset().is_err(), "not without the entry");
    assert!(!device.log().contains("reset"));
    device.play();

    full.store(false, Ordering::Release);
    session.away().unwrap();
    assert_eq!(causes(&timeline), [Cause::Saved, Cause::Leaving]);
}

#[test]
fn going_back_to_a_save_that_fails_on_the_way_leaves_the_game_where_it_was() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let slow = Slow::default();
    let disk = Box::new(slow.clone());
    let timeline = Timeline::open_on(&device.saves(), System::Ds, disk).unwrap();
    let older = timeline.import(&save(1)).unwrap();
    std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    // Room for the present moment, and for nothing after it.
    slow.until_full.store(1, Ordering::Release);
    let error = session.go_back(&older).unwrap_err();
    assert_eq!(error.to_string(), "there is no space left on this device");
    assert_eq!(device.game_save(), save(2));
    let present = entries(&timeline)[0].clone();
    assert_eq!(present.cause, Cause::BeforeGoingBack);
    let frame = moment(&timeline, &present.id).0;
    assert!(device.log().contains(&format!("back to frame {frame}\n")));
    device.play();
    slow.full.store(false, Ordering::Release);
    session.go_back(&older).unwrap();
    assert_eq!(device.game_save(), save(1));
}

#[test]
fn the_entry_that_undoes_going_back_is_there_after_an_evening() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let older = timeline.import(&save(1)).unwrap();
    let play_and_leave = |session: Session| {
        for _ in 0..12 {
            device.play();
            session.away().unwrap();
            session.resume().unwrap();
        }
        device.play();
        session.leave().unwrap();
        entries(&timeline)[0].clone()
    };
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.go_back(&older).unwrap();
    let undo = entries(&timeline)[0].clone();
    assert_eq!(undo.cause, Cause::BeforeGoingBack);
    let left = play_and_leave(session);
    // Gone on from where it was left: the same line, whose earlier moments may go.
    let session = device.start(&timeline, Some(&left.id)).unwrap();
    let ended = play_and_leave(session);
    assert_eq!(timeline.line_after(&left.id), None, "it was followed");
    assert!(timeline.line_after(&ended.id).is_some());
    // From elsewhere: what was left is the end of a line.
    let session = device.start(&timeline, Some(&older)).unwrap();
    device.play();
    session.reset().unwrap();
    let before_reset = entries(&timeline)[0].clone();
    play_and_leave(session);
    let session = device.start(&timeline, None).unwrap();
    play_and_leave(session);
    let list = entries(&timeline);
    let automatic = list
        .iter()
        .filter(|e| e.cause.made_by() == MadeBy::Automatic);
    assert!(
        automatic.count() < 20,
        "the moments along a line are thinned"
    );
    let ids: Vec<_> = list.into_iter().map(|e| e.id).collect();
    for end in [undo, ended, before_reset] {
        assert!(ids.contains(&end.id), "{:?} is gone", end.cause);
    }
}

#[test]
fn what_was_left_just_before_going_elsewhere_is_the_end_of_its_line() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let older = timeline.import(&save(1)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    let asked = session.snapshot().unwrap();
    let elsewhere: [&dyn Fn(); 4] = [
        &|| session.reset().unwrap(),
        &|| session.go_back(&older).unwrap(),
        &|| session.go_back(&asked).unwrap(),
        &|| session.start_from_save().unwrap(),
    ];
    for go in elsewhere {
        session.resume().unwrap();
        device.play();
        // The entry of leaving is then the only one: nothing moved since.
        session.away().unwrap();
        let left = entries(&timeline)[0].clone();
        assert_eq!(left.cause, Cause::Leaving);
        go();
        assert_eq!(entries(&timeline)[0].id, left.id);
        session.resume().unwrap();
        device.play();
        session.away().unwrap();
        assert!(
            timeline.line_after(&left.id).is_some(),
            "nothing followed it"
        );
    }
}

#[test]
fn a_save_made_just_before_a_restart_or_a_reset_gets_an_entry() {
    let _one = one_at_a_time();
    for reset in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let device = Device::new(folder.path());
        // A save at the start, which is not a second old when the game starts again; the next one
        // replaces it.
        device.game("save=512\nwrite=2-3\nscreen=ds");
        let timeline = device.open();
        std::fs::write(device.saves().join("game.sav"), save(1)).unwrap();
        let session = device.start(&timeline, None).unwrap();
        device.play();
        let mut made = save(1);
        made[0] = 0x5a;
        if reset {
            session.reset().unwrap();
        } else {
            session.start_from_save().unwrap();
        }
        // Now, and not once the game is left: until then the next save may replace it.
        session.away().unwrap();
        let saves: Vec<_> = entries(&timeline)
            .into_iter()
            .filter(|e| e.kind == Kind::Save)
            .map(|e| timeline.export(&e.id).unwrap())
            .collect();
        assert!(saves.contains(&made), "reset: {reset}");
    }
}

#[test]
fn starting_from_a_snapshot_over_an_unfinished_save_adds_no_entry_of_another_size() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game("save=512\nroom=1024\nscreen=ds");
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    let snapshot = session.snapshot().unwrap();
    session.leave().unwrap();
    std::fs::write(device.saves().join("game.sav"), save(1)).unwrap();
    std::fs::write(device.saves().join("game.sav.unsettled"), save(2)).unwrap();

    let session = device.start(&timeline, Some(&snapshot)).unwrap();
    device.play();
    session.leave().unwrap();
    let saves: Vec<_> = entries(&timeline)
        .into_iter()
        .filter(|e| e.kind == Kind::Save)
        .map(|e| (e.cause, e.size, timeline.export(&e.id).unwrap()[0]))
        .collect();
    assert_eq!(saves, [(Cause::Unfinished, 512, 2), (Cause::Saved, 512, 1)]);
}

#[test]
fn half_a_save_that_stays_the_same_in_the_next_game_is_still_unfinished() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    // Left in the middle of a save.
    device.game("save=512\nwrite=2-1000000\nscreen=ds");
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.leave().unwrap();
    // Nobody writes the rest of it: that it no longer changes says nothing.
    device.game(QUIET_GAME);
    let session = device.start(&timeline, None).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    session.leave().unwrap();
    let list = entries(&timeline);
    let saves: Vec<_> = list.iter().filter(|e| e.kind == Kind::Save).collect();
    assert!(!saves.is_empty());
    assert!(
        saves.iter().all(|e| e.cause == Cause::Unfinished),
        "{saves:?}"
    );
}

/// Says, when a save is finished, what the timeline already holds.
struct AtTheSave(Timeline, Sender<Vec<Cause>>);

impl Output for AtTheSave {
    fn frame(&mut self, _: Vec<Picture>) {}
    fn sound(&mut self, _: &[i16], _: f64) {}
    fn saved(&mut self, _: &[u8]) {
        let _ = self.1.send(causes(&self.0));
    }
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &io::Error) {}
}

#[test]
fn a_save_made_just_before_leaving_is_finished_once_the_moment_is_kept() {
    let _one = one_at_a_time();
    for away in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let device = Device::new(folder.path());
        // It writes while a button is held, and none is once it is left.
        device.game("save=512\nwrite=held\nscreen=ds");
        let timeline = device.open();
        let (tell, told) = mpsc::channel();
        let output = AtTheSave(timeline.clone(), tell);
        let session = Session::start(&timeline, device.place(), None, output, |_| {}).unwrap();
        session.input(Buttons::A, None);
        let state = || session.with_player(Player::state).unwrap().data;
        until("the game saves", || state()[MEMORY] != [0xff; 512]);
        if away {
            session.away().unwrap();
            // The game may be killed from now on, or go on from where it was left.
            let list = entries(&timeline);
            assert_eq!(causes(&timeline), [Cause::Saved, Cause::Leaving]);
            assert_eq!(
                state()[FRAME],
                moment(&timeline, &list[1].id).0.to_le_bytes()
            );
        }
        session.leave().unwrap();
        assert_eq!(causes(&timeline), [Cause::Saved, Cause::Leaving]);
        // The game had not moved since the moment that is kept.
        let (frame, memory) = moment(&timeline, &entries(&timeline)[1].id);
        let back = format!("back to frame {frame}\n");
        assert!(device.log().contains(&back), "{back}{}", device.log());
        // What was there was kept first.
        assert_eq!(told.recv().unwrap(), [Cause::Leaving]);
        assert_eq!(device.game_save(), memory);
        assert!(!device.saves().join("game.sav.unsettled").exists());
    }
}

#[test]
fn a_start_that_is_refused_leaves_the_games_save_as_it_was() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    let timeline = device.open();
    let older = timeline.import(&save(1)).unwrap();
    std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
    std::fs::write(device.saves().join("game.sav.unsettled"), save(3)).unwrap();
    let as_it_was = || {
        assert_eq!(device.game_save(), save(2));
        let unsettled = std::fs::read(device.saves().join("game.sav.unsettled"));
        assert_eq!(unsettled.unwrap(), save(3));
    };
    assert!(device.start(&timeline, Some(&older)).is_err(), "no game");
    as_it_was();
    for script in ["refuse", "screen=ds"] {
        device.game(script);
        assert!(device.start(&timeline, Some(&older)).is_err(), "{script}");
        as_it_was();
    }
    // Another game runs.
    device.game(QUIET_GAME);
    let elsewhere = tempfile::tempdir().unwrap();
    let other = Timeline::open(elsewhere.path(), System::Ds).unwrap();
    let session = device.start(&other, None).unwrap();
    assert!(device.start(&timeline, Some(&older)).is_err());
    as_it_was();
    session.leave().unwrap();
    let session = device.start(&timeline, Some(&older)).unwrap();
    assert_eq!(device.game_save(), save(1));
    session.leave().unwrap();
}

/// Fails if the game's own files are touched before the emulator took the game: a program killed
/// until then finds the save as it was.
struct AfterTheGame(PathBuf);

impl AfterTheGame {
    fn check(&self, path: &Path) {
        let name = path.file_name().unwrap().to_string_lossy();
        if name.starts_with("game.sav") {
            let log = std::fs::read_to_string(&self.0).unwrap_or_default();
            assert!(log.contains("load ") && !log.contains("deinit"), "{name}");
        }
    }
}

impl Disk for AfterTheGame {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.check(path);
        RealDisk.write(path, bytes)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.check(to);
        RealDisk.rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.check(path);
        RealDisk.remove(path)
    }
}

#[test]
fn the_games_save_changes_only_once_the_game_is_loaded() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let disk = Box::new(AfterTheGame(device.folder.join("emulators/files/log.txt")));
    let timeline = Timeline::open_on(&device.saves(), System::Ds, disk).unwrap();
    let older = timeline.import(&save(1)).unwrap();
    std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
    std::fs::write(device.saves().join("game.sav.unsettled"), save(3)).unwrap();
    let session = device.start(&timeline, Some(&older)).unwrap();
    session.leave().unwrap();
    assert_eq!(device.game_save(), save(1));
}

#[test]
fn going_back_on_a_full_disk_never_stops_the_game() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    // Always in the middle of a save, so that something is still to be kept.
    device.game("save=512\nwrite=2-1000000\nscreen=ds");
    let slow = Slow::default();
    let timeline = Timeline::open_on(&device.saves(), System::Ds, Box::new(slow.clone())).unwrap();
    let older = timeline.import(&save(1)).unwrap();
    std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    slow.until_full.store(1, Ordering::Release);
    assert!(session.start_from_save().is_err());
    device.play();
    slow.full.store(false, Ordering::Release);
    // Room for the present moment, then also for the unfinished save, then for half of the change.
    for room in 1..=3 {
        device.play();
        slow.until_full.store(room, Ordering::Release);
        let error = session.go_back(&older).unwrap_err();
        assert_eq!(
            error.to_string(),
            "there is no space left on this device",
            "{room}"
        );
        assert_eq!(device.game_save(), save(2), "{room}");
        device.play();
        slow.full.store(false, Ordering::Release);
    }
    session.leave().unwrap();
}

#[test]
fn a_game_that_cannot_start_again_says_that_it_ended_and_loses_nothing() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let older = timeline.import(&save(1)).unwrap();
    std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    // The card with the games was taken out.
    std::fs::remove_file(device.folder.join("a.nds")).unwrap();
    let error = session.go_back(&older).unwrap_err();
    assert!(matches!(error, Error::Ended(_)), "{error}");
    assert!(
        error.to_string().starts_with("the game had to stop"),
        "{error}"
    );
    assert_eq!(device.game_save(), save(2));
    drop(session);
    device.game(QUIET_GAME);
    assert_eq!(
        causes(&timeline)[..2],
        [Cause::Leaving, Cause::BeforeGoingBack]
    );
    let present = entries(&timeline)[1].clone();
    let session = device.start(&timeline, Some(&present.id)).unwrap();
    session.leave().unwrap();
}

/// Asks the session it plays for something that would wait for itself.
struct Asking {
    session: Arc<OnceLock<Weak<Session>>>,
    answer: Sender<Result<EntryId, Error>>,
    asked: bool,
}

impl Output for Asking {
    fn frame(&mut self, _: Vec<Picture>) {}
    fn sound(&mut self, _: &[i16], _: f64) {
        // Once: the session must not end here, on the game's thread.
        if !self.asked
            && let Some(session) = self.session.get().and_then(Weak::upgrade)
        {
            self.asked = true;
            let _ = self.answer.send(session.snapshot());
        }
    }
    fn saved(&mut self, _: &[u8]) {}
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &io::Error) {}
}

#[test]
fn a_session_asked_from_its_own_output_refuses_instead_of_waiting_for_ever() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let slot = Arc::new(OnceLock::new());
    let (answer, answers) = mpsc::channel();
    let output = Asking {
        session: slot.clone(),
        answer,
        asked: false,
    };
    let session = Session::start(&timeline, device.place(), None, output, |_| {}).unwrap();
    let session = Arc::new(session);
    let _ = slot.set(Arc::downgrade(&session));
    let answer = answers.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(matches!(
        answer,
        Err(Error::Game(cartouche_emu::Error::FromOutput))
    ));
    until("the output lets go", || Arc::strong_count(&session) == 1);
    Arc::into_inner(session).unwrap().leave().unwrap();
}

const STOP_AT: &str = "CARTOUCHE_TEST_STOP_AT";
const STOP_IN: &str = "CARTOUCHE_TEST_STOP_IN";
const STOPPED: &str = "waits to be killed";

/// A disk that stops for ever at step `left`, half of the write done, until the program is killed.
struct Killed {
    left: usize,
}

impl Killed {
    fn step(&mut self, half: impl FnOnce()) {
        if self.left == 0 {
            half();
            println!("\n{STOPPED}");
            let _ = io::stdout().flush();
            loop {
                std::thread::park();
            }
        }
        self.left -= 1;
    }
}

impl Disk for Killed {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.step(|| std::fs::write(path, &bytes[..bytes.len() / 2]).unwrap());
        RealDisk.write(path, bytes)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.step(|| ());
        RealDisk.rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.step(|| ());
        RealDisk.remove(path)
    }
}

/// The program that [`the_app_killed_at_any_step_loses_no_entry`] kills. By itself it does nothing.
#[test]
fn the_app_to_kill() {
    let (Ok(left), Ok(folder)) = (std::env::var(STOP_AT), std::env::var(STOP_IN)) else {
        return;
    };
    let device = Device {
        folder: folder.into(),
        seen: Arc::default(),
    };
    let disk = Box::new(Killed {
        left: left.parse().unwrap(),
    });
    let timeline = Timeline::open_on(&device.saves(), System::Ds, disk).unwrap();
    let older = entries(&timeline).pop().unwrap().id;
    let session = device.start(&timeline, None).unwrap();
    device.play();
    let asked = session.snapshot().unwrap();
    device.play();
    session.go_back(&older).unwrap();
    device.play();
    session.go_back(&asked).unwrap();
    device.play();
    session.reset().unwrap();
    device.play();
    session.leave().unwrap();
}

#[test]
fn the_app_killed_at_any_step_loses_no_entry() {
    let mut steps = 0;
    loop {
        let folder = tempfile::tempdir().unwrap();
        let device = Device::new(folder.path());
        // Always in the middle of a save.
        device.game("save=512\nwrite=2-1000000\nscreen=ds");
        device.open().import(&save(1)).unwrap();
        std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
        let mut app = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "session::tests::the_app_to_kill", "--nocapture"])
            .env(STOP_AT, steps.to_string())
            .env(STOP_IN, folder.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(app.stdout.take().unwrap()).lines();
        let stopped = lines.any(|line| line.unwrap().contains(STOPPED));
        if stopped {
            app.kill().unwrap();
        }
        let ended = app.wait().unwrap();
        assert!(stopped || ended.success(), "step {steps}");

        let timeline = device.open();
        let list = entries(&timeline);
        let saves: Vec<_> = list
            .iter()
            .filter(|e| e.kind == Kind::Save)
            .map(|e| timeline.export(&e.id).unwrap())
            .collect();
        for n in [1, 2] {
            assert!(saves.contains(&save(n)), "step {steps}: save {n} is lost");
        }
        for entry in list.iter().filter(|e| e.kind == Kind::Snapshot) {
            moment(&timeline, &entry.id);
        }
        // Whatever the game finds next is in the list, and it starts.
        assert!(timeline.current_save().unwrap().is_some(), "step {steps}");
        if !stopped {
            let made: Vec<_> = list.iter().map(|e| e.cause).collect();
            assert!(made.contains(&Cause::Asked) && made.contains(&Cause::Leaving));
            break;
        }
        steps += 1;
    }
    assert!(steps > 20, "{steps}");
}

/// A program for the real emulator: it writes 0x5A at the start of its save, then 0xA5 whenever A
/// is held.
fn gba_program() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    let mut put = |at: usize, words: &[u32]| {
        for (place, word) in rom[at..].as_chunks_mut().0.iter_mut().zip(words) {
            *place = word.to_le_bytes();
        }
    };
    put(0, &[0xea00_002e]); // b 0xc0, over the header
    let program = [
        0xe3a0_0301, // mov   r0, #0x04000000  the display and the buttons
        0xe3a0_440e, // mov   r4, #0x0e000000  the save memory
        0xe3a0_505a, // mov   r5, #0x5a
        0xe5c4_5000, // strb  r5, [r4]
        0xe590_5130, // again: ldr r5, [r0, #0x130]  0 when held
        0xe315_0001, // tst   r5, #1
        0x03a0_50a5, // moveq r5, #0xa5
        0x05c4_5000, // strbeq r5, [r4]
        0xeaff_fffa, // b     again
    ];
    put(0xc0, &program);
    rom[0xb2] = 0x96; // what says it is a GBA game
    rom
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn a_gba_save_made_after_a_snapshot_just_before_leaving_is_finished() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    std::fs::write(folder.path().join("a.gba"), gba_program()).unwrap();
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        arch => arch,
    };
    let cores = format!("../../cores/{}-{arch}", std::env::consts::OS);
    let place = Place {
        game: folder.path().join("a.gba"),
        cores: Path::new(env!("CARGO_MANIFEST_DIR")).join(cores),
        folder: folder.path().join("emulators"),
    };
    let timeline = Timeline::open(&device.saves(), System::Gba).unwrap();
    let start = |from: Option<&EntryId>| {
        let app = App(device.seen.clone());
        Session::start(&timeline, place.clone(), from, app, |_| {}).unwrap()
    };
    let session = start(None);
    until("the first save is finished", || {
        device.saves().join("game.sav").exists()
    });
    let snapshot = session.snapshot().unwrap();
    session.leave().unwrap();
    assert_eq!(device.game_save()[0], 0x5a);

    let session = start(Some(&snapshot));
    session.input(Buttons::A, None);
    device.play();
    session.input(Buttons::default(), None);
    session.leave().unwrap();
    let list = entries(&timeline);
    let saves: Vec<_> = list
        .iter()
        .filter(|e| e.kind == Kind::Save)
        .map(|e| (e.cause, timeline.export(&e.id).unwrap()[0]))
        .collect();
    assert_eq!(device.game_save()[0], 0xa5);
    assert_eq!(saves, [(Cause::Saved, 0xa5), (Cause::Saved, 0x5a)]);
}

#[test]
fn a_save_left_unfinished_is_finished_from_any_entry_of_the_moment_it_was_left() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    // It writes while a button is held, and none is once it is left.
    device.game("save=512\nwrite=held\nscreen=ds");
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    session.input(Buttons::A, None);
    let state = || session.with_player(Player::state).unwrap().data;
    until("the game saves", || state()[MEMORY] != [0xff; 512]);
    session.pause().unwrap();
    let asked = session.snapshot().unwrap();
    session.leave().unwrap();
    let left = timeline.newest_left().unwrap();
    assert_ne!(asked, left);
    let made = device.game_save();
    // As if the program had been killed before the save was finished, whichever entry was the last.
    for id in [&asked, &left] {
        std::fs::write(device.saves().join("game.sav"), save(1)).unwrap();
        std::fs::write(device.saves().join("game.sav.unsettled"), &made).unwrap();
        let session = device.start(&timeline, Some(id)).unwrap();
        until("the save is finished", || device.game_save() == made);
        // From there it is no longer pending: the note stays the one of that moment.
        session.leave().unwrap();
    }
}

#[test]
fn a_save_finished_long_after_the_game_was_left_leaves_the_player_where_they_were() {
    let _one = one_at_a_time();
    for fails_twice in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let device = Device::new(folder.path());
        device.game("save=512\nwrite=held\nscreen=ds");
        let timeline = device.open();
        let session = device.start(&timeline, None).unwrap();
        session.input(Buttons::A, None);
        let state = || session.with_player(Player::state).unwrap().data;
        until("the game saves", || state()[MEMORY] != [0xff; 512]);
        // A folder in the way of the finished save, and of nothing else.
        let in_the_way = device.saves().join("game.sav.part");
        std::fs::create_dir(&in_the_way).unwrap();
        assert!(session.away().is_err());
        let first = timeline.newest_left().unwrap();
        // Hours may go by here.
        if !fails_twice {
            std::fs::remove_dir(&in_the_way).unwrap();
        }
        assert_eq!(session.leave().is_err(), fails_twice);
        // Whatever the clocks say, where the player is was said last.
        let list = entries(&timeline);
        let newest = list.iter().find(|e| e.cause == Cause::Leaving).unwrap();
        assert_ne!(newest.id, first);
        assert_eq!(moment(&timeline, &newest.id), moment(&timeline, &first));
        let made = timeline.current_save().unwrap().unwrap();
        let made = list.iter().find(|e| e.id == made).unwrap();
        let finished = !fails_twice;
        assert_eq!(made.cause == Cause::Saved, finished);
        assert!(!finished || newest.time >= made.time);
    }
}

#[test]
fn a_game_that_cannot_be_brought_back_ends_where_the_player_left_it() {
    let _one = one_at_a_time();
    for away in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let device = Device::new(folder.path());
        device.game("save=512\nwrite=held\nload=refuse\nscreen=ds");
        let timeline = device.open();
        let session = device.start(&timeline, None).unwrap();
        session.input(Buttons::A, None);
        let state = || session.with_player(Player::state).unwrap().data;
        until("the game saves", || state()[MEMORY] != [0xff; 512]);
        session.pause().unwrap();
        let left = state();
        if away {
            assert!(matches!(session.away(), Err(Error::Ended(_))));
            assert!(session.resume().is_err());
            let _ = session.leave();
        } else {
            session.leave().unwrap();
        }
        let (frame, memory) = moment(&timeline, &timeline.newest_left().unwrap());
        assert_eq!(
            (&left[FRAME], &left[MEMORY]),
            (&frame.to_le_bytes()[..], &memory[..])
        );
        // Its save was finished on the way, and nothing of the failure is in it.
        assert_eq!(device.game_save(), memory);
        assert!(!device.saves().join("game.sav.unsettled").exists());
    }
}

#[test]
fn a_game_whose_moment_cannot_be_taken_goes_on_after_the_app_was_away() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game("save=512\nwrite=held\nstate=refuse\nscreen=ds");
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    session.input(Buttons::A, None);
    device.play();
    let refused = |done| matches!(done, Err(Error::Game(cartouche_emu::Error::State)));
    assert!(refused(session.away()));
    assert!(device.saves().join("game.sav.unsettled").exists());
    session.resume().unwrap();
    device.play();
    assert!(refused(session.leave()));
}

/// A disk that refuses the first write it is asked for: the snapshot of leaving.
struct RefusesOne(bool);

impl Disk for RefusesOne {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if std::mem::replace(&mut self.0, false) {
            return Err(io::ErrorKind::StorageFull.into());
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
fn a_game_that_cannot_be_brought_back_only_ends_if_its_moment_was_kept() {
    let _one = one_at_a_time();
    for away in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let device = Device::new(folder.path());
        device.game("save=512\nwrite=held\nload=refuse\nscreen=ds");
        let disk = Box::new(RefusesOne(true));
        let timeline = Timeline::open_on(&device.saves(), System::Ds, disk).unwrap();
        let session = device.start(&timeline, None).unwrap();
        session.input(Buttons::A, None);
        device.play();
        if away {
            assert!(matches!(session.away(), Err(Error::Disk(_))));
            assert_eq!(timeline.newest_left(), None);
            session.resume().unwrap();
            device.play();
            session.leave().unwrap();
            assert!(timeline.newest_left().is_some());
        } else {
            assert!(matches!(session.leave(), Err(Error::Disk(_))));
        }
    }
}

/// Where the player really is, as the timeline says it: the newest `Leaving`.
fn left(timeline: &Timeline) -> (u32, Vec<u8>) {
    let all = entries(timeline);
    let left = all.iter().find(|e| e.cause == Cause::Leaving);
    moment(timeline, &left.expect("a place where it was left").id)
}

fn leavings(timeline: &Timeline) -> usize {
    let all = causes(timeline);
    all.iter().filter(|cause| **cause == Cause::Leaving).count()
}

#[test]
fn leaving_after_a_snapshot_says_where_the_player_is() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    // The first time nothing was ever left; the second time something was.
    for _ in 0..2 {
        let session = device.start(&timeline, None).unwrap();
        device.play();
        session.pause().unwrap();
        let asked = session.snapshot().unwrap();
        session.leave().unwrap();
        assert_eq!(left(&timeline), moment(&timeline, &asked));
        let session = device.start(&timeline, None).unwrap();
        device.play();
        device.play();
        session.leave().unwrap();
        assert_ne!(left(&timeline), moment(&timeline, &asked));
    }
}

#[test]
fn after_going_back_or_a_reset_the_player_is_at_the_new_moment_without_a_frame() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    let first = session.snapshot().unwrap();
    let of_first = timeline.picture(&first).unwrap();
    device.play();
    session.away().unwrap();
    assert_ne!(left(&timeline), moment(&timeline, &first));

    session.go_back(&first).unwrap();
    session.away().unwrap();
    assert_eq!(left(&timeline), moment(&timeline, &first));
    let newest = entries(&timeline)[0].clone();
    assert_eq!(newest.cause, Cause::Leaving);
    assert!(timeline.picture(&newest.id).unwrap() == of_first);
    let count = leavings(&timeline);
    session.away().unwrap();
    assert_eq!(leavings(&timeline), count, "away twice at the same moment");

    session.reset().unwrap();
    session.away().unwrap();
    assert_eq!(left(&timeline).0, 0);

    session.go_back(&first).unwrap();
    session.leave().unwrap();
    assert_eq!(left(&timeline), moment(&timeline, &first));

    // Started from where it was left, and left at once: it is known already.
    let count = leavings(&timeline);
    let newest = entries(&timeline)[0].id.clone();
    let session = device.start(&timeline, Some(&newest)).unwrap();
    session.pause().unwrap();
    let is_still = session.live.moves.load(Ordering::Acquire) == 0;
    session.leave().unwrap();
    assert!(!is_still || leavings(&timeline) == count);
}

#[test]
fn a_game_that_cannot_start_again_was_left_where_the_player_was() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let id = timeline.import(&save(1)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.away().unwrap();
    session.resume().unwrap();
    device.play();
    session.pause().unwrap();
    device.game("refuse");
    assert!(matches!(session.go_back(&id), Err(Error::Ended(_))));
    let _ = session.leave();
    let all = entries(&timeline);
    let kept = all.iter().find(|e| e.cause == Cause::BeforeGoingBack);
    assert_eq!(left(&timeline), moment(&timeline, &kept.unwrap().id));
}

#[test]
fn what_was_chosen_last_is_known_with_all_that_was_there_then() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let chosen = |timeline: &Timeline| {
        let chosen = timeline.last_chosen()?;
        Some((chosen.id, chosen.after))
    };
    let newest = |timeline: &Timeline| entries(timeline)[0].order;
    let brought = timeline.import(&save(3)).unwrap();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    assert_eq!(chosen(&timeline), None, "its own save is no choice");
    let moment = session.snapshot().unwrap();
    session.go_back(&brought).unwrap();
    assert_eq!(
        chosen(&timeline),
        Some((brought.clone(), newest(&timeline)))
    );
    session.go_back(&moment).unwrap();
    assert_eq!(chosen(&timeline), Some((moment.clone(), newest(&timeline))));
    let before = newest(&timeline);
    session.leave().unwrap();
    assert_eq!(chosen(&timeline), Some((moment, before)));
    drop(timeline);
    // After a restart too, and a start is a choice as well.
    let timeline = device.open();
    let session = device.start(&timeline, Some(&brought)).unwrap();
    assert_eq!(chosen(&timeline).unwrap().0, brought);
    session.leave().unwrap();
}

#[test]
fn what_going_back_puts_aside_is_there_before_the_choice_is_noted() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    // There is always an unfinished save, and the writer is always late.
    device.game("save=512\nwrite=2-1000000\nscreen=ds");
    let timeline = device.open();
    let is_late = |_| std::thread::sleep(Duration::from_millis(300));
    let output = App(device.seen.clone());
    let session = Session::start(&timeline, device.place(), None, output, is_late).unwrap();
    device.play();
    let frames = || device.seen.frames.load(Ordering::Relaxed);
    let from = frames();
    let moment = session.snapshot().unwrap();
    device.play();
    // The writer is still busy with the first when the second comes.
    session.go_back(&moment).unwrap();
    // Further than the first time: as far, it would be the same save, which has its entry.
    let back = frames();
    until("the game goes further", || frames() > back + (back - from));
    session.go_back(&moment).unwrap();
    let after = timeline.last_chosen().unwrap().after;
    session.drain();
    let list = entries(&timeline);
    let aside = list.iter().filter(|e| e.cause == Cause::Unfinished);
    let orders: Vec<u64> = aside.map(|e| e.order).collect();
    assert_eq!(orders.len(), 2);
    // One that comes after would be a save the game made since, and a program killed now would
    // start from it.
    assert!(orders[0] <= after, "{orders:?} after {after}");
    session.leave().unwrap();
}

/// A game played on another device up to a snapshot, with this save: the file that is sent, and what
/// plays there.
fn from_elsewhere(save: &[u8], change: impl FnOnce(&mut State)) -> (Vec<u8>, Plays, u32) {
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    std::fs::create_dir_all(device.saves()).unwrap();
    std::fs::write(device.saves().join("game.sav"), save).unwrap();
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.pause().unwrap();
    let id = forge(&session, |_, state| change(state));
    let plays = Plays {
        emulator: session.emulator.clone(),
        game: cartouche_emu::identify(&device.place().game).unwrap().1,
    };
    let frame = moment(&timeline, &id).0;
    (timeline.file_of(&id).unwrap(), plays, frame)
}

fn id(n: u8) -> EntryId {
    EntryId::parse(&format!("{n:02x}").repeat(16)).unwrap()
}

/// The save, then the moment that holds it.
fn receive(timeline: &Timeline, bytes: &[u8], file: Vec<u8>, plays: &Plays) -> EntryId {
    let save = crate::Received {
        id: id(1),
        from: "a phone".into(),
        time: SystemTime::now(),
        save: bytes.to_vec(),
    };
    timeline.receive(save).unwrap();
    let moment = Moment::read(file, System::Ds, plays).unwrap();
    assert_eq!(timeline.save_of(&moment), Some(id(1)));
    let (from, now) = ("a phone".to_owned(), SystemTime::now());
    timeline.receive_moment(&moment, id(2), from, now).unwrap();
    id(2)
}

#[test]
fn a_moment_of_another_device_goes_on_there_with_its_save_in_place() {
    let _one = one_at_a_time();
    let (file, plays, frame) = from_elsewhere(&save(5), |_| ());
    for older in [None, Some(save(3))] {
        for is_running in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let device = Device::new(folder.path());
            device.game(QUIET_GAME);
            std::fs::create_dir_all(device.saves()).unwrap();
            if let Some(older) = &older {
                std::fs::write(device.saves().join("game.sav"), older).unwrap();
            }
            let timeline = device.open();
            let there = receive(&timeline, &save(5), file.clone(), &plays);
            let session = if is_running {
                let session = device.start(&timeline, None).unwrap();
                device.play();
                session.go_back(&there).unwrap();
                session
            } else {
                device.start(&timeline, Some(&there)).unwrap()
            };
            assert_eq!(device.game_save(), save(5));
            assert_eq!(timeline.current_save().unwrap(), Some(id(1)));
            assert!(device.log().contains(&format!("back to frame {frame}")));
            device.play();
            session.leave().unwrap();
            // Nothing passes for a save the game made, and what was here is in the list.
            assert_eq!(device.game_save(), save(5));
            let made_here: Vec<_> = entries(&timeline)
                .into_iter()
                .filter(|e| e.kind == Kind::Save && e.from.is_none())
                .map(|e| timeline.export(&e.id).unwrap())
                .collect();
            assert_eq!(made_here, older.clone().into_iter().collect::<Vec<_>>());
            // Where the player left is a moment of this device, after the one that came.
            let left = timeline.newest_left().unwrap();
            assert_eq!(entries(&timeline)[0].id, left);
            assert!(moment(&timeline, &left).0 > frame);
            assert_eq!(moment(&timeline, &left).1, save(5));
        }
    }
}

#[test]
fn a_moment_of_another_device_that_does_not_open_leaves_everything_as_it_was() {
    let _one = one_at_a_time();
    // One byte too many: only the emulator can tell.
    let (file, plays, _) = from_elsewhere(&save(5), |state| state.data.push(0));
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    std::fs::create_dir_all(device.saves()).unwrap();
    std::fs::write(device.saves().join("game.sav"), save(3)).unwrap();
    let timeline = device.open();
    let there = receive(&timeline, &save(5), file, &plays);
    let refused = device.start(&timeline, Some(&there)).err().unwrap();
    assert!(matches!(refused, Error::Game(cartouche_emu::Error::State)));
    assert_eq!(device.game_save(), save(3));

    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.go_back(&there).unwrap_err();
    assert_eq!(device.game_save(), save(3));
    device.play();
    // The save that came with it is what is left to play from.
    assert_eq!(timeline.save_with(&there), Some(id(1)));
    session.go_back(&id(1)).unwrap();
    assert_eq!(device.game_save(), save(5));
}

#[test]
fn a_moment_that_does_not_open_leaves_no_save_where_there_was_none() {
    let _one = one_at_a_time();
    let (file, plays, _) = from_elsewhere(&save(5), |state| state.data.push(0));
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game(QUIET_GAME);
    let timeline = device.open();
    let there = receive(&timeline, &save(5), file, &plays);
    let session = device.start(&timeline, None).unwrap();
    device.play();
    session.go_back(&there).unwrap_err();
    assert!(!timeline.has_save().unwrap());
    device.play();
    session.go_back(&id(1)).unwrap();
    assert_eq!(device.game_save(), save(5));
}

#[test]
fn a_moment_that_cannot_be_loaded_here_is_known_by_its_bytes() {
    let _one = one_at_a_time();
    let (file, plays, _) = from_elsewhere(&save(5), |_| ());
    let read = |file: &[u8], plays: &Plays| Moment::read(file.to_vec(), System::Ds, plays);
    assert!(read(&file, &plays).is_ok());
    let mut other_game = plays.clone();
    other_game.game = "0".repeat(64);
    assert!(read(&file, &other_game).is_err());
    let mut other_version = plays.clone();
    other_version.emulator.version = "2.1".into();
    assert!(read(&file, &other_version).is_err());
    let mut damaged = file.clone();
    let name = b"snapshot.state";
    let content = damaged.windows(name.len()).position(|w| w == name);
    damaged[content.unwrap() + name.len() + 1] ^= 0xff;
    for bad in [&file[..file.len() / 2], b"", b"MELN", &damaged] {
        assert!(read(bad, &plays).is_err());
    }
}

/// The same file, which says something else of itself, with these pictures.
fn rewritten(file: &[u8], says: impl Fn(&str) -> String, pictures: &[Vec<u8>]) -> Vec<u8> {
    let mut from = zip::ZipArchive::new(io::Cursor::new(file)).unwrap();
    let mut read = |name: &str| {
        let mut bytes = Vec::new();
        let mut file = from.by_name(name).unwrap();
        io::Read::read_to_end(&mut file, &mut bytes).unwrap();
        bytes
    };
    let header = says(&String::from_utf8(read("entry.txt")).unwrap());
    let state = read("snapshot.state");
    let names = (1..).map(|n| format!("screen-{n}.rgba"));
    let parts = [
        ("entry.txt".to_owned(), header.into_bytes()),
        ("snapshot.state".to_owned(), state),
    ];
    let mut to = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in parts.into_iter().chain(names.zip(pictures.iter().cloned())) {
        to.start_file(name, options).unwrap();
        to.write_all(&bytes).unwrap();
    }
    to.finish().unwrap().into_inner()
}

#[test]
fn a_moment_only_brings_the_pictures_its_console_has() {
    let _one = one_at_a_time();
    let (file, plays, _) = from_elsewhere(&save(5), |_| ());
    let whole = |width: usize, height: usize| vec![7; width * height * 4];
    let (screen, gba) = ("screen=256x192\n", "screen=240x160\n");
    for (system, says, pictures, kept) in [
        (System::Ds, screen.repeat(2), vec![whole(256, 192); 2], 2),
        (System::Gba, gba.to_owned(), vec![whole(240, 160)], 1),
        // More than there are, or of another size.
        (System::Ds, screen.repeat(3), vec![whole(256, 192); 3], 0),
        (System::Ds, screen.to_owned(), vec![whole(256, 192)], 0),
        (System::Ds, gba.repeat(2), vec![whole(240, 160); 2], 0),
        (System::Gba, screen.repeat(2), vec![whole(256, 192); 2], 0),
        (
            System::Ds,
            "screen=1000x1000\n".repeat(2),
            vec![whole(1000, 1000); 2],
            0,
        ),
        // More than any number holds.
        (
            System::Ds,
            "screen=4294967295x4294967295\n".into(),
            vec![whole(1, 1)],
            0,
        ),
        (System::Ds, screen.repeat(2), vec![whole(256, 191); 2], 0),
    ] {
        let without = |header: &str| {
            let lines = header.lines().filter(|line| !line.starts_with("screen="));
            lines.map(|line| format!("{line}\n")).collect::<String>()
        };
        let file = rewritten(&file, |header| without(header) + &says, &pictures);
        let moment = Moment::read(file, system, &plays).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let timeline = Timeline::open(folder.path(), system).unwrap();
        let (from, now) = ("a phone".to_owned(), SystemTime::now());
        timeline.receive_moment(&moment, id(2), from, now).unwrap();
        assert_eq!(timeline.picture(&id(2)).unwrap().len(), kept, "{says}");
    }
}

#[test]
fn a_moment_larger_than_any_of_its_console_is_refused_before_it_is_read() {
    let _one = one_at_a_time();
    let zeros = |system, size: usize| {
        let (file, plays, _) = from_elsewhere(&save(5), |state| state.data = vec![0; size]);
        Moment::read(file, system, &plays).err()
    };
    let larger = Some("it is larger than any snapshot".to_owned());
    assert_eq!(zeros(System::Gba, 3 << 20), larger);
    assert_eq!(zeros(System::Ds, 3 << 20), None);
    assert_eq!(zeros(System::Ds, 33 << 20), larger);
}

#[test]
fn a_save_cut_by_a_kill_between_two_parts_gets_the_entry_of_the_whole() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game("save=512\nwrite=2-230\nquiet=10-220\nscreen=ds");
    let timeline = device.open();
    let session = device.start(&timeline, None).unwrap();
    let state = "game.sav.unsettled-state";
    until("the first silence", || device.saves().join(state).exists());
    assert_eq!(causes(&timeline), []);
    // What a kill would leave there.
    let killed = folder.path().join("killed");
    std::fs::create_dir(&killed).unwrap();
    for name in ["game.sav.unsettled", state] {
        std::fs::copy(device.saves().join(name), killed.join(name)).unwrap();
    }
    session.leave().unwrap();
    drop(timeline);

    let timeline = Timeline::open(&killed, System::Ds).unwrap();
    assert_eq!(causes(&timeline), [Cause::Unfinished]);
    let session = device.start(&timeline, None).unwrap();
    until("the whole save", || entries(&timeline).len() == 2);
    session.leave().unwrap();
    let mut whole = vec![0xff; 512];
    whole[..8].fill(0x5a);
    whole[218..228].fill(0x5a);
    let saves: Vec<_> = entries(&timeline)
        .into_iter()
        .filter(|e| e.kind == Kind::Save)
        .map(|e| (e.cause, timeline.export(&e.id).unwrap() == whole))
        .collect();
    assert_eq!(saves, [(Cause::Saved, true), (Cause::Unfinished, false)]);
}

/// The ways to go elsewhere than where the game is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Going {
    Reset,
    ToSnapshot,
    ToSave,
    ToNewest,
}

const GOINGS: [Going; 4] = [
    Going::Reset,
    Going::ToSnapshot,
    Going::ToSave,
    Going::ToNewest,
];

/// A game over `save(2)` with a save and a snapshot in its list, that has just saved again, or is
/// at it.
struct Saving {
    device: Device,
    session: Session,
    timeline: Timeline,
    slow: Slow,
    imported: EntryId,
    asked: EntryId,
    _folder: tempfile::TempDir,
}

impl Saving {
    /// `script` says when it writes. This waits for its first byte.
    fn new(script: &str) -> Saving {
        let folder = tempfile::tempdir().unwrap();
        let device = Device::new(folder.path());
        device.game(&format!("save=512\nscreen=ds\n{script}"));
        let slow = Slow::default();
        let disk = Box::new(slow.clone());
        let timeline = Timeline::open_on(&device.saves(), System::Ds, disk).unwrap();
        let imported = timeline.import(&save(1)).unwrap();
        std::fs::write(device.saves().join("game.sav"), save(2)).unwrap();
        let session = device.start(&timeline, None).unwrap();
        let asked = session.snapshot().unwrap();
        session.input(Buttons::A, None);
        let state = || session.with_player(Player::state).unwrap().data;
        until("the game saves", || state()[MEMORY] != save(2));
        session.input(Buttons::default(), None);
        Saving {
            device,
            session,
            timeline,
            slow,
            imported,
            asked,
            _folder: folder,
        }
    }

    fn go(&self, going: Going) -> Result<(), Error> {
        match going {
            Going::Reset => self.session.reset(),
            Going::ToSnapshot => self.session.go_back(&self.asked),
            Going::ToSave => self.session.go_back(&self.imported),
            Going::ToNewest => self.session.start_from_save(),
        }
    }

    /// What came to the list since the game started, the oldest first.
    fn since(&self) -> Vec<Entry> {
        self.session.drain();
        let mut list = entries(&self.timeline);
        list.reverse();
        let at = list.iter().position(|e| e.id == self.asked).unwrap();
        list.split_off(at + 1)
    }

    fn causes(&self) -> Vec<Cause> {
        self.since().iter().map(|e| e.cause).collect()
    }

    /// The save memory now.
    fn memory(&self) -> Vec<u8> {
        self.session.with_player(Player::state).unwrap().data[MEMORY].to_vec()
    }

    fn aside(&self) -> bool {
        self.device.saves().join("game.sav.kept-1").exists()
    }
}

fn kept_before(going: Going) -> Cause {
    match going {
        Going::Reset => Cause::BeforeReset,
        _ => Cause::BeforeGoingBack,
    }
}

#[test]
fn a_save_made_just_before_a_reset_or_going_back_is_finished_first() {
    let _one = one_at_a_time();
    for going in GOINGS {
        for paused in [false, true] {
            let game = Saving::new("write=held");
            if paused {
                game.session.pause().unwrap();
            }
            let started = Instant::now();
            game.go(going).unwrap();
            println!("{going:?}: {:?}", started.elapsed());
            // The moment of the press, then its save, whole: nothing is left to doubt.
            let since = game.since();
            assert_eq!(
                game.causes(),
                [kept_before(going), Cause::Saved],
                "{going:?}"
            );
            let (frame, memory) = moment(&game.timeline, &since[0].id);
            assert_eq!(game.timeline.export(&since[1].id).unwrap(), memory);
            assert!(!game.aside(), "{going:?}");
            // The game went no further than that before it went elsewhere.
            let log = game.device.log();
            assert!(log.contains(&format!("back to frame {frame}\n")), "{log}");
            let expected = match going {
                Going::ToSave => save(1),
                _ => memory.clone(),
            };
            assert_eq!(game.device.game_save(), expected, "{going:?}");
            let expected = match going {
                Going::ToSnapshot => save(2),
                _ => expected,
            };
            assert_eq!(game.memory(), expected, "{going:?}");
            if let Some(chosen) = game.timeline.last_chosen() {
                assert!(chosen.after >= since[1].order, "no save came after");
            }
            // It goes on, unless the player had stopped it.
            if paused {
                let frames = game.device.seen.frames.load(Ordering::Relaxed);
                game.memory();
                assert_eq!(game.device.seen.frames.load(Ordering::Relaxed), frames);
                game.session.resume().unwrap();
            }
            game.device.play();
            game.session.leave().unwrap();
            let list = entries(&game.timeline);
            assert!(list.iter().all(|e| e.cause != Cause::Unfinished));
        }
    }
}

#[test]
fn a_save_the_game_still_writes_at_a_reset_or_going_back_stays_unfinished() {
    let _one = one_at_a_time();
    for going in GOINGS {
        let game = Saving::new("write=2-1000000");
        game.go(going).unwrap();
        let since = game.since();
        assert_eq!(
            game.causes()[..2],
            [kept_before(going), Cause::Unfinished],
            "{going:?}"
        );
        let (_, memory) = moment(&game.timeline, &since[0].id);
        assert_eq!(game.timeline.export(&since[1].id).unwrap(), memory);
        game.device.play();
        let finished = |e: &Entry| e.cause == Cause::Saved && e.order > since[0].order;
        assert!(!entries(&game.timeline).iter().any(finished), "{going:?}");
    }
}

#[test]
fn a_part_of_a_save_finished_before_a_reset_or_going_back_is_not_kept_nor_played_from() {
    let _one = one_at_a_time();
    for going in GOINGS {
        for is_left_before in [false, true] {
            // Two parts, with a silence between them where the player goes elsewhere.
            let game = Saving::new("write=5-400\nquiet=10-250");
            until("the silence", || game.memory()[4] == 0x5a);
            if is_left_before {
                game.session.away().unwrap();
                game.session.resume().unwrap();
            }
            game.go(going).unwrap();
            let mut whole = save(2);
            whole[..5].fill(0x5a);
            whole[245..395].fill(0x5a);
            // A reset, or a restart, gives the game what it will find from now on: the whole.
            let played = match going {
                Going::Reset | Going::ToNewest => whole.clone(),
                Going::ToSnapshot => save(2),
                Going::ToSave => save(1),
            };
            assert!(game.memory()[5..] == played[5..], "{going:?}");
            let saves: Vec<_> = game
                .since()
                .iter()
                .filter(|e| e.kind == Kind::Save)
                .map(|e| (e.cause, game.timeline.export(&e.id).unwrap() == whole))
                .collect();
            assert_eq!(saves, [(Cause::Saved, true)], "{going:?}");
            assert!(!game.aside(), "{going:?}");
        }
    }
}

#[test]
fn a_finished_save_the_disk_refuses_before_a_reset_or_going_back_is_said_and_the_game_stays() {
    let _one = one_at_a_time();
    for going in GOINGS {
        for is_asked_again in [false, true] {
            let game = Saving::new("write=held");
            let made = game.memory();
            // A folder in the way of the finished save, and of nothing else.
            let in_the_way = game.device.saves().join("game.sav.part");
            std::fs::create_dir(&in_the_way).unwrap();
            assert!(matches!(game.go(going), Err(Error::Disk(_))), "{going:?}");
            // The moment is kept, and nothing is said to be saved.
            assert_eq!(game.causes(), [kept_before(going)], "{going:?}");
            let (frame, memory) = moment(&game.timeline, &game.since()[0].id);
            assert_eq!(memory, made);
            assert_eq!(game.device.game_save(), save(2), "{going:?}");
            // The game goes on from there, with its save.
            game.device.play();
            let state = game.session.with_player(Player::state).unwrap().data;
            let now = u32::from_le_bytes(state[FRAME].try_into().unwrap());
            assert!(now > frame, "{going:?}");
            assert_eq!(state[MEMORY], made, "{going:?}");
            if is_asked_again {
                std::fs::remove_dir(&in_the_way).unwrap();
                game.go(going).unwrap();
                let since = game.since();
                let kept = kept_before(going);
                assert_eq!(game.causes(), [kept, kept, Cause::Saved], "{going:?}");
                assert_eq!(game.timeline.export(&since[2].id).unwrap(), made);
                continue;
            }
            // Left while the disk still refuses, it is said again and nothing is lost.
            let Saving {
                device,
                session,
                timeline,
                ..
            } = game;
            assert!(matches!(session.leave(), Err(Error::Disk(_))), "{going:?}");
            assert_eq!(left(&timeline).1, made);
            assert_eq!(device.game_save(), save(2), "{going:?}");
            let list = entries(&timeline);
            let last = list.iter().find(|e| e.kind == Kind::Save).unwrap();
            assert_eq!(last.cause, Cause::Unfinished);
            assert_eq!(timeline.export(&last.id).unwrap(), made);
        }
    }
}

#[test]
fn a_going_back_that_fails_after_the_save_leaves_the_player_where_they_were() {
    let _one = one_at_a_time();
    let game = Saving::new("write=held");
    let other = forge(&game.session, |emulator, _| emulator.version = "1.0".into());
    let in_the_way = game.device.saves().join("game.sav.part");
    std::fs::create_dir(&in_the_way).unwrap();
    assert!(game.session.away().is_err());
    let place = left(&game.timeline);
    std::fs::remove_dir(&in_the_way).unwrap();
    assert!(game.session.go_back(&other).is_err());
    assert!(game.causes().contains(&Cause::Saved));
    let Saving {
        session, timeline, ..
    } = game;
    session.leave().unwrap();
    // Said last: the next start is from there, not from the save.
    assert_eq!(entries(&timeline)[0].cause, Cause::Leaving);
    assert!(left(&timeline) == place);
}

#[test]
fn a_disk_that_fills_at_any_step_of_a_reset_or_going_back_loses_no_save() {
    let _one = one_at_a_time();
    for going in GOINGS {
        for room in 0..=5 {
            let game = Saving::new("write=held");
            game.session.pause().unwrap();
            let made = game.memory();
            match room {
                0 => game.slow.full.store(true, Ordering::Release),
                _ => game.slow.until_full.store(room, Ordering::Release),
            }
            let done = game.go(going);
            assert!(room > 0 || done.is_err(), "not without the moment");
            game.session.resume().unwrap();
            game.device.play();
            game.slow.until_full.store(0, Ordering::Release);
            game.slow.full.store(false, Ordering::Release);
            game.session.leave().unwrap();
            let saves: Vec<_> = entries(&game.timeline)
                .into_iter()
                .filter(|e| e.kind == Kind::Save)
                .map(|e| (e.cause, game.timeline.export(&e.id).unwrap()))
                .collect();
            for whole in [save(2), made] {
                assert!(
                    saves.contains(&(Cause::Saved, whole)),
                    "{going:?} with room for {room}"
                );
            }
        }
    }
}

#[test]
fn a_game_that_cannot_be_brought_back_before_a_reset_was_left_at_the_press() {
    let _one = one_at_a_time();
    for going in GOINGS {
        let game = Saving::new("write=held\nload=refuse");
        assert!(matches!(game.go(going), Err(Error::Ended(_))), "{going:?}");
        assert_eq!(
            game.causes(),
            [kept_before(going), Cause::Saved, Cause::Leaving]
        );
        let press = moment(&game.timeline, &game.since()[0].id);
        assert_eq!(left(&game.timeline), press);
        assert_eq!(game.device.game_save(), press.1);
    }
}

/// A disk with no space left for as long as this file is there.
struct TakenBy(PathBuf);

impl Disk for TakenBy {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.0.exists() {
            return Err(io::ErrorKind::StorageFull.into());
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
fn the_state_kept_for_a_kill_gives_way_to_the_moment_kept_on_leaving() {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game("save=512\nwrite=2-3\nscreen=ds");
    let state = device.saves().join("game.sav.unsettled-state");
    let disk = Box::new(TakenBy(state.clone()));
    let timeline = Timeline::open_on(&device.saves(), System::Ds, disk).unwrap();
    let session = device.start(&timeline, None).unwrap();
    until("the state is kept", || state.exists());
    session.leave().unwrap();
    assert_eq!(causes(&timeline), [Cause::Saved, Cause::Leaving]);
}

/// A disk with no room for the note beside the save until something else is written, nor for
/// anything, if it `is_full`, until the state kept for a kill gives way.
struct NoRoomForTheNote {
    is_full: bool,
    state: PathBuf,
    /// A folder in the way of the note, which the game's own disk writes.
    no_note: PathBuf,
}

impl Disk for NoRoomForTheNote {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.state.exists() {
            // Refused, the state gives way right after this. The note then fits too.
            let _ = std::fs::remove_dir(&self.no_note);
            if self.is_full {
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

/// The note is refused once, then the program is killed before the save is finished.
fn is_finished_without_a_first_note(is_full: bool) {
    let _one = one_at_a_time();
    let folder = tempfile::tempdir().unwrap();
    let device = Device::new(folder.path());
    device.game("save=512\nwrite=2-3\nscreen=ds");
    let state = device.saves().join("game.sav.unsettled-state");
    let no_note = device.saves().join("game.sav.unsettled-in.part");
    std::fs::create_dir_all(&no_note).unwrap();
    let disk = Box::new(NoRoomForTheNote {
        is_full,
        state: state.clone(),
        no_note: no_note.clone(),
    });
    let timeline = Timeline::open_on(&device.saves(), System::Ds, disk).unwrap();
    let session = device.start(&timeline, None).unwrap();
    until("the state is kept", || state.exists());
    session.leave().unwrap();
    assert!(!no_note.exists(), "the moment was written after the note");
    let made = device.game_save();
    // As if the program had been killed before the save was finished.
    std::fs::write(device.saves().join("game.sav"), save(1)).unwrap();
    std::fs::write(device.saves().join("game.sav.unsettled"), &made).unwrap();
    let left = timeline.newest_left().unwrap();
    let session = device.start(&timeline, Some(&left)).unwrap();
    until("the save is finished", || device.game_save() == made);
    session.leave().unwrap();
}

#[test]
fn a_save_whose_note_only_fits_once_the_state_gave_way_is_finished_at_the_next_start() {
    is_finished_without_a_first_note(true);
}

#[test]
fn a_save_whose_note_alone_was_refused_once_is_finished_at_the_next_start() {
    is_finished_without_a_first_note(false);
}
