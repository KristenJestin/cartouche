//! The timeline with a game running: the fake core of `cartouche-emu`, at its real speed.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::{MutexGuard, Weak};

use cartouche_emu::{Disk, RealDisk, System};

use super::*;
use crate::{Kind, Listed, MadeBy};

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

/// The frame and the save memory of a snapshot of the fake core.
fn moment(timeline: &Timeline, id: &EntryId) -> (u32, Vec<u8>) {
    match timeline.content(id).unwrap() {
        Content::Snapshot(state) => {
            let (frame, memory) = state.data.split_at(4);
            (
                u32::from_le_bytes(frame.try_into().unwrap()),
                memory.to_vec(),
            )
        }
        Content::Save(_) => panic!("not a snapshot"),
    }
}

/// Adds a snapshot of the running game with another content.
fn forge(session: &Session, change: impl FnOnce(&mut Emulator, &mut State)) -> EntryId {
    let mut emulator = session.emulator.clone();
    let mut state = session.with_player(Player::state).unwrap();
    change(&mut emulator, &mut state);
    let new = New::snapshot(Cause::Asked, &emulator, &state);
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
        state.data[..4].copy_from_slice(&99_990u32.to_le_bytes());
        state.data[4..].fill(1);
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
    assert!(device.log().ends_with(&format!("back to frame {frame}\n")));
    session.leave().unwrap();
    // The save that was replaced is still in the list.
    let mut saves = entries(&timeline)
        .into_iter()
        .filter(|e| e.kind == Kind::Save);
    assert!(saves.any(|e| timeline.export(&e.id).unwrap() == save(2)));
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
