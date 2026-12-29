//! The pinned emulators themselves, with two tiny programs written here: no game is needed. They
//! are ignored unless asked for, since they need what `tools/fetch-cores.sh` fetches:
//! `cargo test -p cartouche-emu -- --ignored`.

use std::io::{Cursor, Write};
use std::sync::mpsc;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::tests::{Device, Event, LONG};
use super::*;
use crate::libretro::{DS_OPTIONS, options};
use crate::{Buttons, UNSETTLED};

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

/// Writes 0x5A at the start of the save. Then, for ever, shows the save's second byte as a red, and
/// writes 0xA5 at the start of the save while A is held.
const GBA_SAVE_PROGRAM: [u32; 16] = [
    0xe3a0_0301, // mov  r0, #0x04000000  the display
    0xe3a0_1b01, // mov  r1, #0x400       background 2
    0xe381_1003, // orr  r1, r1, #3       a bitmap of 16-bit colours
    0xe1c0_10b0, // strh r1, [r0]
    0xe3a0_2406, // mov  r2, #0x06000000  the video memory
    0xe3a0_440e, // mov  r4, #0x0e000000  the save memory
    0xe3a0_505a, // mov  r5, #0x5a
    0xe5c4_5000, // strb r5, [r4]
    0xe590_5130, // again: ldr r5, [r0, #0x130]  the buttons, 0 when held
    0xe315_0001, // tst  r5, #1
    0x03a0_50a5, // moveq r5, #0xa5
    0x05c4_5000, // strbeq r5, [r4]
    0xe5d4_3001, // ldrb r3, [r4, #1]
    0xe203_301f, // and  r3, r3, #0x1f
    0xe1c2_30b0, // strh r3, [r2]
    0xeaff_fff7, // b    again
];

/// The same on the DS, whose save is behind a wire: one byte at a time, a command first. The top
/// screen shows it. It only reads after it wrote: a game that never leaves the save chip alone is
/// never seen to have finished.
const DS_SAVE_PROGRAM: [u32; 50] = [
    0xe3a0_0301, // mov  r0, #0x04000000  the top screen's display
    0xe3a0_1c82, // mov  r1, #0x8200      both screens on, in their usual places
    0xe381_1003, // orr  r1, r1, #3
    0xe280_2c03, // add  r2, r0, #0x300
    0xe1c2_10b4, // strh r1, [r2, #4]
    0xe3a0_1801, // mov  r1, #0x10000     graphics, with no background: one colour
    0xe580_1000, // str  r1, [r0]
    0xe3a0_9405, // mov  r9, #0x05000000  the top screen's colours
    0xe280_7c02, // add  r7, r0, #0x200
    0xe3a0_1000, // mov  r1, #0
    0xe1c7_10b4, // strh r1, [r7, #4]     this processor has the card
    0xe280_6e1a, // add  r6, r0, #0x1a0   the wire
    0xe3a0_3ca0, // mov  r3, #0xa000      a last byte
    0xe283_4040, // add  r4, r3, #0x40    a byte that others follow
    0xe3a0_a05a, // mov  r10, #0x5a
    0xe1a0_8003, // write: mov r8, r3
    0xe3a0_1006, // mov  r1, #6           "I will write"
    0xeb00_0017, // bl   send
    0xe1a0_8004, // mov  r8, r4
    0xe3a0_1002, // mov  r1, #2           "write", at 0
    0xeb00_0014, // bl   send
    0xe3a0_1000, // mov  r1, #0
    0xeb00_0012, // bl   send
    0xeb00_0011, // bl   send
    0xe1a0_8003, // mov  r8, r3
    0xe1a0_100a, // mov  r1, r10
    0xeb00_000e, // bl   send
    0xe1a0_8004, // read: mov r8, r4
    0xe3a0_1003, // mov  r1, #3           "read", at 1
    0xeb00_000b, // bl   send
    0xe3a0_1000, // mov  r1, #0
    0xeb00_0009, // bl   send
    0xe3a0_1001, // mov  r1, #1
    0xeb00_0007, // bl   send
    0xe1a0_8003, // mov  r8, r3
    0xeb00_0005, // bl   send
    0xe1c9_50b0, // strh r5, [r9]
    0xe590_5130, // ldr  r5, [r0, #0x130] the buttons, 0 when held
    0xe315_0001, // tst  r5, #1
    0x03a0_a0a5, // moveq r10, #0xa5
    0x0aff_ffe5, // beq  write
    0xeaff_fffa, // b    the ldr
    0xe1c6_80b0, // send: strh r8, [r6]
    0xe1c6_10b2, // strh r1, [r6, #2]
    0xe1d6_50b0, // ldrh r5, [r6]
    0xe315_0080, // tst  r5, #0x80        still on its way
    0x1aff_fffc, // bne  the ldrh
    0xe1d6_50b2, // ldrh r5, [r6, #2]     what came back
    0xe205_501f, // and  r5, r5, #0x1f
    0xe12f_ff1e, // bx   lr
];

