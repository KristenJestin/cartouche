//! The one place that talks to the emulators: libretro cores, loaded at run time through their C
//! interface (<https://docs.libretro.com/development/cores/developing-cores/>).
//!
//! A core is full of global state and its callbacks carry no pointer of ours. So there is one core
//! at a time in the program ([`PLAYING`]), it stays on the thread that loaded it, and what the
//! callbacks need waits for them in that thread's [`HOST`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::ffi::{CStr, CString, c_char, c_uint, c_void};
use std::io;
use std::marker::PhantomData;
use std::ops::{BitOr, BitOrAssign, Range};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use libloading::Library;

use crate::game::Game;
use crate::{Error, State, System};

/// Buttons held down. The GBA has no X nor Y.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Buttons(u16);

impl Buttons {
    // The bits are libretro's, so that a set is handed over as it is.
    pub const B: Buttons = Buttons(1 << 0);
    pub const Y: Buttons = Buttons(1 << 1);
    pub const SELECT: Buttons = Buttons(1 << 2);
    pub const START: Buttons = Buttons(1 << 3);
    pub const UP: Buttons = Buttons(1 << 4);
    pub const DOWN: Buttons = Buttons(1 << 5);
    pub const LEFT: Buttons = Buttons(1 << 6);
    pub const RIGHT: Buttons = Buttons(1 << 7);
    pub const A: Buttons = Buttons(1 << 8);
    pub const X: Buttons = Buttons(1 << 9);
    pub const L: Buttons = Buttons(1 << 10);
    pub const R: Buttons = Buttons(1 << 11);
}

impl BitOr for Buttons {
    type Output = Buttons;
    fn bitor(self, other: Buttons) -> Buttons {
        Buttons(self.0 | other.0)
    }
}

impl BitOrAssign for Buttons {
    fn bitor_assign(&mut self, other: Buttons) {
        self.0 |= other.0;
    }
}

/// What the player does during one frame.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Input {
    pub buttons: Buttons,
    /// The stylus, in pixels of the DS's bottom screen.
    pub stylus: Option<(u8, u8)>,
}

/// One screen's picture: rows from the top, four bytes per pixel, red, green, blue and 255.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What one frame of the game gave.
#[derive(Default)]
pub(crate) struct Played {
    /// Empty when the frame was not drawn, or is the same as the one before.
    pub screens: Vec<Picture>,
    /// Left, right, left, right...
    pub sound: Vec<i16>,
}

const DS_WIDTH: usize = 256;
const DS_SCREEN: usize = 192;

/// The player never chooses any of this: melonDS DS runs with its built-in system files, starts
/// the game directly and draws in software on a thread of its own. The two screens come one above
/// the other without a gap, the stylus as a pointer over them, and the clock is the device's.
///
/// There is no online play, so the core sets up no network. It still loads the system's packet
/// capture library, where there is one, and lists the network devices: no option stops that, the
/// core does it before it reads any.
pub(crate) const DS_OPTIONS: [(&CStr, &CStr); 14] = [
    (c"melonds_console_mode", c"ds"),
    (c"melonds_sysfile_mode", c"builtin"),
    (c"melonds_boot_mode", c"direct"),
    (c"melonds_render_mode", c"software"),
    (c"melonds_threaded_renderer", c"enabled"),
    (c"melonds_jit_enable", c"enabled"),
    (c"melonds_number_of_screen_layouts", c"1"),
    (c"melonds_screen_layout1", c"top-bottom"),
    (c"melonds_screen_gap", c"0"),
    (c"melonds_touch_mode", c"touch"),
    (c"melonds_show_cursor", c"disabled"),
    (c"melonds_show_current_layout", c"disabled"),
    (c"melonds_start_time_mode", c"real"),
    (c"melonds_network_mode", c"disabled"),
];

#[repr(C)]
struct SystemInfo {
    name: *const c_char,
    version: *const c_char,
    extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}

#[repr(C)]
struct GameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}

