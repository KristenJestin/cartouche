//! Adding games from files of the device.

mod player;

use std::fs;
use std::sync::Arc;

use player::fake::Memory;
use player::{DESKTOP, Device, PORTRAIT, Player, game_bytes, key_of};
use rune::FileHandle;

fn opens(device: &Device) -> Player {
    device.open(Arc::new(Memory::default()), PORTRAIT)
}

fn picks(player: &mut Player, files: Vec<FileHandle>) {
    let add = if player.shows("add-first") {
        "add-first"
    } else {
        "add"
    };
    player.click(add);
    player.click("from-device");
    let (_, options) = player.0.file_dialog().expect("the system's dialog is open");
    assert_eq!(options.filters[0].1, ["gba", "nds", "zip"]);
    player.0.resolve_file_dialog_handles(Some(files)).unwrap();
}

#[test]
fn the_first_launch_offers_the_two_ways_to_add_a_game() {
    let device = Device::new();
    let mut player = opens(&device);
    player.until_said("No game yet");
    player.click("add-first");
    assert!(player.shows("from-device") && player.shows("from-server"));
    player.click("back");
    assert!(player.shows("add-first"));
}

#[test]
fn a_file_picked_on_the_device_is_on_the_home_and_still_there_at_the_next_launch() {
    let device = Device::new();
    let bytes = game_bytes(1, 5000);
    let file = device.file("Comet Drift.gba", &bytes);
    let mut player = opens(&device);
    player.until_said("No game yet");
    picks(&mut player, vec![FileHandle::from_path(&file)]);
    player.until_said("1 game added.");
    player.until_said("Comet Drift");
    assert!(player.shows(&format!("GBA/line/{}", key_of(&bytes))));
    drop(player);

    fs::remove_file(file).unwrap();
    let mut player = opens(&device);
    player.until_said("Comet Drift");
    assert!(!player.says("not on this device"));
}

#[test]
fn a_document_of_android_that_has_no_path_is_copied_and_its_copy_is_not_kept() {
    let device = Device::new();
    let bytes = game_bytes(2, 200_000);
    let document = FileHandle::from_bytes("Tide Runner.nds", bytes.clone());
    assert!(document.path().is_none());
    let mut player = opens(&device);
    player.until_said("No game yet");
    picks(&mut player, vec![document]);
    player.until_said("1 game added.");
    player.until("the game", |player| {
        player.shows(&format!("DS/line/{}", key_of(&bytes)))
    });
    assert!(!device.0.path().join("cache/adding").exists());
}

#[test]
fn a_file_that_is_no_game_is_named_and_the_others_are_added() {
    let device = Device::new();
    let mut player = opens(&device);
    player.until_said("No game yet");
    let files = vec![
        FileHandle::from_bytes("holidays.mp4", b"a film".to_vec()),
        FileHandle::from_bytes("Comet Drift.gba", game_bytes(1, 500)),
        FileHandle::from_bytes("broken.zip", b"not a zip".to_vec()),
    ];
    picks(&mut player, files);
    player.until_said("These files were not added");
    assert!(player.says("holidays.mp4") && player.says("broken.zip"));
    assert!(player.says("1 game added."));
    player.click("files-done");
    player.until_said("Comet Drift");
    assert!(!player.shows("add-screen"));
}

#[test]
fn a_dialog_closed_without_a_choice_changes_nothing() {
    let device = Device::new();
    let mut player = opens(&device);
    player.until_said("No game yet");
    player.click("add-first");
    player.click("from-device");
    player.0.resolve_file_dialog_handles(None).unwrap();
    player.wait_a_little();
    assert!(player.shows("from-device"));
    assert!(!player.shows("wrong"));
}

#[test]
fn files_dropped_on_the_window_are_added() {
    let device = Device::new();
    let file = device.file("Comet Drift.gba", &game_bytes(1, 500));
    let mut player = device.open(Arc::new(Memory::default()), DESKTOP);
    player.until_said("No game yet");
    let middle = Some((640.0, 400.0));
    player.0.drag_files(vec![file.clone()], middle);
    player.wait_a_little();
    assert!(player.shows("drop-here"));
    player.0.drop_files(vec![file], middle);
    player.until_said("Comet Drift");
    player.wait();
    assert!(!player.shows("drop-here"));
}

#[test]
fn a_folder_that_cannot_be_read_is_said_and_can_be_tried_again() {
    let device = Device::new();
    // A file where the folder should be.
    fs::write(device.library(), b"").unwrap();
    let mut player = opens(&device);
    player.until_said("Your games cannot be read");
    fs::remove_file(device.library()).unwrap();
    player.click("open-again");
    player.until_said("No game yet");
}