/// Writes 0x5A at the start of the save, and 0xA5 while A is held, on a flash chip: three bytes at
/// two places come before each.
const GBA_FLASH_PROGRAM: [u32; 19] = [
    0xe3a0_0301, // mov  r0, #0x04000000
    0xe3a0_440e, // mov  r4, #0x0e000000  the save memory
    0xe284_6c55, // add  r6, r4, #0x5500
    0xe286_6055, // add  r6, r6, #0x55
    0xe284_7c2a, // add  r7, r4, #0x2a00
    0xe287_70aa, // add  r7, r7, #0xaa
    0xe3a0_805a, // mov  r8, #0x5a
    0xe3a0_50aa, // write: mov r5, #0xaa
    0xe5c6_5000, // strb r5, [r6]
    0xe3a0_5055, // mov  r5, #0x55
    0xe5c7_5000, // strb r5, [r7]
    0xe3a0_50a0, // mov  r5, #0xa0        "write a byte"
    0xe5c6_5000, // strb r5, [r6]
    0xe5c4_8000, // strb r8, [r4]
    0xe590_5130, // again: ldr r5, [r0, #0x130]  the buttons, 0 when held
    0xe315_0001, // tst  r5, #1
    0x03a0_80a5, // moveq r8, #0xa5
    0x0aff_fff4, // beq  write
    0xeaff_fffa, // b    again
];

/// Counts at the start of its save, and never stops.
const GBA_RESTLESS_PROGRAM: [u32; 5] = [
    0xe3a0_440e, // mov  r4, #0x0e000000  the save memory
    0xe3a0_5000, // mov  r5, #0
    0xe285_5001, // again: add r5, r5, #1
    0xe5c4_5000, // strb r5, [r4]
    0xeaff_fffc, // b    again
];

