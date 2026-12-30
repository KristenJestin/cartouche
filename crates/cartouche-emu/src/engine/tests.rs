//! The scenarios of the game, played by the fake core (`tests/fake-core`) at a made-up time: no
//! test waits.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};

use super::*;
use crate::game::tests::zip_of;
use crate::libretro::library_name;
use crate::save::{PREVIOUS, UNSETTLED};
use crate::{Buttons, System};

#[derive(Debug)]
pub(super) enum Event {
    Frame(Vec<Picture>),
    Sound(usize, f64),
    Saved(Vec<u8>),
    Kept(PathBuf),
    SaveFailed,
}

pub(super) struct Events(mpsc::Sender<Event>);

impl Events {
    pub fn nowhere() -> Events {
        Events(mpsc::channel().0)
    }
}

impl Output for Events {
    fn frame(&mut self, screens: Vec<Picture>) {
        let _ = self.0.send(Event::Frame(screens));
    }
    fn sound(&mut self, samples: &[i16], rate: f64) {
        let _ = self.0.send(Event::Sound(samples.len(), rate));
    }
    fn saved(&mut self, save: &[u8]) {
        let _ = self.0.send(Event::Saved(save.to_vec()));
    }
    fn kept(&mut self, path: &Path) {
        let _ = self.0.send(Event::Kept(path.to_owned()));
    }
    fn save_failed(&mut self, _: &io::Error) {
        let _ = self.0.send(Event::SaveFailed);
    }
}

/// There is one core at a time in the program, and `cargo test` runs the tests on several threads.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A device: its cores, its games, its saves, and what time it is there.
pub(super) struct Device {
    folder: tempfile::TempDir,
    pub now: Instant,
    pub events: Vec<Event>,
    _one: MutexGuard<'static, ()>,
}

