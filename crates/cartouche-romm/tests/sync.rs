//! The saves of a game shared with a fake RomM, end to end. The rules are tested in
//! `cartouche-sync`; here, that they hold with what this server really answers.

mod fake;

use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use cartouche_core::{Listed, Timeline};
use cartouche_emu::System;
use cartouche_library::{Error, Key, Source};
use cartouche_romm::Romm;
use cartouche_sync::{Done, Sync};
use fake::FakeRomm;

/// One launch of the app on a device whose files are in `folder`.
fn launch(server: &FakeRomm, folder: &Path) -> (Timeline, Sync, Romm, Key) {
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