/// Fills the DS's memory with noise, up to the other processor's program.
const DS_NOISE_PROGRAM: [u32; 12] = [
    0xe3a0_0402, // mov  r0, #0x02000000
    0xe280_0801, // add  r0, r0, #0x10000  after this program
    0xe3a0_178e, // mov  r1, #0x02380000
    0xe3a0_2001, // mov  r2, #1
    0xe022_2682, // eor  r2, r2, r2, lsl #13
    0xe022_28a2, // eor  r2, r2, r2, lsr #17
    0xe022_2282, // eor  r2, r2, r2, lsl #5
    0xe480_2004, // str  r2, [r0], #4
    0xe150_0001, // cmp  r0, r1
    0x1aff_fff9, // bne  the first eor
    FOREVER,
    0,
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

fn gba_rom_of(program: &[u32]) -> Vec<u8> {
    let mut rom = gba_rom();
    put(&mut rom, 0xc0, program);
    rom
}

fn gba_save_rom() -> Vec<u8> {
    gba_rom_of(&GBA_SAVE_PROGRAM)
}

/// melonDS gives a game it does not know 8 KB to save in, unless it looks like homebrew, as
/// [`ds_rom`] does.
fn ds_save_rom() -> Vec<u8> {
    let mut rom = ds_rom();
    rom.resize(0x10000, 0);
    rom[0x0c..0x10].copy_from_slice(b"ZZZZ");
    // What melonDS DS wants to see in a game: the checksum of the logo, which need not be there...
    rom[0x15c..0x15e].copy_from_slice(&0xcf56_u16.to_le_bytes());
    put(&mut rom, 0x20, &[0x8000, 0x0200_0020, 0x0200_0000, 0x100]);
    put(&mut rom, 0x30, &[0x9000, 0x0238_0000, 0x0238_0000, 0x04]);
    put(&mut rom, 0x80, &[0x10000, 0x4000]);
    // ... and the mark that a decrypted game begins with.
    put(&mut rom, 0x8000, &[0xe7ff_deff]);
    put(&mut rom, 0x8020, &DS_SAVE_PROGRAM);
    put(&mut rom, 0x9000, &[FOREVER]);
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

/// A game whose first pixel shows what it reads in its save.
struct Seen {
    engine: Engine<Reds>,
    reds: mpsc::Receiver<u8>,
    now: Instant,
}

struct Reds(mpsc::Sender<u8>);

impl Output for Reds {
    fn frame(&mut self, screens: Vec<Picture>) {
        let _ = self.0.send(screens[0].rgba[0] >> 3);
    }
    fn sound(&mut self, _: &[i16], _: f64) {}
    fn saved(&mut self, _: &[u8]) {}
    fn kept(&mut self, _: &Path) {}
    fn save_failed(&mut self, _: &io::Error) {}
}

impl Seen {
    fn from(setup: &Setup, beginning: Beginning) -> Seen {
        let (send, reds) = mpsc::channel();
        Seen {
            engine: Engine::load_from(setup.clone(), beginning, Reds(send)).unwrap(),
            reds,
            now: Instant::now(),
        }
    }

    /// Plays until a save is finished, with a tap on a button. Says what the game then sees of its save, and how the memory that is written
    /// to the disk begins.
    fn play(&mut self, tap: Option<Buttons>) -> (Option<u8>, Vec<u8>) {
        let seen = self.some_frames(320, tap);
        let memory = self.engine.core.save_memory().expect("a save memory");
        (seen, memory[..5].to_vec())
    }

    fn frames(&mut self, tap: Option<Buttons>) -> Option<u8> {
        self.some_frames(100, tap)
    }

    /// The tap is in the first five.
    fn some_frames(&mut self, count: u32, tap: Option<Buttons>) -> Option<u8> {
        let mut left = count;
        while left > 0 {
            let input = Input {
                buttons: tap.filter(|_| count - left < 5).unwrap_or_default(),
                stylus: None,
            };
            match self.engine.step(self.now, None, || input) {
                Some(wait) => self.now += wait,
                None => left -= 1,
            }
        }
        self.reds.try_iter().last()
    }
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
    let red = |letter: u8| Some(letter & 0x1f);
    for (name, rom, size) in [
        ("a.gba", gba_save_rom(), 32 << 10),
        ("a.nds", ds_save_rom(), 8 << 10),
    ] {
        let setup = with_pinned_core(&device, name, &rom);
        let has_save = |text: &[u8]| {
            let mut save = vec![0xff; size];
            save[1..5].copy_from_slice(text);
            std::fs::create_dir_all(setup.save.parent().unwrap()).unwrap();
            std::fs::write(&setup.save, save).unwrap();
        };
        has_save(b"then");
        let mut first = Seen::from(&setup, Beginning::Newest);
        assert_eq!(
            first.play(None),
            (red(b't'), b"\x5athen".to_vec()),
            "{name}"
        );
        let state = first.engine.state().unwrap();
        let system = crate::identify(&setup.game).unwrap().0;
        assert_eq!(first.engine.emulator(), crate::pinned(system));
        assert!(crate::is_of_pinned_format(system, &state.data), "{name}");
        drop(first);

        has_save(b"now!");
        let mut other = Seen::from(&setup, Beginning::Newest);
        assert_eq!(
            other.play(None),
            (red(b'n'), b"\x5anow!".to_vec()),
            "{name}"
        );
        drop(other);

        let mut again = Seen::from(&setup, Beginning::Snapshot(state));
        let (seen, memory) = again.play(None);
        assert_eq!(seen, red(b't'), "{name}");
        assert_eq!(memory, b"\x5athen", "{name}");
        assert_eq!(
            again.play(Some(Buttons::A)),
            (red(b't'), b"\xa5then".to_vec()),
            "{name}"
        );
        drop(again);
        let save = std::fs::read(&setup.save).unwrap();
        assert_eq!((save.len(), &save[..5]), (size, &b"\xa5then"[..]), "{name}");
        // The save it replaces comes from elsewhere: it is put aside.
        let kept = std::fs::read(setup.save.with_file_name("game.sav.kept-1")).unwrap();
        assert_eq!(kept[..5], *b"\x5anow!", "{name}");
        std::fs::remove_dir_all(setup.save.parent().unwrap()).unwrap();
    }
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn the_pinned_cores_finish_on_leaving_a_save_made_after_a_state() {
    let device = Device::new();
    for (name, rom, size) in [
        ("sram.gba", gba_save_rom(), 32 << 10),
        ("flash.gba", gba_rom_of(&GBA_FLASH_PROGRAM), 64 << 10),
        ("a.nds", ds_save_rom(), 8 << 10),
    ] {
        let setup = with_pinned_core(&device, name, &rom);
        let on_disk = |suffix: &str| {
            let path = setup.save.with_file_name(format!("game.sav{suffix}"));
            let save = std::fs::read(path).ok()?;
            assert_eq!(save.len(), size, "{name}");
            Some(save[0])
        };
        let mut first = Seen::from(&setup, Beginning::Newest);
        first.play(None);
        let state = first.engine.state().unwrap();
        drop(first);
        assert_eq!(on_disk(""), Some(0x5a), "{name}");

        let mut again = Seen::from(&setup, Beginning::Snapshot(state));
        again.some_frames(6, Some(Buttons::A));
        again.engine.flush(again.now).unwrap();
        assert_eq!(
            (on_disk(""), on_disk(UNSETTLED)),
            (Some(0x5a), Some(0xa5)),
            "{name}"
        );
        let left = again.engine.state().unwrap();
        let started = Instant::now();
        // The first time it has none to do it in: the program was killed, say.
        again.engine.finish_save(again.now, || false).unwrap();
        println!("{name}: there and back in {:?}", started.elapsed());
        drop(again);
        assert_eq!(on_disk(UNSETTLED), Some(0xa5), "{name}");

        let mut there = Seen::from(&setup, Beginning::Snapshot(left));
        assert!(there.engine.keeper.is_pending(), "{name}");
        let left = there.engine.state().unwrap();
        let started = Instant::now();
        there.engine.finish_save(there.now, LONG).unwrap();
        println!("{name}: finished in {:?}", started.elapsed());
        assert_eq!((on_disk(""), on_disk(UNSETTLED)), (Some(0xa5), None));
        assert!(there.reds.try_iter().next().is_none(), "a picture");
        let back = there.engine.state().unwrap();
        let differ = back.data.iter().zip(&left.data).filter(|(a, b)| a != b);
        assert_eq!(differ.count(), 0, "{name}");
        // And it plays on.
        assert_eq!(there.play(None).1[0], 0xa5, "{name}");
        drop(there);
        std::fs::remove_dir_all(setup.save.parent().unwrap()).unwrap();
    }
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn melonds_ds_finishes_at_the_next_start_a_save_cut_by_a_kill() {
    let device = Device::new();
    let setup = with_pinned_core(&device, "a.nds", &ds_save_rom());
    let beside = |suffix: &str| setup.save.with_file_name(format!("game.sav{suffix}"));
    let mut first = Seen::from(&setup, Beginning::Newest);
    first.some_frames(330, None);
    assert_eq!(std::fs::read(&setup.save).unwrap()[0], 0x5a);
    // A save, then a silence of a second and a half: long enough to be copied, no more.
    let started = Instant::now();
    first.some_frames(95, Some(Buttons::A));
    println!("95 frames, the state among them: {:?}", started.elapsed());
    first.engine.keeper.wait_for_the_disk();
    let left = ["", UNSETTLED, ".unsettled-state"].map(|suffix| {
        let path = beside(suffix);
        (std::fs::read(&path).unwrap(), path)
    });
    assert_eq!((left[0].0[0], left[1].0[0]), (0x5a, 0xa5));
    drop(first);
    std::fs::remove_dir_all(setup.save.parent().unwrap()).unwrap();
    std::fs::create_dir(setup.save.parent().unwrap()).unwrap();
    for (bytes, path) in left {
        std::fs::write(path, bytes).unwrap();
    }

    let started = Instant::now();
    let mut next = Seen::from(&setup, Beginning::Newest);
    println!("started, the save finished, in {:?}", started.elapsed());
    assert_eq!(std::fs::read(&setup.save).unwrap()[0], 0xa5);
    assert!(!beside(UNSETTLED).exists());
    // The game begins anew, with the whole save: it writes its own first byte over it.
    assert_eq!(next.engine.core.save_memory().unwrap()[0], 0xa5);
    assert_eq!(next.play(None).1[0], 0x5a);
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn melonds_ds_shows_that_a_game_writes_the_bytes_that_are_there() {
    // Writes 0xA5 once, then at one place after another while A is held.
    let mut rom = ds_save_rom();
    for (word, instruction) in [
        (14, 0xe3a0_a0a5), // mov  r10, #0xa5
        (21, 0xe1a0_100b), // mov  r1, r11
        (39, 0x028b_b001), // addeq r11, r11, #1
    ] {
        put(&mut rom, 0x8020 + 4 * word, &[instruction]);
    }
    let device = Device::new();
    let setup = with_pinned_core(&device, "a.nds", &rom);
    // Only the first of them changes anything.
    let mut before = vec![0xa5; 8 << 10];
    before[0] = 0;
    std::fs::create_dir_all(setup.save.parent().unwrap()).unwrap();
    std::fs::write(&setup.save, &before).unwrap();
    let mut game = Seen::from(&setup, Beginning::Newest);
    for _ in 0..100 {
        game.some_frames(5, Some(Buttons::A));
    }
    assert_eq!(game.engine.core.save_memory().unwrap()[0], 0xa5);
    assert!(std::fs::read(&setup.save).unwrap() == before);
    game.some_frames(380, None);
    assert!(std::fs::read(&setup.save).unwrap() == [0xa5; 8 << 10]);
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn a_gba_game_that_never_stops_writing_after_a_state_has_its_save_copied() {
    let device = Device::new();
    let setup = with_pinned_core(&device, "a.gba", &gba_rom_of(&GBA_RESTLESS_PROGRAM));
    let mut first = Seen::from(&setup, Beginning::Newest);
    first.play(None);
    let state = first.engine.state().unwrap();
    drop(first);
    std::fs::remove_dir_all(setup.save.parent().unwrap()).unwrap();

    let mut again = Seen::from(&setup, Beginning::Snapshot(state));
    let unsettled = setup.save.with_file_name(format!("game.sav{UNSETTLED}"));
    for _ in 0..5 {
        again.frames(None);
    }
    assert!(!unsettled.exists());
    again.frames(None);
    again.frames(None);
    assert!(unsettled.exists());
    again.engine.finish_save(again.now, LONG).unwrap();
    drop(again);
    assert!(!setup.save.exists(), "it never finished one");
}

#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn mgba_puts_an_unfinished_save_aside_at_the_size_of_the_games_saves() {
    let device = Device::new();
    let setup = with_pinned_core(&device, "a.gba", &gba_save_rom());
    let mut first = Seen::from(&setup, Beginning::Newest);
    // Before it runs, the core says 128 KB for every game.
    assert_eq!(first.engine.core.save_memory().unwrap().len(), 128 << 10);
    first.play(None);
    let state = first.engine.state().unwrap();
    drop(first);
    let half = vec![7; 32 << 10];
    let beside = |suffix: &str| {
        let name = format!("game.sav{suffix}");
        setup.save.with_file_name(name)
    };
    std::fs::write(beside(UNSETTLED), &half).unwrap();
    let mut again = Seen::from(&setup, Beginning::Snapshot(state));
    again.play(None);
    drop(again);
    let finished = std::fs::read(&setup.save).unwrap();
    assert_eq!(finished.len(), half.len());
    assert!(std::fs::read(beside(".kept-1")).unwrap() == finished);
    assert!(std::fs::read(beside(".kept-2")).unwrap() == half);
    assert!(!beside(".kept-3").exists());
}

/// No real game is here to be measured. The first figure is the least a state can take, the second
/// what it takes when nothing in the console's memory can be compressed.
#[test]
#[ignore = "needs the pinned cores: tools/fetch-cores.sh"]
fn how_much_a_ds_state_takes_once_compressed() {
    let mut noise = ds_rom();
    put(&mut noise, 0x200, &DS_NOISE_PROGRAM);
    let device = Device::new();
    let [least, most] = [("a.nds", ds_rom()), ("noise.nds", noise)].map(|(name, rom)| {
        let setup = with_pinned_core(&device, name, &rom);
        let mut game = Seen::from(&setup, Beginning::Newest);
        for _ in 0..4 {
            let _ = game.frames(None);
        }
        let state = game.engine.state().unwrap().data;
        // As the timeline writes it.
        let options = SimpleFileOptions::default().compression_level(Some(1));
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("snapshot.state", options).unwrap();
        zip.write_all(&state).unwrap();
        let packed = zip.finish().unwrap().into_inner().len();
        println!("{name}: {} bytes, {packed} once compressed", state.len());
        packed
    });
    // The program fills 3.5 of the console's 4 MB; the rest of the state is mostly empty.
    assert!(least < 1 << 20, "{least}");
    assert!((3 << 20..5 << 20).contains(&most), "{most}");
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
