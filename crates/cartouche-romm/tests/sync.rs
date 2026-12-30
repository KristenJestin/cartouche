//! The saves of a game shared with a fake RomM, end to end. The rules are tested in
//! `cartouche-sync`; here, that they hold with what this server really answers.

mod fake;

use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use cartouche_core::{Listed, Place, Plays, Session, Timeline};
use cartouche_emu::{Emulator, Output, Picture, System};
use cartouche_library::{Error, Key, Source};
use cartouche_romm::Romm;
use cartouche_sync::{Done, Sync};
use fake::FakeRomm;

/// One launch of the app on a device whose files are in `folder`, where the player already said once
/// from where the game goes on.
fn launch(server: &FakeRomm, folder: &Path) -> (Timeline, Sync, Romm, Key) {
    let answers = folder.join("sync/answers.json");
    if !answers.exists() {
        std::fs::create_dir_all(folder.join("sync")).unwrap();
        std::fs::write(&answers, r#"{"stayed":[],"first":"Stayed"}"#).unwrap();
    }
    let timeline = Timeline::open(&folder.join("game"), System::Gba).unwrap();
    let sync = Sync::open(&timeline, &folder.join("sync"));
    let romm = Romm::open(&server.signed_in()).unwrap().unwrap();
    let game = romm.list().unwrap().games[0].key;
    (timeline, sync, romm, game)
}

fn plays(folder: &Path, seconds: u64, bytes: &[u8]) {
    let folder = folder.join("game");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("game.sav"), bytes).unwrap();
    let file = std::fs::File::options()
        .write(true)
        .open(folder.join("game.sav"))
        .unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

/// One launch, and what the app would then offer: when it was made, and its first byte.
fn offered(server: &FakeRomm, folder: &Path) -> Option<(u64, u8)> {
    let (timeline, sync, romm, game) = launch(server, folder);
    sync.run(&romm, &game, &|| ()).unwrap();
    let newer = sync.newer().unwrap()?;
    let made = newer.made.duration_since(UNIX_EPOCH).unwrap().as_secs();
    let entry = timeline.export(&newer.entry.expect("it is here")).unwrap();
    Some((made, entry[0]))
}

fn with_a_game() -> FakeRomm {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", b"a made up game");
    server
}

/// The first byte and the origin of each entry, the oldest first.
fn entries(timeline: &Timeline) -> Vec<(u8, Option<String>)> {
    let list = timeline.list().into_iter().rev();
    list.map(|listed| match listed {
        Listed::Entry(entry) => (timeline.export(&entry.id).unwrap()[0], entry.from),
        Listed::Unreadable { why, .. } => panic!("{why}"),
    })
    .collect()
}

#[test]
fn the_first_import_only_reads() {
    let server = with_a_game();
    server.has_save(3, 7, "Comet Drift.srm", &[1; 512]);
    server.has_save(4, 7, "Comet Drift.state", b"not a save");
    let folder = tempfile::tempdir().unwrap();
    let (timeline, sync, romm, game) = launch(&server, folder.path());
    let done = sync.run(&romm, &game, &|| ()).unwrap();
    assert_eq!(
        done,
        Done {
            received: 1,
            sent: 0
        }
    );
    let from = Some("A handheld (mgba)".to_owned());
    assert_eq!(entries(&timeline), [(1, from)]);
    assert_eq!(sync.status().passed_over.len(), 1);
    assert!(sync.newer().unwrap().is_some());
    let state = server.state();
    assert!(state.requests.iter().all(|request| request.method == "GET"));
}

#[test]
fn a_save_sent_after_a_cut_and_a_restart_is_there_once_and_here_once() {
    let server = with_a_game();
    let folder = tempfile::tempdir().unwrap();
    plays(folder.path(), 100, &[1; 512]);
    {
        let (_timeline, sync, romm, game) = launch(&server, folder.path());
        server.state().loses_next_answer = true;
        sync.run(&romm, &game, &|| ()).unwrap_err();
        assert_eq!(sync.status().waiting, 1);
    }
    for _ in 0..2 {
        let (timeline, sync, romm, game) = launch(&server, folder.path());
        let done = sync.run(&romm, &game, &|| ()).unwrap();
        assert_eq!(done, Done::default(), "it is known by its id");
        assert_eq!(entries(&timeline), [(1, None)]);
    }
    assert_eq!(server.state().saves.len(), 1);
}

#[test]
fn two_devices_apart_keep_both_with_the_same_ids() {
    let server = with_a_game();
    let (phone, computer) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plays(phone.path(), 100, &[1; 512]);
    plays(computer.path(), 200, &[2; 512]);
    let mut ids = Vec::new();
    for folder in [&phone, &computer, &phone] {
        let (timeline, sync, romm, game) = launch(&server, folder.path());
        sync.run(&romm, &game, &|| ()).unwrap();
        let entries = timeline.list().into_iter().map(|listed| match listed {
            Listed::Entry(entry) => (entry.id.to_string(), entry.time),
            Listed::Unreadable { why, .. } => panic!("{why}"),
        });
        let mut entries: Vec<_> = entries.collect();
        entries.sort();
        ids.push(entries);
    }
    assert_eq!(server.state().saves.len(), 2);
    let of = |entries: &[(String, _)]| -> Vec<String> {
        entries.iter().map(|(id, _)| id.clone()).collect()
    };
    assert_eq!(of(&ids[1]).len(), 2);
    assert_eq!(of(&ids[1]), of(&ids[2]));
}

#[test]
fn a_server_that_no_longer_knows_this_device_keeps_the_save_waiting() {
    let server = with_a_game();
    let folder = tempfile::tempdir().unwrap();
    plays(folder.path(), 100, &[1; 512]);
    let (_timeline, sync, romm, game) = launch(&server, folder.path());
    server.state().token_is_good = false;
    assert_eq!(sync.run(&romm, &game, &|| ()), Err(Error::SignedOut.into()));
    assert_eq!(sync.status().waiting, 1);
    server.state().token_is_good = true;
    assert_eq!(sync.run(&romm, &game, &|| ()).unwrap().sent, 1);
}

#[test]
fn a_save_dated_in_the_future_hides_no_other() {
    let server = with_a_game();
    let (phone, computer) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let future = 4_000_000_000;
    plays(phone.path(), future, &[1; 512]);
    assert_eq!(offered(&server, phone.path()), None);
    plays(computer.path(), 1000, &[2; 512]);
    assert_eq!(offered(&server, computer.path()), Some((future, 1)));
    plays(computer.path(), 1100, &[3; 512]);
    assert_eq!(offered(&server, computer.path()), None);
    // The clock of the phone is right again.
    plays(phone.path(), 2000, &[4; 512]);
    assert_eq!(offered(&server, phone.path()), None);
    assert_eq!(offered(&server, computer.path()), Some((2000, 4)));
    plays(computer.path(), 3000, &[5; 512]);
    assert_eq!(offered(&server, computer.path()), None);
    assert_eq!(offered(&server, phone.path()), Some((3000, 5)));
    // Nor is its own one offered to the phone when it forgot what was done.
    std::fs::remove_dir_all(phone.path().join("sync")).unwrap();
    assert_eq!(offered(&server, phone.path()), Some((3000, 5)));
}

#[test]
fn a_save_the_server_dates_again_is_as_new_as_it_says() {
    let server = with_a_game();
    let folder = tempfile::tempdir().unwrap();
    server.has_save(3, 7, "Comet Drift.srm", &[1; 512]);
    server.dates(3, 100);
    server.has_save(4, 7, "Comet Drift 2.srm", &[2; 512]);
    server.dates(4, 200);
    assert_eq!(offered(&server, folder.path()), Some((200, 2)));
    plays(folder.path(), 250, &[9; 512]);
    assert_eq!(offered(&server, folder.path()), None);
    server.dates(3, 300);
    assert_eq!(offered(&server, folder.path()), Some((300, 1)));
}

#[test]
fn the_same_bytes_that_come_back_in_one_file_are_as_new_as_the_server_says() {
    let server = with_a_game();
    let folder = tempfile::tempdir().unwrap();
    for (byte, seconds) in [(1, 100), (2, 200), (1, 300)] {
        server.state().saves.clear();
        server.has_save(3, 7, "Comet Drift.srm", &[byte; 512]);
        server.dates(3, seconds);
        assert_eq!(offered(&server, folder.path()), Some((seconds, byte)));
    }
}

#[test]
fn new_ids_on_the_server_hide_nothing_from_an_app_that_stays_open() {
    for leaves_the_old_line in [false, true] {
        new_ids(leaves_the_old_line);
    }
}

fn new_ids(leaves_the_old_line: bool) {
    let server = with_a_game();
    let (phone, computer) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (_timeline, sync, romm, game) = launch(&server, phone.path());
    sync.run(&romm, &game, &|| ()).unwrap();
    let mut old = server.state().roms[0].clone();
    server.scans_again(7, 8);
    if leaves_the_old_line {
        old["missing_from_fs"] = true.into();
        server.state().roms.insert(0, old);
    }
    plays(computer.path(), 200, &[2; 512]);
    offered(&server, computer.path());
    assert_eq!(sync.run(&romm, &game, &|| ()).unwrap().received, 1);
}

#[test]
fn a_received_save_goes_back_once_to_a_server_that_lost_it() {
    let server = with_a_game();
    let (phone, computer) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    server.has_save(3, 7, "Comet Drift.srm", &[1; 512]);
    server.dates(3, 100);
    assert_eq!(offered(&server, phone.path()), Some((100, 1)));
    // The player starts from it.
    plays(phone.path(), 100, &[1; 512]);
    server.state().saves.clear();
    for sent in [1, 0, 0] {
        let (timeline, sync, romm, game) = launch(&server, phone.path());
        let done = sync.run(&romm, &game, &|| ()).unwrap();
        assert_eq!(done, Done { received: 0, sent });
        assert_eq!(entries(&timeline).len(), 1);
        assert_eq!(server.state().saves.len(), 1);
    }
    // It has its date there, not the one of the day it went back.
    assert_eq!(offered(&server, computer.path()), Some((100, 1)));
    server.state().saves.clear();
    offered(&server, phone.path());
    assert!(server.state().saves.is_empty(), "removed on purpose");
}

#[test]
fn the_games_save_goes_back_to_a_server_that_lost_it() {
    let server = with_a_game();
    let folder = tempfile::tempdir().unwrap();
    plays(folder.path(), 100, &[1; 512]);
    offered(&server, folder.path());
    plays(folder.path(), 200, &[2; 512]);
    offered(&server, folder.path());
    server.scans_again(7, 8);
    offered(&server, folder.path());
    let kept = |server: &FakeRomm| -> Vec<u8> {
        server
            .state()
            .saves
            .iter()
            .map(|(_, bytes)| bytes[0])
            .collect()
    };
    assert_eq!(
        kept(&server),
        [2],
        "the one the game starts from, and no older one"
    );
    // Once: the next time, the player removed it.
    server.state().saves.clear();
    offered(&server, folder.path());
    assert!(kept(&server).is_empty());
}

struct Silent;

impl Output for Silent {
    fn frame(&mut self, _: Vec<Picture>) {}
    fn sound(&mut self, _: &[i16], _: f64) {}
    fn saved(&mut self, _: &[u8]) {}
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &std::io::Error) {}
}

