//! The libretro entry points: the C boundary around `Console`.
//!
//! libretro calls a core from one thread at a time; the lock turns that promise into
//! something the compiler can check. A panic cannot cross into C: `extern "C"` functions
//! abort on unwinding.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_uint, c_void, CStr};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::cartridge::Cartridge;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use crate::chips::set_host_time;
use crate::console::Console;
use crate::libretro_types::*;
use crate::ppu::{MAX_LINES, MAX_WIDTH};

const LINE_CLOCKS: f64 = 1364.0;
const SAMPLE_RATE: f64 = 32_040.0;
/// Joypad buttons. libretro numbers them in the SNES's own serial order:
/// B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R.
const BUTTON_COUNT: c_uint = 12;

struct Core {
    environment: Option<EnvironmentFn>,
    video: Option<VideoFn>,
    audio: Option<AudioBatchFn>,
    input_poll: Option<InputPollFn>,
    input_state: Option<InputStateFn>,
    /// The frontend plugged a multitap into the second port.
    multitap: bool,
    console: Option<Console>,
}

static CORE: Mutex<Core> = Mutex::new(Core {
    environment: None,
    video: None,
    audio: None,
    input_poll: None,
    input_state: None,
    multitap: false,
    console: None,
});

fn core() -> MutexGuard<'static, Core> {
    CORE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Core {
    fn environment<T>(&self, command: c_uint, value: &mut T) -> bool {
        let Some(callback) = self.environment else {
            return false;
        };
        // SAFETY: the frontend's callback, given a pointer that is valid for the call and
        // has the type libretro.h documents for the command.
        unsafe { callback(command, std::ptr::from_mut(value).cast()) }
    }

    /// Reads a firmware file from the frontend's system directory.
    fn system_file(&self, name: &str) -> Option<Vec<u8>> {
        let mut directory: *const c_char = std::ptr::null();
        if !self.environment(ENV_GET_SYSTEM_DIRECTORY, &mut directory) || directory.is_null() {
            return None;
        }
        // SAFETY: not null, and the frontend hands out a C string that outlives this call.
        let directory = unsafe { CStr::from_ptr(directory) }.to_str().ok()?;
        std::fs::read(Path::new(directory).join(name)).ok()
    }

    fn read_pad(&self, port: c_uint) -> u16 {
        let Some(state) = self.input_state else {
            return 0;
        };
        (0..BUTTON_COUNT).fold(0, |pad, id| {
            // SAFETY: the frontend's callback takes plain integers.
            let pressed = unsafe { state(port, DEVICE_JOYPAD, 0, id) } != 0;
            pad | u16::from(pressed) << (15 - id)
        })
    }
}

/// Tells cartridge clocks the user's local time.
fn update_clock() {
    // Plain WebAssembly has no clock to ask; the time stands still there.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    set_host_time(chrono::Local::now().naive_local().and_utc().timestamp());
}

#[no_mangle]
pub extern "C" fn retro_api_version() -> c_uint {
    API_VERSION
}

#[no_mangle]
pub extern "C" fn retro_init() {}

#[no_mangle]
pub extern "C" fn retro_deinit() {
    let mut core = core();
    (core.console, core.multitap) = (None, false);
}

#[no_mangle]
pub extern "C" fn retro_set_environment(callback: Option<EnvironmentFn>) {
    core().environment = callback;
}

#[no_mangle]
pub extern "C" fn retro_set_video_refresh(callback: Option<VideoFn>) {
    core().video = callback;
}

/// Unused: samples always go out in batches.
#[no_mangle]
pub extern "C" fn retro_set_audio_sample(_callback: Option<AudioFn>) {}

#[no_mangle]
pub extern "C" fn retro_set_audio_sample_batch(callback: Option<AudioBatchFn>) {
    core().audio = callback;
}

#[no_mangle]
pub extern "C" fn retro_set_input_poll(callback: Option<InputPollFn>) {
    core().input_poll = callback;
}

#[no_mangle]
pub extern "C" fn retro_set_input_state(callback: Option<InputStateFn>) {
    core().input_state = callback;
}

/// A multitap in the second port carries controllers 2 to 5, the libretro ports 1 to 4.
#[no_mangle]
pub extern "C" fn retro_set_controller_port_device(port: c_uint, device: c_uint) {
    if port == 1 {
        core().multitap = device == DEVICE_MULTITAP;
    }
}

/// # Safety
/// `info` must be null or point to a writable `retro_system_info`.
#[no_mangle]
pub unsafe extern "C" fn retro_get_system_info(info: *mut SystemInfo) {
    let value = SystemInfo {
        library_name: c"nostyra_snes".as_ptr(),
        library_version: concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast(),
        valid_extensions: c"sfc|smc".as_ptr(),
        need_fullpath: false,
        block_extract: false,
    };
    if !info.is_null() {
        // SAFETY: not null, and valid for writes by this function's contract.
        unsafe { info.write(value) };
    }
}

/// # Safety
/// `info` must be null or point to a writable `retro_system_av_info`.
#[no_mangle]
pub unsafe extern "C" fn retro_get_system_av_info(info: *mut SystemAvInfo) {
    let pal = core().console.as_ref().is_some_and(Console::is_pal);
    let (hz, lines) = if pal {
        (21_281_370.0, 312.0)
    } else {
        (21_477_272.0, 262.0)
    };
    let value = SystemAvInfo {
        geometry: GameGeometry {
            base_width: 256,
            base_height: 224,
            max_width: MAX_WIDTH as c_uint,
            max_height: MAX_LINES as c_uint,
            aspect_ratio: 4.0 / 3.0,
        },
        timing: SystemTiming {
            fps: hz / (LINE_CLOCKS * lines),
            sample_rate: SAMPLE_RATE,
        },
    };
    if !info.is_null() {
        // SAFETY: not null, and valid for writes by this function's contract.
        unsafe { info.write(value) };
    }
}

