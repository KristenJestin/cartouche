//! A libretro core that plays a script instead of a game.
//!
//! The "game" is text, one `key=value` per line:
//!
//! - `save=N`: N bytes of save memory, 0xFF at first;
//! - `room=N`: until the first frame, or a state, says how much that is, the save memory is N bytes,
//!   as mGBA's is before it knows the game;
//! - `write=A-B`: from frame A to frame B, every frame writes one more byte of a save,
//!   over and over, with another value each time; `write=held`: so does every frame with a button
//!   held;
//! - `quiet=A-B`, as many times as wanted: from frame A to frame B, it writes nothing all the same;
//! - `same=A-B`: from frame A to frame B, it writes the very bytes that are there: only the save
//!   chip shows it;
//! - `screen=gba|ds`, `format=565|8888`: the picture. The DS one is red above and blue below;
//! - `picture=scene`: instead, a little landscape, and cards on the DS's touch screen;
//! - `state=without-save`: a state leaves the save memory alone, as mGBA's does until the game
//!   writes, when `Core::load_state` finds no save in it;
//! - `chip=hidden`: the states of a `.nds` do not show the save chip, as those of melonDS do;
//! - `load=refuse`: no state loads; `load=slow`: one takes a while; `state=refuse`: none is made;
//! - `pitch=N`: how many bytes the picture says its rows are apart;
//! - `ask=a,b`: options to ask the frontend for;
//! - `refuse`: the game is not accepted; `refuse=N`: from the Nth time it is loaded, by `log.txt`.
//!
//! What happens to it is written in `log.txt`, in the save folder, one line per event.

#![allow(clippy::missing_safety_doc)]

use std::ffi::{CStr, CString, c_char, c_uint, c_void};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

type Environment = unsafe extern "C" fn(c_uint, *mut c_void) -> bool;
type VideoRefresh = unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize);
type AudioBatch = unsafe extern "C" fn(*const i16, usize) -> usize;
type InputState = unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16;

struct Fake {
    environment: Environment,
    video: Option<VideoRefresh>,
    batch: Option<AudioBatch>,
    input: Option<InputState>,
    log: Option<PathBuf>,
    save: Vec<u8>,
    /// The size of the save, while the memory is still larger.
    real_size: Option<usize>,
    write: std::ops::Range<u32>,
    write_held: bool,
    quiet: Vec<std::ops::Range<u32>>,
    same: std::ops::Range<u32>,
    /// The save chip after the last write, in a state of a `.nds`.
    chip: [u8; CHIP],
    chip_is_hidden: bool,
    /// Whether states look like melonDS's: see [`Fake::layout`].
    is_nds: bool,
    refuses_states: bool,
    loads_slowly: bool,
    makes_states: bool,
    ds: bool,
    wide: bool,
    scene: bool,
    state_has_save: bool,
    pitch: usize,
    frame: u32,
    last_input: [i16; 4],
}

/// Where a state of melonDS's says how long the save is, were the cartridge its only section.
const LENGTH: usize = 55;
/// How much it says of the save chip, after the save.
const CHIP: usize = 19;

static FAKE: Mutex<Option<Fake>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Fake) -> T) -> T {
    f(FAKE
        .lock()
        .unwrap()
        .as_mut()
        .expect("retro_set_environment came first"))
}

impl Fake {
    fn log(&self, line: &str) {
        let Some(path) = &self.log else { return };
        let mut options = std::fs::OpenOptions::new();
        let mut file = options.create(true).append(true).open(path).unwrap();
        writeln!(file, "{line}").unwrap();
    }

    /// Where the frame and the save are in a state, and how long it is.
    fn layout(&self) -> (usize, usize, usize) {
        let save = self.save.len();
        if self.is_nds {
            (32, LENGTH + 4, LENGTH + 4 + save + CHIP)
        } else {
            (0, 4, 4 + save)
        }
    }

    fn know_the_size(&mut self) {
        if let Some(size) = self.real_size.take() {
            self.save.truncate(size);
        }
    }

    unsafe fn folder(&self, command: c_uint) -> PathBuf {
        let mut path: *const c_char = std::ptr::null();
        unsafe {
            assert!((self.environment)(command, (&raw mut path).cast()));
            PathBuf::from(CStr::from_ptr(path).to_str().unwrap())
        }
    }