/// `retro_system_av_info`, its two structures in one.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AvInfo {
    base_width: c_uint,
    base_height: c_uint,
    max_width: c_uint,
    max_height: c_uint,
    aspect_ratio: f32,
    timing: Timing,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Timing {
    /// Frames per second of the game at its own speed.
    pub fps: f64,
    /// Sound samples per second, at that speed.
    pub sample_rate: f64,
}

#[repr(C)]
struct Variable {
    key: *const c_char,
    value: *const c_char,
}

type Environment = unsafe extern "C" fn(c_uint, *mut c_void) -> bool;
type VideoRefresh = unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize);
type AudioSample = unsafe extern "C" fn(i16, i16);
type AudioBatch = unsafe extern "C" fn(*const i16, usize) -> usize;
type InputPoll = unsafe extern "C" fn();
type InputState = unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16;

/// Declares the functions of a core, and how to find them all in its library.
macro_rules! functions {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Functions { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }

        impl Functions {
            /// Safety: `library` is a libretro core, and outlives what is returned.
            unsafe fn of(library: &Library) -> Result<Functions, libloading::Error> {
                Ok(Functions {
                    $($name: *unsafe { library.get(stringify!($name))? },)*
                })
            }
        }
    };
}

functions! {
    retro_set_environment: fn(Environment);
    retro_set_video_refresh: fn(VideoRefresh);
    retro_set_audio_sample: fn(AudioSample);
    retro_set_audio_sample_batch: fn(AudioBatch);
    retro_set_input_poll: fn(InputPoll);
    retro_set_input_state: fn(InputState);
    retro_set_controller_port_device: fn(c_uint, c_uint);
    retro_get_system_info: fn(*mut SystemInfo);
    retro_get_system_av_info: fn(*mut AvInfo);
    retro_init: fn();
    retro_deinit: fn();
    retro_load_game: fn(*const GameInfo) -> bool;
    retro_unload_game: fn();
    retro_run: fn();
    retro_reset: fn();
    retro_serialize_size: fn() -> usize;
    retro_serialize: fn(*mut c_void, usize) -> bool;
    retro_unserialize: fn(*const c_void, usize) -> bool;
    retro_get_memory_data: fn(c_uint) -> *mut c_void;
    retro_get_memory_size: fn(c_uint) -> usize;
}

const MEMORY_SAVE: c_uint = 0;
const DEVICE_JOYPAD: c_uint = 1;
const DEVICE_POINTER: c_uint = 6;
const JOYPAD_MASK: c_uint = 256;

const EXPERIMENTAL: c_uint = 0x10000;
const GET_CAN_DUPE: c_uint = 3;
const GET_SYSTEM_DIRECTORY: c_uint = 9;
const SET_PIXEL_FORMAT: c_uint = 10;
const GET_VARIABLE: c_uint = 15;
const SET_VARIABLES: c_uint = 16;
const GET_VARIABLE_UPDATE: c_uint = 17;
const GET_INPUT_DEVICE_CAPABILITIES: c_uint = 24;
const GET_SAVE_DIRECTORY: c_uint = 31;
const SET_SYSTEM_AV_INFO: c_uint = 32;
const SET_GEOMETRY: c_uint = 37;
const GET_AUDIO_VIDEO_ENABLE: c_uint = 47 | EXPERIMENTAL;
const GET_INPUT_BITMASKS: c_uint = 51 | EXPERIMENTAL;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Format {
    Xrgb8888,
    Rgb565,
}

