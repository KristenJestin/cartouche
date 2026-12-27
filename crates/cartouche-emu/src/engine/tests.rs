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
    SaveFailed,
}

pub(super) struct Events(mpsc::Sender<Event>);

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
    // Quiet for a second: the save is whole.
    device.play(&mut game, 12);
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
    std::fs::create_dir(device.path("saves")).unwrap();
    std::fs::write(device.path("saves/game.sav"), &whole).unwrap();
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
    device.play(&mut game, 300 + 70);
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
fn a_game_unloads_and_another_one_loads() {
    let mut device = Device::new();
    let first = device.game("a.gba", "save=8\nwrite=0-8");
    let second = device.game("b.nds", "screen=ds");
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

        // Nothing moves until it resumes.
        let _ = events.try_iter().count();
        player.state().unwrap();
        assert_eq!(events.try_iter().count(), 0);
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