    unsafe fn option(&self, key: &str) -> String {
        let key = CString::new(key).unwrap();
        let mut variable: [*const c_char; 2] = [key.as_ptr(), std::ptr::null()];
        unsafe {
            if !(self.environment)(15, variable.as_mut_ptr().cast()) {
                return "(none)".into();
            }
            CStr::from_ptr(variable[1]).to_str().unwrap().into()
        }
    }
}

#[repr(C)]
pub struct SystemInfo {
    name: *const c_char,
    version: *const c_char,
    extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}

#[repr(C)]
pub struct GameInfo {
    path: *const c_char,
    data: *const u8,
    size: usize,
    meta: *const c_char,
}

#[repr(C)]
pub struct AvInfo {
    geometry: [c_uint; 4],
    aspect_ratio: f32,
    fps: f64,
    sample_rate: f64,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_get_system_info(info: *mut SystemInfo) {
    unsafe {
        *info = SystemInfo {
            name: c"Fake core".as_ptr(),
            version: c"2.0".as_ptr(),
            extensions: c"gba|nds".as_ptr(),
            need_fullpath: false,
            block_extract: false,
        };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_environment(environment: Environment) {
    *FAKE.lock().unwrap() = Some(Fake {
        environment,
        video: None,
        batch: None,
        input: None,
        log: None,
        save: Vec::new(),
        real_size: None,
        write: 0..0,
        write_held: false,
        quiet: Vec::new(),
        same: 0..0,
        chip: [0; CHIP],
        chip_is_hidden: false,
        is_nds: false,
        refuses_states: false,
        loads_slowly: false,
        makes_states: true,
        ds: false,
        wide: false,
        scene: false,
        state_has_save: true,
        pitch: 0,
        frame: 0,
        last_input: [0; 4],
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_init() {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_video_refresh(f: VideoRefresh) {
    with(|fake| fake.video = Some(f));
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_audio_sample(_: unsafe extern "C" fn(i16, i16)) {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_audio_sample_batch(f: AudioBatch) {
    with(|fake| fake.batch = Some(f));
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_input_poll(_: unsafe extern "C" fn()) {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_input_state(f: InputState) {
    with(|fake| fake.input = Some(f));
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_controller_port_device(_: c_uint, _: c_uint) {}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_load_game(info: *const GameInfo) -> bool {
    let script = unsafe { std::slice::from_raw_parts((*info).data, (*info).size) };
    let script = std::str::from_utf8(script).unwrap();
    with(|fake| unsafe {
        fake.log = Some(fake.folder(31).join("log.txt"));
        fake.log(&format!(
            "load {}",
            CStr::from_ptr((*info).path).to_str().unwrap()
        ));
        let path = CStr::from_ptr((*info).path).to_str().unwrap();
        fake.is_nds = path.ends_with(".nds");
        let system = std::fs::read_dir(fake.folder(9)).unwrap().count();
        fake.log(&format!("system folder holds {system}"));
        for line in script.lines() {
            match line.split_once('=').unwrap_or((line, "")) {
                ("save", n) => fake.save = vec![0xff; n.parse().unwrap()],
                ("room", n) => {
                    fake.real_size = Some(fake.save.len());
                    fake.save.resize(n.parse().unwrap(), 0xff);
                }
                ("write", "held") => fake.write_held = true,
                (key @ ("write" | "quiet" | "same"), range) => {
                    let (from, to) = range.split_once('-').unwrap();
                    let range = from.parse().unwrap()..to.parse().unwrap();
                    match key {
                        "write" => fake.write = range,
                        "same" => fake.same = range,
                        _ => fake.quiet.push(range),
                    }
                }
                ("chip", _) => fake.chip_is_hidden = true,
                ("load", "slow") => fake.loads_slowly = true,
                ("load", _) => fake.refuses_states = true,
                ("screen", screen) => fake.ds = screen == "ds",
                ("format", format) => {
                    fake.wide = format == "8888";
                    let mut id: c_uint = if fake.wide { 1 } else { 2 };
                    assert!((fake.environment)(10, (&raw mut id).cast()));
                }
                ("picture", what) => fake.scene = what == "scene",
                ("state", "refuse") => fake.makes_states = false,
                ("state", what) => fake.state_has_save = what != "without-save",
                ("pitch", n) => fake.pitch = n.parse().unwrap(),
                ("ask", keys) => {
                    for key in keys.split(',') {
                        fake.log(&format!("option {key}={}", fake.option(key)));
                    }
                }
                ("refuse", "") => return false,
                ("refuse", n) => {
                    let log = std::fs::read_to_string(fake.log.as_ref().unwrap()).unwrap();
                    let loads = log.lines().filter(|l| l.starts_with("load ")).count();
                    if loads >= n.parse().unwrap() {
                        return false;
                    }
                }
                _ => panic!("unknown line in the script: {line}"),
            }
        }
        true
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_get_system_av_info(info: *mut AvInfo) {
    unsafe {
        *info = AvInfo {
            geometry: [240, 160, 256, 384],
            aspect_ratio: 0.0,
            fps: 60.0,
            sample_rate: 30_000.0,
        };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_run() {
    with(|fake| unsafe {
        fake.know_the_size();
        let ask = fake.input.unwrap();
        let is_quiet = fake.quiet.iter().any(|range| range.contains(&fake.frame));
        let writes = fake.write.contains(&fake.frame) && !is_quiet;
        let writes = writes || fake.write_held && ask(0, 1, 0, 256) != 0;
        if writes || fake.same.contains(&fake.frame) {
            fake.chip[4..8].copy_from_slice(&fake.frame.to_le_bytes());
        }
        if writes {
            let since = (fake.frame - fake.write.start) as usize;
            let (pass, at) = (since / fake.save.len(), since % fake.save.len());
            fake.save[at] = 0x5a ^ pass as u8;
        }

        let input = [
            ask(0, 1, 0, 256),
            ask(0, 6, 0, 0),
            ask(0, 6, 0, 1),
            ask(0, 6, 0, 2),
        ];
        if input != fake.last_input {
            fake.last_input = input;
            let [buttons, x, y, pressed] = input;
            fake.log(&format!("input {buttons} pointer {x} {y} {pressed}"));
        }

        let mut wanted: c_uint = 3;
        assert!((fake.environment)(47 | 0x10000, (&raw mut wanted).cast()));
        let (width, height) = if fake.ds { (256, 384) } else { (240, 160) };
        let pitch = |row: usize| if fake.pitch > 0 { fake.pitch } else { row };
        if wanted & 1 == 0 {
            fake.log(&format!("frame {} not drawn", fake.frame));
        } else if fake.scene {
            let at = |i: u32| scene(fake.ds, i % 256, i / 256, fake.frame);
            // RGB565, whatever the script asked for.
            let pixels: Vec<u16> = (0..256 * height).map(at).collect();
            fake.video.unwrap()(pixels.as_ptr().cast(), width, height, 256 * 2);
        } else if fake.wide {
            let color = |row| {
                if row < height / 2 {
                    0x00ff_0000u32
                } else {
                    0x0000_00ff
                }
            };
            let pixels: Vec<u32> = (0..height).flat_map(|row| vec![color(row); 256]).collect();
            fake.video.unwrap()(pixels.as_ptr().cast(), width, height, pitch(256 * 4));
        } else {
            let color = |row| if row < height / 2 { 0xf800u16 } else { 0x001f };
            let pixels: Vec<u16> = (0..height).flat_map(|row| vec![color(row); 256]).collect();
            fake.video.unwrap()(pixels.as_ptr().cast(), width, height, pitch(256 * 2));
        }
        if wanted & 2 != 0 {
            let samples = [7i16; 1000];
            assert_eq!(fake.batch.unwrap()(samples.as_ptr(), 500), 500);
        }
        fake.frame += 1;
    });
}

/// What is at a pixel: edges, single pixels and something that moves, to see that they stay sharp.
fn scene(ds: bool, x: u32, y: u32, frame: u32) -> u16 {
    let within = |left: u32, top: u32, width: u32, height: u32| {
        (left..left + width).contains(&x) && (top..top + height).contains(&y)
    };
    if ds && y >= 192 {
        return match () {
            () if within(16, 216, 104, 60) => 0x89c7,
            () if within(136, 216, 104, 60) => 0x5c79,
            () if within(16, 288, 104, 60) => 0x32e8,
            () if within(136, 288, 104, 60) => 0xcd91,
            () if within(16, 358, 224, 18) => 0xf75b,
            () if y.is_multiple_of(4) => 0x29aa,
            () => 0x1928,
        };
    }
    let walk = 24 + frame / 2 % 180;
    let tree = x % 48 >= 32 && (x / 48 + y / 40).is_multiple_of(3);
    match () {
        () if within(walk, 82, 10, 6) => 0xe289,
        () if within(walk + 2, 88, 6, 4) => 0xf6f6,
        () if within(walk + 1, 92, 8, 8) => 0x29ac,
        () if within(88, 36, 48, 16) => 0x89c7,
        () if within(108, 60, 8, 12) => 0x4945,
        () if within(92, 52, 40, 20) => 0xe6d6,
        () if (80..112).contains(&y) && (x * 7 + y * 13).is_multiple_of(61) => 0xb50f,
        () if (80..112).contains(&y) => 0xcd91,
        () if within(64, 124, 80, 28) && (x / 6 + y).is_multiple_of(11) => 0x5c79,
        () if within(64, 124, 80, 28) => 0x3b74,
        () if tree && y % 40 < 14 => 0x2246,
        () if tree && y % 40 < 18 && x % 48 >= 38 && x % 48 < 42 => 0x5a05,
        () if (x / 16 + y / 16).is_multiple_of(2) => 0x4beb,
        () => 0x4349,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_reset() {
    with(|fake| {
        fake.frame = 0;
        fake.log("reset");
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_serialize_size() -> usize {
    with(|fake| fake.layout().2)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_serialize(data: *mut u8, size: usize) -> bool {
    with(|fake| {
        let data = unsafe { std::slice::from_raw_parts_mut(data, size) };
        let (frame, save, length) = fake.layout();
        let after = save + fake.save.len();
        if fake.is_nds {
            // The first line of the state, then that of the cartridge.
            data[..4].copy_from_slice(b"MELN");
            data[4] = 14;
            data[8..12].copy_from_slice(&(length as u32).to_le_bytes());
            data[16..20].copy_from_slice(if fake.chip_is_hidden {
                b"----"
            } else {
                b"NDCS"
            });
            data[20..24].copy_from_slice(&(length as u32 - 16).to_le_bytes());
            data[LENGTH..save].copy_from_slice(&(fake.save.len() as u32).to_le_bytes());
            data[after..].copy_from_slice(&fake.chip);
        }
        data[frame..frame + 4].copy_from_slice(&fake.frame.to_le_bytes());
        data[save..after].copy_from_slice(&fake.save);
        fake.makes_states
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_unserialize(data: *const u8, size: usize) -> bool {
    with(|fake| {
        let data = unsafe { std::slice::from_raw_parts(data, size) };
        if fake.loads_slowly {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        fake.know_the_size();
        let (frame, save, length) = fake.layout();
        if fake.refuses_states || size != length {
            // Refused halfway, as an emulator that finds the damage while it loads.
            fake.save.fill(0xbd);
            return false;
        }
        fake.frame = u32::from_le_bytes(data[frame..frame + 4].try_into().unwrap());
        let after = save + fake.save.len();
        if fake.state_has_save {
            fake.save.copy_from_slice(&data[save..after]);
        }
        if fake.is_nds {
            fake.chip.copy_from_slice(&data[after..]);
        }
        fake.log(&format!("back to frame {}", fake.frame));
        true
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_memory_data(id: c_uint) -> *mut u8 {
    with(|fake| match id {
        0 if !fake.save.is_empty() => fake.save.as_mut_ptr(),
        _ => std::ptr::null_mut(),
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_memory_size(id: c_uint) -> usize {
    with(|fake| if id == 0 { fake.save.len() } else { 0 })
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_unload_game() {
    with(|fake| fake.log("unload"));
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_deinit() {
    with(|fake| fake.log("deinit"));
    *FAKE.lock().unwrap() = None;
}