/// What the callbacks of the running core read and fill.
struct Host {
    system: System,
    system_folder: CString,
    save_folder: CString,
    format: Format,
    timing: Timing,
    draw: bool,
    input: Input,
    played: Played,
    /// Memory to write the next pictures in.
    spare: Vec<Vec<u8>>,
    /// The options the core has, with the values each can take, and those of ours it has read.
    /// Only the tests look at them, but they are noted in every build, so that the tests run what
    /// the player does.
    offered: Vec<(String, String)>,
    read: Vec<&'static CStr>,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

/// Runs `f` on the host. `None` on a thread of the core's own, which has nothing to ask.
fn with_host<T>(f: impl FnOnce(&mut Host) -> T) -> Option<T> {
    HOST.with_borrow_mut(|host| host.as_mut().map(f))
}

/// Everything not answered here is refused: a graphics context, a log, rumble... The core then
/// does without.
unsafe extern "C" fn environment(command: c_uint, data: *mut c_void) -> bool {
    // Safety, for the whole function: libretro says what `data` points to for each command.
    with_host(|host| unsafe {
        match command {
            GET_CAN_DUPE => *data.cast::<bool>() = true,
            GET_SYSTEM_DIRECTORY => *data.cast::<*const c_char>() = host.system_folder.as_ptr(),
            GET_SAVE_DIRECTORY => *data.cast::<*const c_char>() = host.save_folder.as_ptr(),
            SET_PIXEL_FORMAT => match *data.cast::<c_uint>() {
                1 => host.format = Format::Xrgb8888,
                2 => host.format = Format::Rgb565,
                _ => return false,
            },
            GET_VARIABLE => {
                let variable = &mut *data.cast::<Variable>();
                let key = CStr::from_ptr(variable.key);
                let ours = DS_OPTIONS.iter().find(|(k, _)| *k == key);
                let Some((key, value)) = ours.filter(|_| host.system == System::Ds) else {
                    return false;
                };
                variable.value = value.as_ptr();
                if !host.read.contains(key) {
                    host.read.push(key);
                }
            }
            // melonDS DS reads the options it is given only when this is answered.
            SET_VARIABLES => {
                let text = |p| CStr::from_ptr(p).to_string_lossy().into_owned();
                let mut next = data.cast::<Variable>().cast_const();
                while !(*next).key.is_null() {
                    host.offered.push((text((*next).key), text((*next).value)));
                    next = next.add(1);
                }
            }
            GET_VARIABLE_UPDATE => *data.cast::<bool>() = false,
            GET_INPUT_DEVICE_CAPABILITIES => {
                *data.cast::<u64>() = 1 << DEVICE_JOYPAD | 1 << DEVICE_POINTER;
            }
            SET_SYSTEM_AV_INFO => host.timing = (*data.cast::<AvInfo>()).timing,
            // Each picture carries its size.
            SET_GEOMETRY => {}
            // Bit 0: the picture is wanted. Bit 1: the sound is. A core may only be asking whether
            // it can ask.
            GET_AUDIO_VIDEO_ENABLE if !data.is_null() => {
                *data.cast::<c_uint>() = 0b10 | c_uint::from(host.draw);
            }
            GET_AUDIO_VIDEO_ENABLE | GET_INPUT_BITMASKS => {}
            _ => return false,
        }
        true
    })
    .unwrap_or(false)
}

/// Bytes per pixel, unless the rows are too short for any. mGBA may announce XRGB8888 and send RGB565, as its Android build did: a row too
/// short for four bytes per pixel has two.
fn pixel_size(format: Format, pitch: usize, width: usize) -> Option<usize> {
    if format == Format::Xrgb8888 && pitch >= width * 4 {
        Some(4)
    } else {
        (pitch >= width * 2).then_some(2)
    }
}

/// Rows `first..first + height` of a core's frame, as a picture written in `rgba`.
fn picture(
    mut rgba: Vec<u8>,
    data: &[u8],
    pitch: usize,
    width: usize,
    first: usize,
    height: usize,
    size: usize,
) -> Picture {
    rgba.clear();
    rgba.reserve_exact(width * height * 4);
    for row in data.chunks(pitch).skip(first).take(height) {
        let row = &row[..width * size];
        if size == 4 {
            for p in row.as_chunks().0 {
                let p = u32::from_ne_bytes(*p);
                rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
            }
        } else {
            for p in row.as_chunks().0 {
                let p = u16::from_ne_bytes(*p);
                let (r, g, b) = ((p >> 11) as u8, (p >> 5) as u8 & 0x3f, p as u8 & 0x1f);
                // The high bits again in the low ones, so that full white stays full white.
                rgba.extend_from_slice(&[r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2, 255]);
            }
        }
    }
    Picture {
        width: width as u32,
        height: height as u32,
        rgba,
    }
}

unsafe extern "C" fn video_refresh(
    data: *const c_void,
    width: c_uint,
    height: c_uint,
    pitch: usize,
) {
    let (width, height) = (width as usize, height as usize);
    if data.is_null() || width == 0 || height == 0 {
        return;
    }
    with_host(|host| {
        // A core that ignores GET_AUDIO_VIDEO_ENABLE draws anyway.
        if !host.draw {
            return;
        }
        // A panic must not cross back into the core: it would end the program there and then,
        // before the save is written.
        let Some(pixel) = pixel_size(host.format, pitch, width) else {
            return;
        };
        let system = host.system;
        // Safety: the core gives `height` rows `pitch` bytes apart. The last one may stop at its
        // last pixel.
        let size = pitch * (height - 1) + width * pixel;
        let data = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) };
        let spare = &mut host.spare;
        let mut part = |first, height| {
            let memory = spare.pop().unwrap_or_default();
            picture(memory, data, pitch, width, first, height, pixel)
        };
        host.played.screens = if system == System::Ds && (width, height) == (DS_WIDTH, 384) {
            vec![part(0, DS_SCREEN), part(DS_SCREEN, DS_SCREEN)]
        } else {
            vec![part(0, height)]
        };
    });
}

