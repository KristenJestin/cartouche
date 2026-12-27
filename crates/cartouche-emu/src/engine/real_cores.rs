//! The pinned emulators themselves, with two tiny programs written here: no game is needed. They
//! are ignored unless asked for, since they need what `tools/fetch-cores.sh` fetches:
//! `cargo test -p cartouche-emu -- --ignored`.

use super::tests::{Device, Event, Events};
use super::*;
use crate::libretro::{DS_OPTIONS, options};

/// Fills the screen's first pixel with red, writes 0x5A at the start of the save, and stops there.
const GBA_PROGRAM: [u32; 12] = [
    0xe3a0_0301, // mov  r0, #0x04000000  the display
    0xe3a0_1b01, // mov  r1, #0x400       background 2
    0xe381_1003, // orr  r1, r1, #3       a bitmap of 16-bit colours
    0xe1c0_10b0, // strh r1, [r0]
    0xe3a0_2406, // mov  r2, #0x06000000  the video memory
    0xe3a0_301f, // mov  r3, #0x1f        red
    0xe1c2_30b0, // strh r3, [r2]
    0xe3a0_440e, // mov  r4, #0x0e000000  the save memory
    0xe3a0_505a, // mov  r5, #0x5a
    0xe5c4_5000, // strb r5, [r4]
    0xe3a0_0000, // mov  r0, #0
    FOREVER,
];

/// Makes the top screen red and the bottom one blue.
const DS_PROGRAM: [u32; 16] = [
    0xe3a0_0301, // mov  r0, #0x04000000  the top screen's display
    0xe3a0_1c82, // mov  r1, #0x8200      both screens on, in their usual places
    0xe381_1003, // orr  r1, r1, #3
    0xe280_2c03, // add  r2, r0, #0x300
    0xe1c2_10b4, // strh r1, [r2, #4]
    0xe3a0_1801, // mov  r1, #0x10000     graphics, with no background: one colour
    0xe580_1000, // str  r1, [r0]
    0xe280_2a01, // add  r2, r0, #0x1000  the bottom screen's display
    0xe582_1000, // str  r1, [r2]
    0xe3a0_3405, // mov  r3, #0x05000000  the top screen's colours
    0xe3a0_101f, // mov  r1, #0x1f        red
    0xe1c3_10b0, // strh r1, [r3]
    0xe283_3b01, // add  r3, r3, #0x400   the bottom screen's
    0xe3a0_1b1f, // mov  r1, #0x7c00      blue
    0xe1c3_10b0, // strh r1, [r3]
    FOREVER,
];

/// `b .`
const FOREVER: u32 = 0xeaff_fffe;

fn put(rom: &mut [u8], at: usize, words: &[u32]) {
    for (place, word) in rom[at..].as_chunks_mut().0.iter_mut().zip(words) {
        *place = word.to_le_bytes();
    }
}

fn gba_rom() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    put(&mut rom, 0, &[0xea00_002e]); // b 0xc0, over the header
    rom[0xb2] = 0x96; // what says it is a GBA game
    put(&mut rom, 0xc0, &GBA_PROGRAM);
    rom
}

fn ds_rom() -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[..4].copy_from_slice(b"TEST");
    rom[0x0c..0x10].copy_from_slice(b"####"); // homebrew
    // For each processor: where its program is in the file, where it starts, where it is loaded,
    // how long it is.
    put(&mut rom, 0x20, &[0x200, 0x0200_0000, 0x0200_0000, 0x40]);
    put(&mut rom, 0x30, &[0x400, 0x0238_0000, 0x0238_0000, 0x04]);
    put(&mut rom, 0x80, &[0x8000, 0x200]); // the file's size and its header's
    put(&mut rom, 0x200, &DS_PROGRAM);
    put(&mut rom, 0x400, &[FOREVER]);
    rom
}

/// The version `tools/cores.txt` announces for a core.
fn pinned_version(core: &str) -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/cores.txt");
    let pins = std::fs::read_to_string(path).unwrap();
    let line = pins.lines().find_map(|l| {
        l.strip_prefix(&format!("core {core} "))
            .map(|rest| rest.split(' ').next().unwrap().to_owned())
    });
    line.unwrap()
}