#[test]
fn the_exact_moment_goes_from_a_device_to_another() {
    let server = with_a_game();
    server.has_save(3, 7, "Comet Drift.srm", &[7; 512]);
    let (phone, computer) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (prefix, suffix) = (std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX);
    let tests = std::env::current_exe().unwrap();
    let fake = tests.with_file_name(format!("{prefix}cartouche_fake_core{suffix}"));
    let core = phone.path().join(format!("{prefix}mgba_libretro{suffix}"));
    std::fs::copy(fake, core).unwrap();
    let file = phone.path().join("a.gba");
    std::fs::write(&file, "save=512").unwrap();
    let plays = Plays {
        emulator: Emulator {
            name: "Fake core".into(),
            version: "2.0".into(),
        },
        game: cartouche_emu::identify(&file).unwrap().1,
    };

    let (timeline, sync, romm, game) = launch(&server, phone.path());
    let sync = sync.with_moments(plays.clone());
    sync.run(&romm, &game, &|| ()).unwrap();
    let newer = sync.newer().unwrap().unwrap();
    assert!(!newer.is_moment);
    let place = Place {
        game: file,
        cores: phone.path().to_owned(),
        folder: phone.path().join("emulators"),
    };
    let session = Session::start(&timeline, place, newer.entry.as_ref(), Silent, |_| ()).unwrap();
    session.leave().unwrap();
    assert_eq!(sync.run(&romm, &game, &|| ()).unwrap().sent, 1);

    let (timeline, sync, romm, game) = launch(&server, computer.path());
    let sync = sync.with_moments(plays);
    sync.run(&romm, &game, &|| ()).unwrap();
    let newer = sync.newer().unwrap().unwrap();
    assert!(newer.is_moment);
    // The save it goes with is in the list too, and still on the server, alone.
    assert!(timeline.save_with(&newer.entry.unwrap()).is_some());
    let state = server.state();
    assert_eq!((state.saves.len(), state.states.len()), (1, 1));
}