/// # Safety
/// `game` must be null or point to a `retro_game_info` whose `data` holds `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn retro_load_game(game: *const GameInfo) -> bool {
    // SAFETY: null or valid by this function's contract.
    let Some(game) = (unsafe { game.as_ref() }) else {
        return false;
    };
    if game.data.is_null() {
        return false;
    }
    // SAFETY: `data` is not null and holds `size` readable bytes by the contract.
    let file = unsafe { std::slice::from_raw_parts(game.data.cast::<u8>(), game.size) };
    let mut core = core();
    let Ok(cartridge) = Cartridge::parse(file, |name| core.system_file(name)) else {
        return false;
    };
    let mut format = PIXEL_FORMAT_XRGB8888;
    if !core.environment(ENV_SET_PIXEL_FORMAT, &mut format) {
        return false;
    }
    update_clock();
    core.console = Some(Console::new(&cartridge));
    true
}

#[no_mangle]
pub extern "C" fn retro_load_game_special(_: c_uint, _: *const GameInfo, _: usize) -> bool {
    false
}

#[no_mangle]
pub extern "C" fn retro_unload_game() {
    core().console = None;
}

#[no_mangle]
pub extern "C" fn retro_reset() {
    if let Some(console) = core().console.as_mut() {
        console.reset();
    }
}

#[no_mangle]
pub extern "C" fn retro_run() {
    let mut core = core();
    if let Some(poll) = core.input_poll {
        // SAFETY: the frontend's callback takes no arguments.
        unsafe { poll() };
    }
    let pads = [core.read_pad(0), core.read_pad(1)];
    let more_pads = core
        .multitap
        .then(|| [2, 3, 4].map(|port| core.read_pad(port)));
    let mut enabled = VIDEO_ENABLED | AUDIO_ENABLED;
    let answered = core.environment(ENV_GET_AUDIO_VIDEO_ENABLE, &mut enabled);
    let render = !answered || enabled & VIDEO_ENABLED != 0;
    let muted = answered && enabled & AUDIO_ENABLED == 0;
    let (video, audio) = (core.video, core.audio.filter(|_| !muted));
    let Some(console) = core.console.as_mut() else {
        return;
    };
    if !console.clock_memory().is_empty() {
        update_clock();
    }
    console.set_muted(muted);
    console.set_multitap(more_pads);
    console.run_frame(pads, render);
    if let Some(video) = video {
        let (pixels, width, height) = console.picture();
        // A null picture tells the frontend to keep showing the last one.
        let data = if render {
            pixels.as_ptr().cast()
        } else {
            std::ptr::null()
        };
        // SAFETY: `pixels` holds `height` lines of `MAX_WIDTH` pixels and outlives the call.
        unsafe { video(data, width as c_uint, height as c_uint, MAX_WIDTH * 4) };
    }
    let samples = console.audio();
    if let Some(audio) = audio {
        // SAFETY: the buffer holds `len / 2` stereo frames and outlives the call.
        unsafe { audio(samples.as_ptr(), samples.len() / 2) };
    }
    samples.clear();
}

#[no_mangle]
pub extern "C" fn retro_serialize_size() -> usize {
    core().console.as_mut().map_or(0, Console::state_size)
}

/// # Safety
/// `data` must be null or valid for reads and writes of `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn retro_serialize(data: *mut c_void, size: usize) -> bool {
    if data.is_null() {
        return false;
    }
    // SAFETY: not null and valid for `size` bytes by the contract.
    let buffer = unsafe { std::slice::from_raw_parts_mut(data.cast::<u8>(), size) };
    core()
        .console
        .as_mut()
        .is_some_and(|console| console.save_state(buffer))
}

/// # Safety
/// `data` must be null or valid for reads of `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn retro_unserialize(data: *const c_void, size: usize) -> bool {
    if data.is_null() {
        return false;
    }
    // SAFETY: not null and valid for `size` bytes by the contract.
    let buffer = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) };
    core()
        .console
        .as_mut()
        .is_some_and(|console| console.load_state(buffer))
}

#[no_mangle]
pub extern "C" fn retro_cheat_reset() {}

#[no_mangle]
pub extern "C" fn retro_cheat_set(_index: c_uint, _enabled: bool, _code: *const c_char) {}

#[no_mangle]
pub extern "C" fn retro_get_region() -> c_uint {
    let pal = core().console.as_ref().is_some_and(Console::is_pal);
    if pal {
        REGION_PAL
    } else {
        REGION_NTSC
    }
}

fn memory(id: c_uint) -> (*mut c_void, usize) {
    let mut core = core();
    let memory = match (core.console.as_mut(), id) {
        (Some(console), MEMORY_SAVE_RAM) => console.battery_ram(),
        (Some(console), MEMORY_RTC) => console.clock_memory(),
        (Some(console), MEMORY_SYSTEM_RAM) => console.work_ram(),
        _ => &mut [],
    };
    if memory.is_empty() {
        return (std::ptr::null_mut(), 0);
    }
    (memory.as_mut_ptr().cast(), memory.len())
}

/// The pointer stays valid until the game is unloaded: the memory block never moves.
#[no_mangle]
pub extern "C" fn retro_get_memory_data(id: c_uint) -> *mut c_void {
    memory(id).0
}

#[no_mangle]
pub extern "C" fn retro_get_memory_size(id: c_uint) -> usize {
    memory(id).1
}