unsafe extern "C" fn audio_sample(left: i16, right: i16) {
    with_host(|host| host.played.sound.extend_from_slice(&[left, right]));
}

unsafe extern "C" fn audio_batch(data: *const i16, frames: usize) -> usize {
    if !data.is_null() {
        // Safety: the core gives `frames` pairs of samples.
        let samples = unsafe { std::slice::from_raw_parts(data, frames * 2) };
        with_host(|host| host.played.sound.extend_from_slice(samples));
    }
    frames
}

unsafe extern "C" fn input_poll() {}

unsafe extern "C" fn input_state(port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
    if port != 0 || index != 0 {
        return 0;
    }
    with_host(|host| match (device, id) {
        (DEVICE_JOYPAD, JOYPAD_MASK) => host.input.buttons.0 as i16,
        (DEVICE_JOYPAD, 0..16) => (host.input.buttons.0 >> id & 1) as i16,
        (DEVICE_POINTER, _) => host.input.stylus.map_or(0, |(x, y)| pointer(x, y, id)),
        _ => 0,
    })
    .unwrap_or(0)
}

/// The stylus as libretro's pointer: from -32767 to 32767 over the whole picture, whose lower half
/// is the bottom screen.
fn pointer(x: u8, y: u8, id: c_uint) -> i16 {
    let across = |pixel: usize, size: usize| {
        (((pixel as f32 + 0.5) / size as f32 * 2.0 - 1.0) * 32767.0) as i16
    };
    let y = usize::from(y).min(DS_SCREEN - 1);
    match id {
        0 => across(usize::from(x), DS_WIDTH),
        1 => across(DS_SCREEN + y, 2 * DS_SCREEN),
        // Pressed, and how many fingers.
        2 | 3 => 1,
        _ => 0,
    }
}

static PLAYING: AtomicBool = AtomicBool::new(false);

/// The right to have a core, given back when dropped.
struct Turn;