/// `rom` as a game of the device, played by the pinned core.
fn with_pinned_core(device: &Device, name: &str, rom: &[u8]) -> Setup {
    let os = std::env::consts::OS;
    let cores = format!(
        "../../cores/{os}-{}",
        match std::env::consts::ARCH {
            "aarch64" => "arm64",
            arch => arch,
        }
    );
    let mut setup = device.setup(name);
    setup.cores = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(cores);
    std::fs::write(&setup.game, rom).unwrap();
    setup
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn the_pinned_cores_play_one_after_the_other() {
    let gba_red = [255, 0, 0, 255];
    // The DS shows 6 bits per colour, and its brightest is not quite 255.
    let (ds_red, ds_blue) = ([251, 0, 0, 255], [0, 0, 251, 255]);
    let mut device = Device::new();
    let gba = with_pinned_core(&device, "a.gba", &gba_rom());
    let mut ds = with_pinned_core(&device, "a.nds", &ds_rom());
    ds.save.set_file_name("ds.sav");
    for (setup, core, size, colours) in [
        (&gba, "mgba", (240, 160), &[gba_red][..]),
        (&ds, "melondsds", (256, 192), &[ds_red, ds_blue][..]),
        // melonDS DS then leaves room for mGBA, and comes back.
        (&gba, "mgba", (240, 160), &[gba_red][..]),
        (&ds, "melondsds", (256, 192), &[ds_red, ds_blue][..]),
    ] {
        let mut game = device.start(setup.clone());
        assert_eq!(game.engine.core.version, pinned_version(core));
        device.events.clear();
        device.play(&mut game, 30);
        let last = device.events.iter().rev().find_map(|event| match event {
            Event::Frame(screens) => Some(screens),
            _ => None,
        });
        let last = last.expect("a picture");
        assert_eq!(last.len(), colours.len());
        for (screen, colour) in last.iter().zip(colours) {
            assert_eq!((screen.width, screen.height), size);
            assert_eq!(screen.rgba[..4], *colour, "{core}");
        }
        assert!(device.events.iter().any(|e| matches!(e, Event::Sound(..))));

        let state = game.engine.state().unwrap();
        device.play(&mut game, 5);
        game.engine.load_state(&state, device.now).unwrap();
        game.engine.reset(device.now).unwrap();
        device.play(&mut game, 5);
    }
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn the_pinned_cores_begin_from_a_state_with_the_save_of_its_time() {
    let device = Device::new();
    for (name, rom) in [("a.gba", gba_rom()), ("a.nds", ds_rom())] {
        let setup = with_pinned_core(&device, name, &rom);
        let mut first = device.start(setup.clone());
        let engine = &mut first.engine;
        // melonDS DS gives this program no save memory: only the beginning is checked then.
        if let Some(memory) = engine.core.save_memory() {
            memory[1..5].copy_from_slice(b"then");
        }
        let state = engine.state().unwrap();
        drop(first);
        let events = Events::nowhere();
        let mut engine =
            Engine::load_from(setup, Beginning::Snapshot(state.clone()), events).unwrap();
        if let Some(memory) = engine.core.save_memory() {
            assert_eq!(memory[1..5], *b"then", "{name}");
        }
        println!("{name}: a state of {} bytes", state.data.len());
        drop(engine);
        let _ = std::fs::remove_dir_all(device.setup(name).save.parent().unwrap());
    }
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn mgba_gives_back_the_save_it_was_given() {
    let mut device = Device::new();
    let setup = with_pinned_core(&device, "a.gba", &gba_rom());
    let mut game = device.start(setup.clone());
    device.play(&mut game, 100);
    drop(game);
    let save = device.save().expect("the program wrote a save");
    assert_eq!(save[..2], [0x5a, 0xff]);

    // Marked by hand, then loaded: the program only writes the first byte.
    let mut marked = save;
    marked[1..5].copy_from_slice(b"mark");
    std::fs::write(&setup.save, &marked).unwrap();
    let mut game = device.start(setup);
    device.play(&mut game, 100);
    let memory = game.engine.core.save_memory().unwrap();
    assert_eq!(memory[..6], *b"\x5amark\xff");
    drop(game);
    assert_eq!(device.save(), Some(marked));
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn melonds_ds_knows_and_reads_the_options_it_is_given() {
    let device = Device::new();
    let setup = with_pinned_core(&device, "a.nds", &ds_rom());
    let _game = device.start(setup);
    let (offered, read) = options();
    for (key, value) in DS_OPTIONS {
        assert!(read.contains(&key), "{key:?} was never read");
        let (key, value) = (key.to_str().unwrap(), value.to_str().unwrap());
        // "What it is; one value|another|a third"
        let values = offered.iter().find(|(k, _)| k == key);
        let (_, values) = values.unwrap_or_else(|| panic!("no option {key} in {offered:?}"));
        let (_, values) = values.rsplit_once("; ").unwrap();
        assert!(values.split('|').any(|v| v == value), "{key}: {values}");
    }
}