impl Device {
    pub fn new() -> Device {
        let one = one_at_a_time();
        let folder = tempfile::tempdir().unwrap();
        // Cargo leaves the fake core beside the program of the tests.
        let tests = std::env::current_exe().unwrap();
        let fake = tests.with_file_name(format!(
            "{}cartouche_fake_core{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        ));
        for system in [System::Gba, System::Ds] {
            std::fs::copy(&fake, folder.path().join(library_name(system)))
                .unwrap_or_else(|e| panic!("{}: {e}", fake.display()));
        }
        Device {
            folder,
            now: Instant::now(),
            events: Vec::new(),
            _one: one,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn game(&self, name: &str, script: &str) -> Setup {
        std::fs::write(self.path(name), script).unwrap();
        self.setup(name)
    }

    pub fn setup(&self, name: &str) -> Setup {
        Setup {
            game: self.path(name),
            save: self.path("saves/game.sav"),
            cores: self.folder.path().to_owned(),
            folder: self.path("emulators"),
        }
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.path(name)).ok()
    }

    pub fn save(&self) -> Option<Vec<u8>> {
        self.read("saves/game.sav")
    }

    fn unsettled(&self) -> Option<Vec<u8>> {
        self.read(&format!("saves/game.sav{UNSETTLED}"))
    }

    fn previous(&self) -> Option<Vec<u8>> {
        self.read(&format!("saves/game.sav{PREVIOUS}"))
    }

    /// The names of all there is beside the save.
    fn files(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.path("saves")).unwrap();
        let mut names: Vec<_> = files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Ends the game without a word: nothing it does on its way out reaches the disk.
    fn kill(&mut self, mut game: Running) {
        game.engine.keeper.wait_for_the_disk();
        self.events.extend(game.events.try_iter());
        let there: Vec<_> = self
            .files()
            .into_iter()
            .map(|name| self.path("saves").join(name))
            .map(|path| (std::fs::read(&path).unwrap(), path))
            .collect();
        drop(game);
        std::fs::remove_dir_all(self.path("saves")).unwrap();
        std::fs::create_dir(self.path("saves")).unwrap();
        for (bytes, path) in there {
            std::fs::write(path, bytes).unwrap();
        }
    }

    /// What was put aside, in order.
    fn kept(&self) -> Vec<Vec<u8>> {
        (1..)
            .map_while(|n| self.read(&format!("saves/game.sav.kept-{n}")))
            .collect()
    }

    fn has_save(&self, save: &[u8]) {
        std::fs::create_dir_all(self.path("saves")).unwrap();
        std::fs::write(self.path("saves/game.sav"), save).unwrap();
    }

    fn log(&self) -> String {
        String::from_utf8(self.read("emulators/files/log.txt").unwrap()).unwrap()
    }

    pub fn start(&self, setup: Setup) -> Running {
        let (send, events) = mpsc::channel();
        Running {
            engine: Engine::load(setup, Events(send)).unwrap(),
            events,
        }
    }

    /// Plays `frames` frames on time, as the game's thread does.
    pub fn play(&mut self, game: &mut Running, frames: u32) {
        self.play_with(game, frames, Input::default());
    }

    fn play_with(&mut self, game: &mut Running, frames: u32, input: Input) {
        let mut left = frames;
        while left > 0 {
            match game.engine.step(self.now, None, || input) {
                Some(wait) => self.now += wait,
                None => left -= 1,
            }
        }
        self.events.extend(game.events.try_iter());
    }

    fn saved(&self) -> Vec<&[u8]> {
        let saved = |event: &'_ _| matches!(event, Event::Saved(_));
        let events = self.events.iter().filter(|e| saved(e));
        events
            .map(|event| match event {
                Event::Saved(save) => &save[..],
                _ => unreachable!(),
            })
            .collect()
    }
}

pub(super) struct Running {
    pub engine: Engine<Events>,
    events: mpsc::Receiver<Event>,
}

/// How many frames a DS game writes nothing for before its save is finished, and a few more.
const SILENCE: u32 = 310;

/// The save the fake writes, `written` bytes into it.
fn half_written(size: usize, written: usize) -> Vec<u8> {
    let mut save = vec![0xff; size];
    save[..written].fill(0x5a);
    save
}

#[test]
fn a_ds_save_still_being_written_is_not_stored() {
    let mut device = Device::new();
    // The game writes for five seconds, a byte per frame.
    let setup = device.game("a.nds", "save=300\nwrite=60-360\nscreen=ds");
    let mut game = device.start(setup);
    for _ in 0..41 {
        device.play(&mut game, 10);
        assert_eq!(device.save(), None);
        assert_eq!(device.unsettled(), None);
    }
    // Quiet for a second: it may not be whole, and is not lost either.
    device.play(&mut game, 12);
    assert_eq!(device.save(), None);
    assert_eq!(device.unsettled(), Some(half_written(300, 300)));
    // For five: it is whole.
    device.play(&mut game, 240);
    assert_eq!(device.save(), Some(half_written(300, 300)));
    assert_eq!(device.saved(), [half_written(300, 300)]);
    // And it is written once.
    device.play(&mut game, 300);
    assert_eq!(device.saved().len(), 1);
    assert_eq!(device.previous(), None);
}

#[test]
fn a_ds_game_stopped_while_it_saves_keeps_the_finished_save() {
    let mut device = Device::new();
    let whole = vec![1; 300];
    device.has_save(&whole);
    let setup = device.game("a.nds", "save=300\nwrite=0-300\nscreen=ds");

    let mut game = device.start(setup.clone());
    device.play(&mut game, 100);
    // The player leaves, and the system kills the program.
    game.engine.flush(device.now).unwrap();
    drop(game);
    let mut caught = whole.clone();
    caught[..100].fill(0x5a);
    assert_eq!(device.save().as_ref(), Some(&whole));
    assert_eq!(device.unsettled().as_ref(), Some(&caught));
    assert!(device.saved().is_empty());

    // Next time the game finds what it wrote last, and the finished save is only replaced by
    // another finished one.
    let mut game = device.start(setup);
    assert_eq!(game.engine.core.save_memory().unwrap(), caught);
    device.play(&mut game, 300 + SILENCE);
    assert_eq!(device.save(), Some(vec![0x5a; 300]));
    assert_eq!(device.previous(), Some(whole));
    assert_eq!(device.unsettled(), None);
}

#[test]
fn a_save_is_found_again_by_the_game() {
    let mut device = Device::new();
    let setup = device.game("a.gba", "save=8\nwrite=0-8");
    let mut game = device.start(setup.clone());
    device.play(&mut game, 100);
    drop(game);
    let mut game = device.start(setup);
    assert_eq!(game.engine.core.save_memory().unwrap(), [0x5a; 8]);
}

#[test]
fn a_save_that_cannot_be_written_is_said_and_tried_again() {
    let mut device = Device::new();
    let setup = device.game("a.gba", "save=8\nwrite=0-8");
    let mut game = device.start(setup);
    // A folder in the way of the file that is written first.
    let in_the_way = device.path("saves/game.sav.part");
    std::fs::create_dir(&in_the_way).unwrap();
    device.play(&mut game, 100);
    let failed = |event: &Event| matches!(event, Event::SaveFailed);
    assert!(device.events.iter().any(failed));
    assert!(device.saved().is_empty());

    std::fs::remove_dir(&in_the_way).unwrap();
    device.play(&mut game, 70);
    assert_eq!(device.save(), Some(vec![0x5a; 8]));
}

#[test]
fn the_ds_always_gets_the_built_in_system_files() {
    let device = Device::new();
    let asked = "ask=melonds_sysfile_mode,melonds_boot_mode,melonds_render_mode,\
                 melonds_threaded_renderer,melonds_console_mode,something_else";
    device.start(device.game("a.nds", asked));
    let log = device.log();
    for line in [
        "system folder holds 0",
        "option melonds_sysfile_mode=builtin",
        "option melonds_boot_mode=direct",
        "option melonds_render_mode=software",
        "option melonds_threaded_renderer=enabled",
        "option melonds_console_mode=ds",
        "option something_else=(none)",
    ] {
        assert!(log.lines().any(|l| l == line), "{line}\n{log}");
    }
}

#[test]
fn the_ds_is_given_no_network() {
    let device = Device::new();
    device.start(device.game("a.nds", "ask=melonds_network_mode"));
    let log = device.log();
    let line = "option melonds_network_mode=disabled";
    assert!(log.lines().any(|l| l == line), "{log}");
}

#[test]
fn a_state_brings_the_game_back() {
    let mut device = Device::new();
    let setup = device.game("a.gba", "save=8\nwrite=20-28");
    let mut game = device.start(setup);
    device.play(&mut game, 10);
    let state = game.engine.state().unwrap();
    assert_eq!((&*state.core, &*state.version), ("Fake core", "2.0"));
    device.play(&mut game, 100);
    let newest = device.save().unwrap();

    game.engine.load_state(&state, device.now).unwrap();
    assert!(device.log().ends_with("back to frame 10\n"));
    // The save memory went back too, and the save on the disk did not move.
    assert_eq!(game.engine.core.save_memory().unwrap(), [0xff; 8]);
    assert_eq!(device.save(), Some(newest));
}

#[test]
fn a_state_of_another_core_version_is_refused_with_its_reason() {
    let mut device = Device::new();
    let setup = device.game("a.gba", "save=8");
    let mut game = device.start(setup);
    device.play(&mut game, 10);
    let state = game.engine.state().unwrap();
    let older = State {
        version: "1.9".into(),
        ..state.clone()
    };
    let refused = game.engine.load_state(&older, device.now).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "this state was made by Fake core 1.9 and cannot be loaded by Fake core 2.0"
    );
    assert!(!device.log().contains("back to frame"));

    let other = State {
        game: "another".into(),
        ..state.clone()
    };
    let refused = game.engine.load_state(&other, device.now);
    assert!(matches!(refused, Err(Error::OtherGame)));
    assert!(!device.log().contains("back to frame"));

    let cut = State {
        data: state.data[..5].to_vec(),
        ..state
    };
    let refused = game.engine.load_state(&cut, device.now);
    assert!(matches!(refused, Err(Error::State)));
}

#[test]
fn a_zip_with_a_game_inside_starts_it() {
    let mut device = Device::new();
    zip_of(&device.path("a.zip"), &[("Game.nds", b"screen=ds")]);
    let mut game = device.start(device.setup("a.zip"));
    device.play(&mut game, 1);
    assert!(device.log().starts_with("load Game.nds\n"));
    assert!(matches!(&device.events[0], Event::Frame(screens) if screens.len() == 2));
}

#[test]
fn the_ds_gives_two_screens_and_the_gba_one() {
    let mut device = Device::new();
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let of = |width, height, rgba: Vec<u8>| Picture {
        width,
        height,
        rgba,
    };
    for (name, format, expected) in [
        (
            "a.nds",
            "8888",
            vec![
                of(256, 192, red.repeat(256 * 192)),
                of(256, 192, blue.repeat(256 * 192)),
            ],
        ),
        (
            "a.gba",
            "565",
            vec![of(
                240,
                160,
                [red.repeat(240 * 80), blue.repeat(240 * 80)].concat(),
            )],
        ),
    ] {
        let screen = &name[2..].replace("nds", "ds");
        let setup = device.game(name, &format!("screen={screen}\nformat={format}"));
        let mut game = device.start(setup);
        device.events.clear();
        device.play(&mut game, 1);
        let Event::Frame(screens) = &device.events[0] else {
            panic!("no picture: {:?}", device.events);
        };
        assert!(*screens == expected, "{name}");
    }
}

#[test]
fn a_late_frame_is_computed_with_its_sound_but_not_drawn() {
    let mut device = Device::new();
    let setup = device.game("a.gba", "screen=gba");
    let mut game = device.start(setup);
    device.play(&mut game, 2);
    device.now += Duration::from_millis(60);
    device.events.clear();
    device.play(&mut game, 2);
    let [Event::Sound(..), Event::Frame(_), Event::Sound(1000, rate)] = &device.events[..] else {
        panic!("{:?}", device.events);
    };
    assert_eq!(*rate, 30_000.0);
    assert!(device.log().ends_with("frame 2 not drawn\n"));
}

#[test]
fn the_buttons_and_the_stylus_reach_the_game() {
    let mut device = Device::new();
    let setup = device.game("a.nds", "screen=ds");
    let mut game = device.start(setup);
    let input = Input {
        buttons: Buttons::A | Buttons::START,
        stylus: Some((128, 0)),
    };
    device.play_with(&mut game, 1, input);
    device.play(&mut game, 1);
    let log = device.log();
    assert!(log.contains("input 264 pointer 127 85 1\n"), "{log}");
    assert!(log.ends_with("input 0 pointer 0 0 0\n"), "{log}");
}

#[test]
fn a_reset_restarts_the_game_and_keeps_its_save() {
    let mut device = Device::new();
    let setup = device.game("a.nds", "save=8\nwrite=0-4\nscreen=ds");
    let mut game = device.start(setup);
    device.play(&mut game, 4);
    game.engine.reset(device.now).unwrap();
    assert!(device.log().ends_with("reset\n"));
    assert_eq!(device.unsettled(), Some(half_written(8, 4)));
}

#[test]
fn a_reset_never_turns_a_half_written_save_into_a_finished_one() {
    let mut device = Device::new();
    let whole = vec![1; 300];
    device.has_save(&whole);
    let setup = device.game("a.nds", "save=300\nwrite=200-500\nscreen=ds");
    let mut game = device.start(setup);
    device.play(&mut game, 300);
    game.engine.reset(device.now).unwrap();
    device.play(&mut game, 190);
    assert_eq!(device.save().as_ref(), Some(&whole));
    assert!(device.saved().is_empty());

    // The game then saves again, over the half: finished at last. What was there is put aside,
    // since the memory it comes from was never whole. So was the half: it could have been whole.
    device.play(&mut game, 310 + SILENCE);
    assert_eq!(device.save(), Some(vec![0x5a; 300]));
    let mut half = whole.clone();
    half[..100].fill(0x5a);
    assert_eq!(device.kept(), [half, whole]);
}

#[test]
fn a_state_without_the_save_never_turns_a_half_written_save_into_a_finished_one() {
    let mut device = Device::new();
    let whole = vec![1; 300];
    device.has_save(&whole);
    let script = "save=300\nwrite=200-500\nstate=without-save";
    let setup = device.game("a.gba", script);
    let mut game = device.start(setup);
    device.play(&mut game, 10);
    let state = game.engine.state().unwrap();
    device.play(&mut game, 290);
    game.engine.load_state(&state, device.now).unwrap();
    device.play(&mut game, 120);
    assert_eq!(device.save(), Some(whole));
    assert!(device.saved().is_empty());
}

#[test]
fn a_restart_never_turns_a_half_written_save_into_a_finished_one() {
    let mut device = Device::new();
    device.has_save(&[1; 300]);
    let setup = device.game("a.nds", "save=300\nwrite=0-300\nscreen=ds");
    let mut game = device.start(setup);
    device.play(&mut game, 100);
    game.engine.flush(device.now).unwrap();
    drop(game);

    let idle = device.game("a.nds", "save=300\nscreen=ds");
    let mut game = device.start(idle);
    device.play(&mut game, 200 + SILENCE);
    assert_eq!(device.save(), Some(vec![1; 300]));
    assert!(device.saved().is_empty());
}

#[test]
fn a_kill_in_the_middle_of_a_save_never_costs_the_good_one() {
    let mut device = Device::new();
    device.has_save(&[1; 300]);
    let setup = device.game("a.nds", "save=300\nwrite=0-300\nscreen=ds");
    let mut game = device.start(setup.clone());
    device.play(&mut game, 100);
    game.engine.flush(device.now).unwrap();
    drop(game);

    // The game finds it corrupt, starts anew, and finishes three saves.
    device.events.clear();
    let mut game = device.start(setup.clone());
    assert_eq!(device.kept(), [[1; 300]]);
    device.play(&mut game, 1);
    let path = device.path("saves/game.sav.kept-1");
    assert!(matches!(&device.events[0], Event::Kept(p) if *p == path));
    for fill in 2..5 {
        game.engine.core.save_memory().unwrap()[10..].fill(fill);
        device.play(&mut game, 300 + SILENCE);
    }
    assert_eq!(device.saved().len(), 3);
    assert_eq!(device.kept(), [[1; 300]]);

    // A second accident does not overwrite the first.
    let second = device.save().unwrap();
    game.engine.core.save_memory().unwrap()[0] = 9;
    game.engine.flush(device.now).unwrap();
    drop(game);
    let game = device.start(setup.clone());
    assert_eq!(device.kept(), [vec![1; 300], second.clone()]);
    // Nor is the same save put aside each time the game starts.
    drop(game);
    device.start(setup);
    assert_eq!(device.kept(), [vec![1; 300], second]);
}

#[test]
fn loading_a_state_keeps_a_save_that_was_not_finished_yet() {
    let mut device = Device::new();
    let setup = device.game("a.nds", "save=8\nwrite=20-28\nscreen=ds");
    let mut game = device.start(setup);
    device.play(&mut game, 10);
    let state = game.engine.state().unwrap();
    // The save is whole, but not for a second yet.
    device.play(&mut game, 30);
    game.engine.load_state(&state, device.now).unwrap();
    assert_eq!(device.kept(), [[0x5a; 8]]);
    assert_eq!(game.engine.core.save_memory().unwrap(), [0xff; 8]);
}

#[test]
fn a_reset_keeps_a_save_that_was_not_finished_yet() {
    let mut device = Device::new();
    let setup = device.game("a.nds", "save=8\nscreen=ds");
    let mut game = device.start(setup);
    game.engine.core.save_memory().unwrap().fill(1);
    device.play(&mut game, 30);
    game.engine.reset(device.now).unwrap();
    game.engine.core.save_memory().unwrap().fill(2);
    device.play(&mut game, SILENCE);
    assert_eq!(device.save(), Some(vec![2; 8]));
    assert_eq!(device.kept(), [[1; 8]]);
}

#[test]
fn a_state_refused_halfway_leaves_no_trace_in_the_save() {
    let mut device = Device::new();
    device.has_save(&[1; 8]);
    let setup = device.game("a.nds", "save=8\nscreen=ds");
    let mut game = device.start(setup);
    let mut state = game.engine.state().unwrap();
    state.data.pop();
    let refused = game.engine.load_state(&state, device.now);
    assert!(matches!(refused, Err(Error::State)));
    assert_eq!(game.engine.core.save_memory().unwrap(), [1; 8]);
    device.play(&mut game, SILENCE);
    drop(game);
    assert_eq!(device.save(), Some(vec![1; 8]));
    assert_eq!(device.unsettled(), None);
}

#[test]
fn a_game_that_does_not_start_leaves_its_save_as_it_was() {
    let device = Device::new();
    device.has_save(&[1; 8]);
    let begin = |script: &str, beginning| {
        let setup = device.game("a.nds", script);
        Engine::load_from(setup, beginning, Events::nowhere())
    };
    let path = device.path("saves/game.sav");
    let replace = || {
        let path = path.clone();
        Beginning::Save(Box::new(move || {
            crate::replace_save(&mut crate::RealDisk, &path, &[2; 8])
        }))
    };
    // One the emulator refuses, and one that has nowhere to put a save.
    for script in ["refuse", "screen=ds"] {
        assert!(begin(script, replace()).is_err());
        assert_eq!(device.save(), Some(vec![1; 8]), "{script}");
    }
    let mut game = begin("save=8\nscreen=ds", replace()).unwrap();
    assert_eq!(game.core.save_memory().unwrap(), [2; 8]);
    let mut state = game.state().unwrap();
    drop(game);
    state.data.pop();
    let refused = begin("save=8\nscreen=ds", Beginning::Snapshot(state));
    assert!(matches!(refused.err(), Some(Error::State)));
    assert_eq!(device.save(), Some(vec![2; 8]));
    assert_eq!(device.unsettled(), None);
}

#[test]
fn saves_made_after_going_back_leave_the_newer_one() {
    let mut device = Device::new();
    let setup = device.game("a.nds", "save=8\nscreen=ds");
    let mut game = device.start(setup);
    let state = game.engine.state().unwrap();
    game.engine.core.save_memory().unwrap().fill(1);
    device.play(&mut game, SILENCE);
    game.engine.load_state(&state, device.now).unwrap();
    for fill in 2..5 {
        game.engine.core.save_memory().unwrap().fill(fill);
        device.play(&mut game, SILENCE);
    }
    assert_eq!(device.save(), Some(vec![4; 8]));
    assert_eq!(device.kept(), [[1; 8]]);
}

#[test]
fn a_picture_with_impossible_rows_is_dropped() {
    let mut device = Device::new();
    let setup = device.game("a.gba", "save=8\nwrite=0-8\npitch=100");
    let mut game = device.start(setup);
    device.play(&mut game, 100);
    assert!(!device.events.iter().any(|e| matches!(e, Event::Frame(_))));
    assert_eq!(device.saved().len(), 1);
}

#[test]
fn a_game_unloads_and_another_one_loads() {
    let mut device = Device::new();
    let first = device.game("a.gba", "save=8\nwrite=0-8");
    let mut second = device.game("b.nds", "screen=ds");
    second.save.set_file_name("second.sav");
    let mut game = device.start(first.clone());
    device.play(&mut game, 3);

    let (send, _events) = mpsc::channel();
    let refused = Engine::load(second.clone(), Events(send));
    assert!(matches!(refused.err(), Some(Error::AlreadyPlaying)));
    device.play(&mut game, 3);

    drop(game);
    assert!(device.log().ends_with("unload\ndeinit\n"));
    for setup in [second, first] {
        let mut game = device.start(setup);
        device.play(&mut game, 3);
    }
}

#[test]
fn a_game_that_does_not_load_leaves_room_for_another() {
    let device = Device::new();
    let load = |setup| Engine::load(setup, Events(mpsc::channel().0)).err();

    let refused = load(device.game("a.gba", "refuse"));
    assert!(matches!(refused, Some(Error::Refused)));

    let mut no_core = device.game("b.gba", "");
    no_core.cores = Path::new("nowhere").to_owned();
    assert!(matches!(load(no_core), Some(Error::Core(_))));

    std::fs::create_dir_all(device.path("saves/game.sav")).unwrap();
    let unreadable = load(device.game("c.gba", "save=8"));
    assert!(matches!(unreadable, Some(Error::Save(_))));
    std::fs::remove_dir(device.path("saves/game.sav")).unwrap();

    device.start(device.game("d.gba", ""));
}

/// Leaves the game as a session does: paused, its state taken, its save finished, stopped.
fn leave(device: &mut Device, mut game: Running, may_go_on: fn() -> bool) -> State {
    game.engine.flush(device.now).unwrap();
    let state = game.engine.state().unwrap();
    let caught = device.unsettled();
    game.engine.finish_save(device.now, may_go_on).unwrap();
    // It goes away with a finished save, or stays the one of the state.
    let after = device.unsettled();
    assert!(after.is_none() || after == caught);
    device.events.extend(game.events.try_iter());
    drop(game);
    state
}

/// All the time a save needs, and none.
pub(super) const LONG: fn() -> bool = || true;
const NONE: fn() -> bool = || false;

fn start_from(setup: Setup, state: &State) -> Running {
    let (send, events) = mpsc::channel();
    let engine = Engine::load_from(setup, Beginning::Snapshot(state.clone()), Events(send));
    Running {
        engine: engine.unwrap(),
        events,
    }
}

#[test]
fn a_save_finished_just_before_leaving_is_written_as_finished() {
    let mut device = Device::new();
    device.has_save(&[1; 8]);
    let setup = device.game("a.nds", "save=8\nwrite=10-18\nscreen=ds");
    let mut game = device.start(setup.clone());
    let held = Input {
        buttons: Buttons::A,
        stylus: Some((3, 4)),
    };
    device.play_with(&mut game, 20, held);
    device.events.clear();
    game.engine.flush(device.now).unwrap();
    assert_eq!(device.unsettled(), Some(vec![0x5a; 8]));
    let left = game.engine.state().unwrap();
    game.engine.finish_save(device.now, LONG).unwrap();
    assert_eq!(device.save(), Some(vec![0x5a; 8]));
    assert_eq!(device.previous(), Some(vec![1; 8]));
    assert_eq!(device.unsettled(), None);
    // It says so, and is neither seen nor heard, and nothing is held meanwhile.
    device.events.extend(game.events.try_iter());
    let [Event::Saved(save)] = &device.events[..] else {
        panic!("{:?}", device.events);
    };
    assert_eq!(*save, [0x5a; 8]);
    let log = device.log();
    let (_, after) = log.split_once("input 256").unwrap();
    assert!(
        after.contains("input 0 pointer 0 0 0\nframe 20 not drawn\n"),
        "{after}"
    );
    // The silence had begun two frames before.
    assert!(
        log.contains("frame 317 not drawn") && !log.contains("frame 320 "),
        "{log}"
    );
    // The game is where the player left it.
    assert!(game.engine.state().unwrap() == left);
    device.events.clear();
    device.play(&mut game, SILENCE);
    assert!(device.saved().is_empty(), "the same save twice");
    assert_eq!(device.unsettled(), None);
}

#[test]
fn leaving_runs_nothing_when_no_save_is_pending() {
    let mut device = Device::new();
    device.has_save(&[1; 8]);
    let setup = device.game("a.nds", "save=8\nwrite=0-8\nscreen=ds");
    let mut game = device.start(setup);
    device.play(&mut game, 8 + SILENCE);
    leave(&mut device, game, LONG);
    assert!(!device.log().contains("not drawn"));
    assert!(!device.log().contains("back to"));
}

#[test]
fn a_save_left_in_the_middle_is_finished_and_the_game_goes_on_from_there() {
    let mut device = Device::new();
    let whole = vec![1; 300];
    device.has_save(&whole);
    let setup = device.game("a.nds", "save=300\nwrite=0-300\nscreen=ds");
    let mut game = device.start(setup.clone());
    device.play(&mut game, 100);
    let state = leave(&mut device, game, LONG);
    assert_eq!(device.save(), Some(vec![0x5a; 300]));
    assert_eq!(device.previous(), Some(whole));
    assert_eq!(device.unsettled(), None);

    // There the game was in the middle of it, and it still is.
    let mut game = start_from(setup, &state);
    let mut half = vec![1; 300];
    half[..100].fill(0x5a);
    assert_eq!(game.engine.core.save_memory().unwrap(), half);
    device.events.clear();
    device.play(&mut game, 200 + SILENCE);
    drop(game);
    assert_eq!(device.save(), Some(vec![0x5a; 300]));
    assert_eq!(device.unsettled(), None);
    assert!(device.saved().is_empty());
}

#[test]
fn a_save_that_never_stops_being_written_is_left_unfinished() {
    for name in ["a.nds", "a.gba"] {
        let mut device = Device::new();
        let whole = vec![1; 4000];
        device.has_save(&whole);
        let setup = device.game(name, "save=4000\nwrite=0-100000");
        let mut game = device.start(setup);
        device.play(&mut game, 100);
        // Paused for long: a GBA game's memory would be due for a copy.
        device.now += Duration::from_secs(60);
        leave(&mut device, game, LONG);
        let mut caught = whole.clone();
        caught[..100].fill(0x5a);
        assert_eq!(device.save(), Some(whole), "{name}");
        assert!(device.unsettled() == Some(caught), "{name}");
        assert!(device.saved().is_empty());
        // Thirty seconds of the game, and not one more.
        let log = device.log();
        assert!(
            log.contains("frame 1898 ") && !log.contains("frame 1902 "),
            "{log}"
        );
    }
}

#[test]
fn a_save_the_wait_was_too_short_for_is_finished_from_the_snapshot_of_leaving() {
    let mut device = Device::new();
    let whole = vec![1; 8];
    device.has_save(&whole);
    let setup = device.game("a.nds", "save=8\nwrite=10-18\nscreen=ds");
    let mut game = device.start(setup.clone());
    device.play(&mut game, 5);
    let before = game.engine.state().unwrap();
    device.play(&mut game, 25);
    let left = leave(&mut device, game, NONE);
    assert_eq!(device.unsettled(), Some(vec![0x5a; 8]));

    // From the save alone nothing says that it is whole, nor from a state made there. The game
    // writes the same bytes over it: nothing changes.
    let mut game = device.start(setup.clone());
    device.play(&mut game, 100 + SILENCE);
    let cold = leave(&mut device, game, LONG);
    let other = {
        // Of the same game, with the very same save, but not where it was being written.
        let mut data = left.data.clone();
        // Where a state of the fake says which frame it is.
        data[32..36].copy_from_slice(&100_u32.to_le_bytes());
        State {
            data,
            ..left.clone()
        }
    };
    for state in [&cold, &other] {
        let mut game = start_from(setup.clone(), state);
        device.play(&mut game, 100 + SILENCE);
        leave(&mut device, game, LONG);
    }
    assert_eq!(device.save().as_ref(), Some(&whole));
    assert!(device.saved().is_empty());

    // Where the game was at it, a silence says it.
    let mut game = start_from(setup.clone(), &left);
    device.play(&mut game, 290);
    assert!(device.saved().is_empty());
    device.play(&mut game, 20);
    assert_eq!(device.saved(), [[0x5a; 8]]);
    assert_eq!(device.save(), Some(vec![0x5a; 8]));
    assert_eq!(device.unsettled(), None);
    drop(game);

    // That state no longer says anything of another save.
    std::fs::write(device.path("saves/game.sav.unsettled"), [7; 8]).unwrap();
    device.events.clear();
    for state in [&left, &before] {
        let mut game = start_from(setup.clone(), state);
        device.play(&mut game, 1);
        assert!(!game.engine.keeper.is_pending());
    }
}

#[test]
fn a_finished_save_that_cannot_be_written_on_leaving_stays_as_it_was_left() {
    let mut device = Device::new();
    device.has_save(&[1; 8]);
    let setup = device.game("a.nds", "save=8\nwrite=0-8\nscreen=ds");
    let mut game = device.start(setup.clone());
    device.play(&mut game, 20);
    game.engine.flush(device.now).unwrap();
    let left = game.engine.state().unwrap();
    // A folder in the way of the file the finished save is written in.
    let in_the_way = device.path("saves/game.sav.part");
    std::fs::create_dir(&in_the_way).unwrap();
    let refused = game.engine.finish_save(device.now, LONG);
    assert!(matches!(refused, Err(Error::Save(_))));
    assert!(game.engine.state().unwrap() == left);
    assert_eq!(device.save(), Some(vec![1; 8]));
    assert_eq!(device.unsettled(), Some(vec![0x5a; 8]));
    std::fs::remove_dir(&in_the_way).unwrap();
    game.engine.finish_save(device.now, LONG).unwrap();
    assert_eq!(device.save(), Some(vec![0x5a; 8]));
}

#[test]
fn a_half_is_never_finished_by_running_the_same_frames_again_and_again() {
    let mut device = Device::new();
    let whole = vec![1; 300];
    device.has_save(&whole);
    // The game stops writing for less than five seconds, then goes on.
    let setup = device.game("a.nds", "save=300\nwrite=0-430\nquiet=20-300\nscreen=ds");
    let mut game = device.start(setup);
    device.play(&mut game, 21);
    let left = game.engine.state().unwrap();
    // Each time it is cut before the game goes on writing.
    for _ in 0..10 {
        device.now += Duration::from_secs(2);
        let mut frames = 40;
        let cut = || {
            frames -= 1;
            frames >= 0
        };
        assert!(game.engine.finish_save(device.now, cut).unwrap());
        assert_eq!(device.save().as_ref(), Some(&whole));
        assert!(device.unsettled().is_some());
        assert!(game.engine.state().unwrap() == left);
    }
    device.now += Duration::from_secs(2);
    assert!(game.engine.finish_save(device.now, LONG).unwrap());
    let mut made = whole;
    made[..130].fill(0x5b);
    assert_eq!(device.save(), Some(made));
    assert_eq!(device.unsettled(), None);
    assert!(!game.engine.finish_save(device.now, LONG).unwrap(), "again");
}

#[test]
fn a_part_whose_whole_was_finished_is_not_put_aside_nor_reset_with() {
    for goes_back in [false, true] {
        let mut device = Device::new();
        device.has_save(&[1; 300]);
        // Two parts, with a silence between them.
        let script = "save=300\nwrite=0-200\nquiet=10-150\nscreen=ds";
        let setup = device.game("a.nds", script);
        let mut game = device.start(setup);
        let before = game.engine.state().unwrap();
        device.play(&mut game, 20);
        let part = game.engine.core.save_memory().unwrap().to_vec();
        game.engine.flush(device.now).unwrap();
        assert!(game.engine.finish_save(device.now, LONG).unwrap());
        let whole = device.save().unwrap();
        assert_ne!(part, whole);
        // The core would go on with the part it has.
        assert!(!game.engine.reset(device.now).unwrap());
        assert!(!device.log().contains("reset"));
        let mut kept = Vec::new();
        if goes_back {
            game.engine.load_state(&before, device.now).unwrap();
            assert!(device.kept().is_empty());
            // The save of that time is no part of anything.
            assert!(game.engine.reset(device.now).unwrap());
            kept.push(vec![1; 300]);
        }
        assert_eq!(device.save(), Some(whole));

        // What the game writes from there is of its own.
        game.engine.core.save_memory().unwrap().fill(7);
        device.play(&mut game, 1);
        let changed = game.engine.core.save_memory().unwrap().to_vec();
        assert!(game.engine.reset(device.now).unwrap());
        kept.push(changed);
        assert_eq!(device.kept(), kept, "went back: {goes_back}");
    }
}

/// One save, in four parts with the silences of a real game between them: 1.1, 3.3 and 2.2 seconds.
const FOUR_PARTS: &str = "save=600\nwrite=60-496\n\
                          quiet=70-136\nquiet=146-344\nquiet=354-486";
/// In the middle of each silence, once the memory was copied.
const SILENCES: [u32; 3] = [133, 300, 450];

/// The save after the first `parts` of them, over one filled with 1.
fn parts(parts: usize) -> Vec<u8> {
    let mut save = vec![1; 600];
    for part in [0..10, 76..86, 284..294, 426..436].into_iter().take(parts) {
        save[part].fill(0x5a);
    }
    save
}

#[test]
fn a_save_written_in_four_parts_is_one_save() {
    let mut device = Device::new();
    device.has_save(&parts(0));
    let mut game = device.start(device.game("a.nds", FOUR_PARTS));
    device.play(&mut game, 1200);
    assert_eq!(device.saved(), [parts(4)]);
    assert_eq!(device.save(), Some(parts(4)));
    assert_eq!(device.previous(), Some(parts(0)));
    assert_eq!(device.files(), ["game.sav", "game.sav.previous"]);
}

#[test]
fn a_game_left_in_a_silence_finishes_the_whole_save_or_none() {
    for (n, silence) in SILENCES.into_iter().enumerate() {
        // The time there is to finish it: enough, or none.
        for may_go_on in [LONG, NONE] {
            let mut device = Device::new();
            device.has_save(&parts(0));
            let setup = device.game("a.nds", FOUR_PARTS);
            let mut game = device.start(setup.clone());
            device.play(&mut game, silence);
            let state = leave(&mut device, game, may_go_on);
            if may_go_on() {
                assert_eq!(device.saved(), [parts(4)]);
                assert_eq!(device.unsettled(), None);
            } else {
                assert!(device.saved().is_empty());
                assert_eq!(device.save(), Some(parts(0)));
                assert_eq!(device.unsettled(), Some(parts(n + 1)));
            }

            // Where it was left, the game goes on with the other parts.
            let mut game = start_from(setup, &state);
            device.play(&mut game, 1200);
            assert_eq!(device.saved(), [parts(4)]);
            assert_eq!(device.save(), Some(parts(4)));
            assert_eq!(device.unsettled(), None);
        }
    }
}

#[test]
fn a_save_cut_by_a_kill_in_a_silence_is_finished_at_the_next_start() {
    // In the last one the save is whole, and nothing says so yet.
    for (n, silence) in SILENCES.into_iter().chain([700]).enumerate() {
        let mut device = Device::new();
        device.has_save(&parts(0));
        let setup = device.game("a.nds", FOUR_PARTS);
        let mut game = device.start(setup.clone());
        device.play(&mut game, silence);
        device.kill(game);
        assert!(device.saved().is_empty());
        assert_eq!(device.save(), Some(parts(0)));
        assert_eq!(device.unsettled(), Some(parts(n + 1)));

        let mut game = device.start(setup);
        // From its first frame, with the whole save.
        assert_eq!(game.engine.core.save_memory().unwrap(), parts(4));
        assert!(device.log().ends_with("system folder holds 0\n"));
        device.play(&mut game, 1);
        assert_eq!(device.saved(), [parts(4)]);
        assert_eq!(device.save(), Some(parts(4)));
        assert_eq!(device.previous(), Some(parts(0)));
        assert_eq!(device.kept(), [parts(0)]);
        assert_eq!(device.unsettled(), None);
        assert!(device.read("saves/game.sav.unsettled-state").is_none());
    }
}

#[test]
fn a_save_cut_by_a_kill_after_a_pause_in_the_silence_is_finished_too() {
    let mut device = Device::new();
    let setup = device.game("a.nds", FOUR_PARTS);
    let mut game = device.start(setup.clone());
    device.play(&mut game, 100);
    // It copies the memory, before the silence is long enough for it.
    game.engine.flush(device.now).unwrap();
    game.engine.resume();
    device.play(&mut game, 33);
    device.kill(game);
    let mut game = device.start(setup);
    device.play(&mut game, 1);
    assert_eq!(device.saved().len(), 1);
    assert_eq!(device.unsettled(), None);
}

/// A game cut in the first silence of [`FOUR_PARTS`], whose finished save the disk refused: only the
/// copy beside is whole. `in_the_way` is what the disk refuses.
fn refused_in_a_silence(device: &mut Device, in_the_way: &Path) -> (Setup, Running) {
    device.has_save(&parts(0));
    let setup = device.game("a.nds", FOUR_PARTS);
    let mut game = device.start(setup.clone());
    device.play(&mut game, SILENCES[0]);
    game.engine.flush(device.now).unwrap();
    std::fs::create_dir(in_the_way).unwrap();
    let refused = game.engine.finish_save(device.now, LONG);
    assert!(matches!(refused, Err(Error::Save(_))));
    assert_eq!(game.engine.core.save_memory().unwrap(), parts(1));
    assert_eq!(device.unsettled(), Some(parts(4)));
    (setup, game)
}

#[test]
fn a_cut_save_the_disk_refused_to_finish_is_whole_after_a_kill() {
    // At once, while the game writes the second part, before and after that one is copied, in the
    // next silence, and once all is written.
    for frames in [0, 5, 40, 167, 317, 567] {
        let mut device = Device::new();
        let in_the_way = device.path("saves/game.sav.part");
        let (setup, mut game) = refused_in_a_silence(&mut device, &in_the_way);
        device.play(&mut game, frames);
        std::fs::remove_dir(&in_the_way).unwrap();
        device.kill(game);
        assert_eq!(device.save(), Some(parts(0)));
        let mut game = device.start(setup);
        let memory = game.engine.core.save_memory().unwrap();
        assert_eq!(memory, parts(4), "killed after {frames} frames");
    }
}

#[test]
fn a_finished_save_the_disk_refused_is_not_replaced_by_the_part_the_game_still_has() {
    let mut device = Device::new();
    let in_the_way = device.path("saves/game.sav.part");
    let (_, mut game) = refused_in_a_silence(&mut device, &in_the_way);
    game.engine.flush(device.now).unwrap();
    assert_eq!(device.unsettled(), Some(parts(4)));
    drop(game);
    assert_eq!(device.unsettled(), Some(parts(4)));
}

#[test]
fn a_finished_save_the_disk_refused_is_put_aside_before_a_part_replaces_it() {
    // By a pause, or by the copy made in each silence.
    for is_paused in [false, true] {
        let mut device = Device::new();
        let in_the_way = device.path("saves/game.sav.part");
        let (_, mut game) = refused_in_a_silence(&mut device, &in_the_way);
        // Nor can anything be put aside: the only whole one stays where it is.
        let not_aside = device.path("saves/game.sav.kept-1.part");
        std::fs::create_dir(&not_aside).unwrap();
        let copy = |device: &mut Device, game: &mut Running| {
            if is_paused {
                device.play(game, 20);
                game.engine.flush(device.now).is_ok()
            } else {
                device.events.clear();
                device.play(game, 167);
                let failed = |e: &Event| matches!(e, Event::SaveFailed);
                !device.events.iter().any(failed)
            }
        };
        assert!(!copy(&mut device, &mut game), "it is said");
        assert_eq!(device.unsettled(), Some(parts(4)));
        std::fs::remove_dir(&not_aside).unwrap();
        assert!(copy(&mut device, &mut game));
        assert_ne!(device.unsettled(), Some(parts(4)));
        assert_eq!(device.kept(), [parts(4)]);
        // Written at last, it is no longer the only one.
        std::fs::remove_dir(&in_the_way).unwrap();
        device.play(&mut game, 1200);
        assert_eq!(device.save(), Some(parts(4)));
        assert_eq!(device.unsettled(), None);
        assert_eq!(device.kept(), [parts(4)]);
    }
}

#[test]
fn the_state_that_gave_way_is_kept_again_in_the_next_silence() {
    let mut device = Device::new();
    device.has_save(&parts(0));
    let setup = device.game("a.nds", FOUR_PARTS);
    let mut game = device.start(setup.clone());
    device.play(&mut game, SILENCES[0]);
    assert!(game.engine.give_way());
    device.play(&mut game, SILENCES[1] - SILENCES[0]);
    device.kill(game);
    assert_eq!(device.unsettled(), Some(parts(2)));
    let mut game = device.start(setup);
    assert_eq!(game.engine.core.save_memory().unwrap(), parts(4));
}

#[test]
fn a_recovered_save_is_on_the_disk_before_the_game_is_loaded_again() {
    let mut device = Device::new();
    device.has_save(&parts(0));
    // Loaded once to play, once to finish the save, and refused the third time.
    let setup = device.game("a.nds", &format!("{FOUR_PARTS}\nrefuse=3"));
    let mut game = device.start(setup.clone());
    device.play(&mut game, SILENCES[0]);
    device.kill(game);
    let refused = Engine::load(setup, Events::nowhere());
    assert!(matches!(refused.err(), Some(Error::Refused)));
    assert_eq!(device.save(), Some(parts(4)));
    assert_eq!(device.unsettled(), None);
}

#[test]
fn a_start_closed_while_it_finishes_a_save_is_tried_once_more() {
    for closed in 1..=2 {
        let mut device = Device::new();
        device.has_save(&parts(0));
        let setup = device.game("a.nds", FOUR_PARTS);
        let mut game = device.start(setup.clone());
        device.play(&mut game, SILENCES[0]);
        device.kill(game);
        // Each of these starts goes no further than this.
        for _ in 0..closed {
            assert!(Cut::take(&setup.save).is_some());
        }
        let mut game = device.start(setup);
        device.play(&mut game, 1);
        // The third time it may be the state that brings the program down: it is not tried.
        let is_finished = closed == 1;
        assert_eq!(device.saved().len(), usize::from(is_finished));
        assert_eq!(device.unsettled().is_none(), is_finished);
        let mut names = device.files();
        names.retain(|name| name.contains("state"));
        assert!(names.is_empty(), "{names:?}");
    }
}

#[test]
fn a_state_a_kill_cut_in_the_middle_of_its_writing_does_not_stay() {
    let device = Device::new();
    device.has_save(&parts(0));
    let part = device.path("saves/game.sav.unsettled-state.part");
    std::fs::write(&part, "half").unwrap();
    device.start(device.game("a.nds", FOUR_PARTS));
    assert!(!part.exists());
}

#[test]
fn a_part_is_never_finished_when_nothing_leads_from_it_to_the_whole() {
    let state = "saves/game.sav.unsettled-state";
    let unsettled = "saves/game.sav.unsettled";
    let mut other = parts(1);
    other[599] = 7;
    // The state is not there, is damaged, or never leads to what was in memory.
    let accidents: [&dyn Fn(&Device); 3] = [
        &|device| std::fs::remove_file(device.path(state)).unwrap(),
        &|device| std::fs::write(device.path(state), "half of it").unwrap(),
        &|device| std::fs::write(device.path(unsettled), &other).unwrap(),
    ];
    for accident in accidents {
        let mut device = Device::new();
        device.has_save(&parts(0));
        let setup = device.game("a.nds", FOUR_PARTS);
        let mut game = device.start(setup.clone());
        device.play(&mut game, SILENCES[0]);
        device.kill(game);
        accident(&device);
        let caught = device.unsettled().unwrap();

        let mut game = device.start(setup);
        // Nothing is lost: the game finds what it wrote last.
        assert_eq!(game.engine.core.save_memory().unwrap(), caught);
        device.play(&mut game, 50);
        assert!(device.saved().is_empty());
        assert_eq!(device.save(), Some(parts(0)));
        assert_eq!(device.unsettled(), Some(caught));
        // It led nowhere: it is not tried again.
        assert!(!device.path(state).exists());
        assert!(!device.path(&format!("{state}-tried")).exists());
    }
}

#[test]
fn a_part_the_player_reset_the_game_in_is_never_finished() {
    let mut device = Device::new();
    device.has_save(&parts(0));
    let setup = device.game("a.nds", FOUR_PARTS);
    let mut game = device.start(setup.clone());
    device.play(&mut game, SILENCES[0]);
    game.engine.reset(device.now).unwrap();
    device.play(&mut game, 10);
    device.kill(game);
    let mut game = device.start(setup);
    assert_eq!(game.engine.core.save_memory().unwrap(), parts(1));
    device.play(&mut game, 10);
    assert!(device.saved().is_empty());
    assert_eq!(device.save(), Some(parts(0)));
}

/// A second save just after the first, as a real game makes it: it writes all of it again, and only
/// the first and the last bytes are others. Between the two, 7.3 seconds of the same bytes.
const SAME_MIDDLE: &str = "save=600\nwrite=60-518\nquiet=70-508\nsame=70-508\nscreen=ds";

/// That save after its first part, and whole, over one filled with 1.
fn same_middle(is_whole: bool) -> Vec<u8> {
    let mut save = parts(1);
    if is_whole {
        save[448..458].fill(0x5a);
    }
    save
}

#[test]
fn a_save_that_writes_the_same_bytes_for_long_is_not_finished_before_its_last_part() {
    let mut device = Device::new();
    device.has_save(&parts(0));
    let mut game = device.start(device.game("a.nds", SAME_MIDDLE));
    device.play(&mut game, 507);
    assert!(device.saved().is_empty());
    assert_eq!(device.save(), Some(parts(0)));
    assert_eq!(device.unsettled(), Some(same_middle(false)));
    // Then it takes no longer than any other.
    device.play(&mut game, 11 + SILENCE);
    assert_eq!(device.saved(), [same_middle(true)]);
    assert_eq!(device.save(), Some(same_middle(true)));
    assert_eq!(device.previous(), Some(parts(0)));
    assert_eq!(device.files(), ["game.sav", "game.sav.previous"]);
}

#[test]
fn a_game_left_while_it_writes_the_same_bytes_finishes_the_whole_save_or_none() {
    // Before the memory was copied, and long after.
    for silence in [80, 200, 450] {
        for may_go_on in [LONG, NONE] {
            let mut device = Device::new();
            device.has_save(&parts(0));
            let setup = device.game("a.nds", SAME_MIDDLE);
            let mut game = device.start(setup.clone());
            device.play(&mut game, silence);
            let state = leave(&mut device, game, may_go_on);
            if may_go_on() {
                assert_eq!(device.saved(), [same_middle(true)]);
                assert_eq!(device.unsettled(), None);
            } else {
                assert!(device.saved().is_empty());
                assert_eq!(device.save(), Some(parts(0)));
                assert_eq!(device.unsettled(), Some(same_middle(false)));
            }

            // Where it was left, the game goes on to the end.
            let mut game = start_from(setup, &state);
            device.play(&mut game, 900);
            assert_eq!(device.saved(), [same_middle(true)]);
            assert_eq!(device.save(), Some(same_middle(true)));
            assert_eq!(device.unsettled(), None);
        }
    }
}

#[test]
fn a_save_cut_by_a_kill_while_it_writes_the_same_bytes_is_finished_at_the_next_start() {
    for silence in [140, 450] {
        let mut device = Device::new();
        device.has_save(&parts(0));
        let setup = device.game("a.nds", SAME_MIDDLE);
        let mut game = device.start(setup.clone());
        device.play(&mut game, silence);
        device.kill(game);
        assert!(device.saved().is_empty());
        assert_eq!(device.save(), Some(parts(0)));
        assert_eq!(device.unsettled(), Some(same_middle(false)));

        let mut game = device.start(setup);
        assert_eq!(game.engine.core.save_memory().unwrap(), same_middle(true));
        device.play(&mut game, 1);
        assert_eq!(device.saved(), [same_middle(true)]);
        assert_eq!(device.save(), Some(same_middle(true)));
        assert_eq!(device.unsettled(), None);
    }
}

#[test]
fn a_save_cut_by_a_kill_is_finished_at_the_next_start_when_the_chip_says_nothing() {
    let mut device = Device::new();
    device.has_save(&parts(0));
    let setup = device.game("a.nds", &format!("{SAME_MIDDLE}\nchip=hidden"));
    let mut game = device.start(setup.clone());
    device.play(&mut game, 140);
    device.kill(game);
    assert_eq!(device.unsettled(), Some(same_middle(false)));

    let mut game = device.start(setup);
    assert_eq!(game.engine.core.save_memory().unwrap(), same_middle(true));
}

#[test]
fn a_part_whose_whole_was_finished_does_not_replace_it_while_the_game_writes_the_same_bytes() {
    let mut device = Device::new();
    device.has_save(&parts(0));
    let mut game = device.start(device.game("a.nds", SAME_MIDDLE));
    device.play(&mut game, 80);
    // The player leaves, the save is finished ahead of them, and they come back.
    game.engine.flush(device.now).unwrap();
    assert!(game.engine.finish_save(device.now, LONG).unwrap());
    game.engine.resume();
    device.play(&mut game, 900);
    assert_eq!(device.saved(), [same_middle(true)]);
    assert_eq!(device.save(), Some(same_middle(true)));
    assert!(device.kept().is_empty());
}

#[test]
fn a_save_whose_chip_says_nothing_is_finished_after_a_longer_silence() {
    // It is not in the states, or the game never leaves it alone.
    for chip in ["chip=hidden", "same=0-100000"] {
        let mut device = Device::new();
        let script = format!("save=8\nwrite=0-8\nscreen=ds\n{chip}");
        let mut game = device.start(device.game("a.nds", &script));
        // Twice what a whole save takes.
        device.play(&mut game, 8 + 895);
        assert!(device.saved().is_empty(), "{chip}");
        device.play(&mut game, 10);
        assert_eq!(device.saved(), [[0x5a; 8]], "{chip}");
    }
}

#[test]
fn a_ds_game_that_saves_every_two_seconds_has_its_save_copied() {
    let mut device = Device::new();
    device.has_save(&[1; 600]);
    let quiet: String = (0..20)
        .map(|n| format!("\nquiet={}-{}", n * 120 + 1, (n + 1) * 120))
        .collect();
    let setup = device.game("a.nds", &format!("save=600\nwrite=0-2400{quiet}"));
    let mut game = device.start(setup.clone());
    device.play(&mut game, 1190);
    let memory = game.engine.core.save_memory().unwrap().to_vec();
    device.kill(game);
    assert!(device.saved().is_empty());
    assert_eq!(device.unsettled(), Some(memory.clone()));
    let mut game = device.start(setup);
    assert_eq!(game.engine.core.save_memory().unwrap(), memory);
    device.play(&mut game, 1);
    assert!(device.saved().is_empty());
}

/// The same scenarios through the public door, on the game's own thread. What is waited for is the
/// game's own answer, never a length of time.
mod player {
    use super::*;
    use crate::Player;

    #[test]
    fn a_pause_returns_once_the_save_is_on_the_disk() {
        let device = Device::new();
        let (send, events) = mpsc::channel();
        let setup = device.game("a.nds", "save=8\nwrite=0-100000\nscreen=ds");
        let player = Player::start(setup, Events(send)).unwrap();
        assert!(matches!(events.recv().unwrap(), Event::Frame(_)));
        player.pause().unwrap();
        let caught = device.unsettled().unwrap();
        assert_eq!(caught[0], 0x5a);
        assert_eq!(device.save(), None);

        // Nothing moves until it resumes. Only time can show it: six frames' worth.
        let _ = events.try_iter().count();
        let next = events.recv_timeout(Duration::from_millis(100));
        assert!(next.is_err(), "the game still runs: {next:?}");
        player.resume();
        assert!(matches!(events.recv().unwrap(), Event::Frame(_)));
        player.stop().unwrap();
    }

    #[test]
    fn a_tap_shorter_than_a_frame_reaches_the_game() {
        let device = Device::new();
        let (send, events) = mpsc::channel();
        let setup = device.game("a.nds", "screen=ds");
        let player = Player::start(setup, Events(send)).unwrap();
        player.input(Buttons::A, Some((3, 4)));
        player.input(Buttons::default(), None);
        // Two whole frames after the tap.
        let _ = events.try_iter().count();
        for _ in 0..5 {
            events.recv().unwrap();
        }
        player.stop().unwrap();
        assert!(device.log().contains("input 256 pointer "));
    }

    /// An output that does something at its first picture. What that holds is dropped with the
    /// output, once the game is closed, and not as soon as it is done.
    struct AtFirstPicture<F> {
        f: F,
        done: bool,
    }

    impl<F: FnMut() + Send + 'static> AtFirstPicture<F> {
        fn new(f: F) -> Self {
            AtFirstPicture { f, done: false }
        }
    }

    impl<F: FnMut() + Send + 'static> Output for AtFirstPicture<F> {
        fn frame(&mut self, _: Vec<Picture>) {
            if !std::mem::replace(&mut self.done, true) {
                (self.f)();
            }
        }
        fn sound(&mut self, _: &[i16], _: f64) {}
        fn saved(&mut self, _: &[u8]) {}
        fn kept(&mut self, _: &Path) {}
        fn save_failed(&mut self, _: &io::Error) {}
    }