impl Turn {
    fn take() -> Result<Turn, Error> {
        if PLAYING.swap(true, Ordering::Acquire) {
            return Err(Error::AlreadyPlaying);
        }
        Ok(Turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        PLAYING.store(false, Ordering::Release);
    }
}

/// A core with its game loaded. Dropping it unloads both.
pub(crate) struct Core {
    functions: Functions,
    pub name: String,
    pub version: String,
    /// The game's sha256.
    pub game: String,
    has_game: bool,
    // In this order: the library is closed before another core may be loaded.
    _library: Library,
    _turn: Turn,
    /// It must stay on its thread, where `HOST` is.
    _thread: PhantomData<*const ()>,
}

/// The library of a system's core, named like any library on this system.
pub(crate) fn library_name(system: System) -> String {
    let core = match system {
        System::Gba => "mgba",
        System::Ds => "melondsds",
    };
    format!("{DLL_PREFIX}{core}_libretro{DLL_SUFFIX}")
}

fn c_path(path: &Path) -> Result<CString, Error> {
    // The cores take UTF-8 on every system.
    path.to_str()
        .and_then(|path| CString::new(path).ok())
        .ok_or_else(|| Error::Core("its folder's name is not text".into()))
}

impl Core {
    /// Loads the core of `game` from the folder `cores`, then the game. `folder` is where the core
    /// may keep files of its own.
    pub fn load(cores: &Path, folder: &Path, game: Game) -> Result<Core, Error> {
        let turn = Turn::take()?;
        // melonDS DS searches the system folder for a console's own files: it gets one that is
        // ours alone, where nobody puts any.
        let (system_folder, save_folder) = (folder.join("system"), folder.join("files"));
        for folder in [&system_folder, &save_folder] {
            std::fs::create_dir_all(folder)
                .map_err(|e| Error::Core(format!("its folder cannot be made: {e}")))?;
        }
        let host = Host {
            system: game.system,
            system_folder: c_path(&system_folder)?,
            save_folder: c_path(&save_folder)?,
            format: Format::Rgb565,
            timing: Timing::default(),
            draw: true,
            input: Input::default(),
            played: Played::default(),
            spare: Vec::new(),
            offered: Vec::new(),
            read: Vec::new(),
        };
        let sha256 = game.sha256();
        let name = CString::new(game.name)
            .map_err(|_| Error::Game(io::Error::from(io::ErrorKind::InvalidInput)))?;

        let path = cores.join(library_name(game.system));
        // Safety: the libraries are the pinned cores (`tools/cores.txt`), and `Functions` declares
        // them as libretro.h does.
        let (library, functions) = unsafe {
            let library = Library::new(path).map_err(|e| Error::Core(e.to_string()))?;
            let functions = Functions::of(&library).map_err(|e| Error::Core(e.to_string()))?;
            (library, functions)
        };
        HOST.set(Some(host));
        // From here on, dropping `core` undoes everything.
        let mut core = Core {
            functions,
            name: String::new(),
            version: String::new(),
            game: sha256,
            has_game: false,
            _library: library,
            _turn: turn,
            _thread: PhantomData,
        };
        let f = &core.functions;
        // Safety: the order is the one libretro asks for, and the pointers outlive the calls: a
        // core that did not ask for `need_fullpath` keeps its own copy of the game.
        unsafe {
            let mut info: SystemInfo = std::mem::zeroed();
            (f.retro_get_system_info)(&mut info);
            let text = |p: *const c_char| match p.is_null() {
                true => String::new(),
                false => CStr::from_ptr(p).to_string_lossy().into_owned(),
            };
            (core.name, core.version) = (text(info.name), text(info.version));

            (f.retro_set_environment)(environment);
            (f.retro_init)();
            (f.retro_set_video_refresh)(video_refresh);
            (f.retro_set_audio_sample)(audio_sample);
            (f.retro_set_audio_sample_batch)(audio_batch);
            (f.retro_set_input_poll)(input_poll);
            (f.retro_set_input_state)(input_state);
            let info = GameInfo {
                path: name.as_ptr(),
                data: game.bytes.as_ptr().cast(),
                size: game.bytes.len(),
                meta: std::ptr::null(),
            };
            if !(f.retro_load_game)(&info) {
                return Err(Error::Refused);
            }
            core.has_game = true;
            (f.retro_set_controller_port_device)(0, DEVICE_JOYPAD);
            let mut av = AvInfo::default();
            (f.retro_get_system_av_info)(&mut av);
            with_host(|host| host.timing = av.timing);
            if av.timing.fps <= 0.0 || av.timing.sample_rate <= 0.0 {
                return Err(Error::Core("it does not say its speed".into()));
            }
        }
        Ok(core)
    }