    #[test]
    fn a_panic_of_the_output_still_writes_the_save() {
        let device = Device::new();
        let setup = device.game("a.nds", "save=8\nwrite=0-8\nscreen=ds");
        let (tell, told) = mpsc::channel();
        let output = AtFirstPicture::new(move || {
            tell.send(()).unwrap();
            panic!("made up by the test");
        });
        let player = Player::start(setup, output).unwrap();
        // Not before: a stop asked before the first picture is an ordinary stop.
        told.recv().unwrap();
        assert!(matches!(player.stop(), Err(Error::Stopped)));
        assert_eq!(device.unsettled(), Some(half_written(8, 1)));
        assert!(device.log().ends_with("unload\ndeinit\n"));
    }

    #[test]
    fn its_own_output_cannot_wait_for_it() {
        let device = Device::new();
        let (give, given) = mpsc::channel::<Player>();
        let (tell, told) = mpsc::channel();
        let output = AtFirstPicture::new(move || {
            let player = given.recv().unwrap();
            let _ = tell.send((player.pause(), player.stop()));
        });
        give.send(Player::start(device.game("a.gba", ""), output).unwrap())
            .unwrap();
        let answers = told.recv().unwrap();
        assert!(matches!(
            answers,
            (Err(Error::FromOutput), Err(Error::FromOutput))
        ));
        // It stopped all the same: its channel closes with its output, after the core. The folder
        // must not go away before: the fake core still writes its log there, and aborts if it cannot.
        assert!(told.recv().is_err());
        assert!(device.log().ends_with("unload\ndeinit\n"));
    }