    pub fn timing(&self) -> Timing {
        with_host(|host| host.timing).unwrap_or_default()
    }

    /// `spare` gives memory for a picture. It is asked when the pictures of the frame before took
    /// what there was.
    pub fn run(&mut self, input: Input, draw: bool, mut spare: impl FnMut() -> Vec<u8>) -> Played {
        with_host(|host| {
            (host.input, host.draw) = (input, draw);
            while draw && host.spare.len() < host.system.screens() {
                host.spare.push(spare());
            }
        });
        // Safety: a game is loaded, for this call and all the ones below.
        unsafe { (self.functions.retro_run)() };
        with_host(|host| std::mem::take(&mut host.played)).unwrap_or_default()
    }

    pub fn reset(&mut self) {
        unsafe { (self.functions.retro_reset)() };
    }

    /// The memory the game keeps its save in, asked again each time: it can move and change size.
    pub fn save_memory(&mut self) -> Option<&mut [u8]> {
        unsafe {
            let data = (self.functions.retro_get_memory_data)(MEMORY_SAVE);
            let size = (self.functions.retro_get_memory_size)(MEMORY_SAVE);
            // Safety: the memory is the core's, which nothing calls while the slice is borrowed.
            (!data.is_null() && size > 0)
                .then(|| std::slice::from_raw_parts_mut(data.cast::<u8>(), size))
        }
    }

    pub fn state(&mut self) -> Result<State, Error> {
        unsafe {
            let mut data = vec![0u8; (self.functions.retro_serialize_size)()];
            let done = !data.is_empty()
                && (self.functions.retro_serialize)(data.as_mut_ptr().cast(), data.len());
            done.then(|| State {
                core: self.name.clone(),
                version: self.version.clone(),
                game: self.game.clone(),
                data,
            })
            .ok_or(Error::State)
        }
    }

    /// Brings the save memory of the state's time back too.
    ///
    /// Left to itself, mGBA gives the game the save of the state and goes on showing the one from
    /// before, until the game has written and then stopped for a quarter of a second: a save made
    /// in between, or by a game that never stops writing, would not be seen. So it is not told of
    /// the save in the state, which goes into the memory from here, as a save does at the start.
    pub fn load_state(&mut self, state: &State) -> Result<(), Error> {
        let mut data = Cow::Borrowed(&state.data[..]);
        let is_gba = with_host(|host| host.system == System::Gba).unwrap_or_default();
        let save = is_gba.then(|| mgba_save(&data)).flatten();
        if let Some((tag, _)) = &save {
            data.to_mut()[tag.clone()].copy_from_slice(&MGBA_SKIPPED.to_le_bytes());
        }
        let done = unsafe { (self.functions.retro_unserialize)(data.as_ptr().cast(), data.len()) };
        if !done {
            return Err(Error::State);
        }
        if let Some((_, save)) = save
            && let Some(memory) = self.save_memory()
        {
            let save = &state.data[save];
            let n = save.len().min(memory.len());
            memory[..n].copy_from_slice(&save[..n]);
        }
        Ok(())
    }
}

/// How long the console's own part of an mGBA state is. After it comes a list of what else there
/// is, each with a tag (4 bytes), its size (4) and where it is (8), up to a tag 0.
pub(crate) const MGBA_CONSOLE: usize = 0x61000;
const MGBA_SAVE: u32 = 2;
/// A tag mGBA does not know, and passes over.
const MGBA_SKIPPED: u32 = 0x7fff_0000;

/// Where the tag of the save is in a state of mGBA's, and where the save is.
fn mgba_save(state: &[u8]) -> Option<(Range<usize>, Range<usize>)> {
    let mut at = MGBA_CONSOLE;
    loop {
        let header: &[u8; 16] = state.get(at..at + 16)?.try_into().ok()?;
        let number = |from: usize| u32::from_le_bytes(std::array::from_fn(|i| header[from + i]));
        match number(0) {
            0 => return None,
            MGBA_SAVE => {
                // The upper half of where it is: no state is that long.
                let (size, start) = (number(4) as usize, number(8) as usize);
                let save = start..start.checked_add(size)?;
                let is_there = number(12) == 0 && state.get(save.clone()).is_some();
                return is_there.then_some((at..at + 4, save));
            }
            _ => at += 16,
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // Safety: the reverse of `load`, on the same thread. The library closes after.
        unsafe {
            if self.has_game {
                (self.functions.retro_unload_game)();
            }
            (self.functions.retro_deinit)();
        }
        HOST.set(None);
    }
}

#[cfg(test)]
pub(crate) fn options() -> (Vec<(String, String)>, Vec<&'static CStr>) {
    with_host(|host| (host.offered.clone(), host.read.clone())).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_save_is_found_in_a_state_of_mgba_or_left_alone() {
        let state = |headers: &[[u32; 4]]| {
            let mut state = vec![0; MGBA_CONSOLE];
            state.extend(headers.iter().flatten().flat_map(|n| n.to_le_bytes()));
            state.extend(b"clock save");
            state
        };
        let end = [0; 4];
        let at = MGBA_CONSOLE as u32 + 48;
        let whole = state(&[[4, 5, at, 0], [2, 4, at + 6, 0], end]);
        let (tag, save) = mgba_save(&whole).unwrap();
        assert_eq!(
            (&whole[tag], &whole[save]),
            (&[2, 0, 0, 0][..], &b"save"[..])
        );
        for other in [
            state(&[[4, 5, at, 0], end, end]),
            // Longer than the state, or far beyond it.
            state(&[[2, 5, at + 6, 0], end, end]),
            state(&[[2, 4, at + 6, 1], end, end]),
            state(&[[2, u32::MAX, u32::MAX, 0], end, end]),
            // No end to the list, no list, nothing.
            vec![1; MGBA_CONSOLE + 40],
            vec![0; MGBA_CONSOLE],
            Vec::new(),
        ] {
            assert_eq!(mgba_save(&other), None);
        }
    }

    #[test]
    fn both_formats_give_the_same_colours() {
        let red = [255, 0, 0, 255];
        let white = [255, 255, 255, 255];
        // Rows of 2 pixels, with 4 bytes of padding.
        let wide: Vec<u8> = [0x00ff_0000u32, 0x00ff_ffff, 0]
            .iter()
            .flat_map(|p| p.to_ne_bytes())
            .collect();
        let narrow: Vec<u8> = [0xf800u16, 0xffff, 0, 0]
            .iter()
            .flat_map(|p| p.to_ne_bytes())
            .collect();
        for (data, pitch, format) in [
            (&wide, 12, Format::Xrgb8888),
            (&narrow, 8, Format::Rgb565),
            // What mGBA's Android build does.
            (&narrow[..6].to_vec(), 6, Format::Xrgb8888),
        ] {
            let size = pixel_size(format, pitch, 2).unwrap();
            let picture = picture(Vec::new(), data, pitch, 2, 0, 1, size);
            assert_eq!(picture.rgba, [red, white].concat(), "{format:?}");
        }
    }

    #[test]
    fn the_stylus_reaches_the_corners_of_the_bottom_screen() {
        // melonDS DS turns the pointer back into a pixel of the whole picture.
        let back = |v: i16, size: f32| ((f32::from(v) / 32767.0 + 1.0) / 2.0 * size) as i32;
        for (x, y) in [(0, 0), (255, 0), (0, 191), (255, 191), (128, 96)] {
            assert_eq!(back(pointer(x, y, 0), 256.0), i32::from(x));
            assert_eq!(back(pointer(x, y, 1), 384.0), 192 + i32::from(y));
        }
    }
}