    #[test]
    fn dropping_it_stops_the_game_and_the_next_one_starts() {
        let device = Device::new();
        let setup = device.game("a.gba", "save=8");
        let start = || Player::start(setup.clone(), Events(mpsc::channel().0));
        let player = start().unwrap();
        assert!(matches!(start().err(), Some(Error::AlreadyPlaying)));
        let state = player.state().unwrap();
        drop(player);
        assert!(device.log().ends_with("unload\ndeinit\n"));

        let player = start().unwrap();
        player.load_state(state).unwrap();
        player.reset().unwrap();
        player.stop().unwrap();
    }
}

/// An output that gives back the memory of the pictures it was shown.
#[derive(Default)]
struct Recycles {
    free: Vec<Vec<u8>>,
    seen: Vec<usize>,
    drawn: Vec<bool>,
}

impl Output for Recycles {
    fn frame(&mut self, screens: Vec<Picture>) {
        for screen in screens {
            self.seen.push(screen.rgba.as_ptr() as usize);
            self.free.push(screen.rgba);
        }
    }
    fn sound(&mut self, _: &[i16], _: f64) {}
    fn saved(&mut self, _: &[u8]) {}
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &io::Error) {}
    fn spare(&mut self) -> Vec<u8> {
        self.free.pop().unwrap_or_default()
    }
    fn computed(&mut self, _: Duration, drawn: bool) {
        self.drawn.push(drawn);
    }
}

#[test]
fn pictures_are_written_in_the_memory_the_output_gives_back() {
    let device = Device::new();
    let setup = device.game("a.nds", "screen=ds");
    let mut engine = Engine::load(setup, Recycles::default()).unwrap();
    let mut now = device.now;
    while engine.output.drawn.len() < 10 {
        now += engine.step(now, None, Input::default).unwrap_or_default();
    }
    assert_eq!(engine.output.drawn, [true; 10]);
    let mut seen = engine.output.seen.clone();
    assert_eq!(seen.len(), 20);
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 2, "two screens, the same memory each time");
}
