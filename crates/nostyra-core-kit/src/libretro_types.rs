//! The part of the libretro C interface our cores use.

use std::ffi::{c_char, c_uint, c_void};

pub const API_VERSION: c_uint = 1;
pub const DEVICE_JOYPAD: c_uint = 1;
pub const DEVICE_ANALOG: c_uint = 5;
/// The index of [`DEVICE_ANALOG`] that asks how far a button is pressed.
pub const ANALOG_BUTTONS: c_uint = 2;
pub const BUTTON_L2: c_uint = 12;
pub const BUTTON_R2: c_uint = 13;
pub const DEVICE_POINTER: c_uint = 6;
pub const REGION_NTSC: c_uint = 0;
pub const REGION_PAL: c_uint = 1;
pub const MEMORY_SAVE_RAM: c_uint = 0;
pub const MEMORY_RTC: c_uint = 1;
pub const MEMORY_SYSTEM_RAM: c_uint = 2;
/// The memory a core keeps in a file of its own: a kind of save RAM that is ours, numbered
/// as `RETRO_MEMORY_SUBCLASS` has it. Those of
/// [`Machine::more_save_files`](crate::Machine::more_save_files) come behind it, in steps of the
/// same size.
pub const MEMORY_SAVE_FILE: c_uint = 1 << 8 | MEMORY_SAVE_RAM;
pub const PIXEL_FORMAT_XRGB8888: c_uint = 1;
pub const ENV_SET_MESSAGE: c_uint = 6;
pub const ENV_GET_SYSTEM_DIRECTORY: c_uint = 9;
pub const ENV_SET_PIXEL_FORMAT: c_uint = 10;
pub const ENV_SET_DISK_CONTROL: c_uint = 13;
pub const ENV_GET_VARIABLE: c_uint = 15;
pub const ENV_SET_VARIABLES: c_uint = 16;
pub const ENV_GET_VARIABLE_UPDATE: c_uint = 17;
pub const ENV_GET_RUMBLE_INTERFACE: c_uint = 23;
pub const ENV_GET_SAVE_DIRECTORY: c_uint = 31;
pub const ENV_SET_SYSTEM_AV_INFO: c_uint = 32;
pub const ENV_SET_MEMORY_MAPS: c_uint = 36 | 0x1_0000;
pub const ENV_GET_DISK_CONTROL_VERSION: c_uint = 57;
pub const ENV_SET_DISK_CONTROL_EXT: c_uint = 58;
pub const ENV_SET_SERIALIZATION_QUIRKS: c_uint = 44;
/// Quirk: ask for the size before every state.
pub const STATE_SIZE_IS_VARIABLE: u64 = 1 << 2;
pub const ENV_GET_AUDIO_VIDEO_ENABLE: c_uint = 47 | 0x1_0000;
/// Bit of the audio / video enable answer: the frontend wants the picture.
pub const VIDEO_ENABLED: u32 = 1;
pub const AUDIO_ENABLED: u32 = 2;

pub type EnvironmentFn = unsafe extern "C" fn(c_uint, *mut c_void) -> bool;
pub type VideoFn = unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize);
pub type AudioFn = unsafe extern "C" fn(i16, i16);
pub type AudioBatchFn = unsafe extern "C" fn(*const i16, usize) -> usize;
pub type InputPollFn = unsafe extern "C" fn();
pub type InputStateFn = unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16;

#[repr(C)]
pub struct SystemInfo {
    pub library_name: *const c_char,
    pub library_version: *const c_char,
    pub valid_extensions: *const c_char,
    pub need_fullpath: bool,
    pub block_extract: bool,
}

#[repr(C)]
pub struct GameGeometry {
    pub base_width: c_uint,
    pub base_height: c_uint,
    pub max_width: c_uint,
    pub max_height: c_uint,
    pub aspect_ratio: f32,
}

#[repr(C)]
pub struct SystemTiming {
    pub fps: f64,
    pub sample_rate: f64,
}

#[repr(C)]
pub struct SystemAvInfo {
    pub geometry: GameGeometry,
    pub timing: SystemTiming,
}

#[repr(C)]
pub struct GameInfo {
    pub path: *const c_char,
    pub data: *const c_void,
    pub size: usize,
    pub meta: *const c_char,
}

/// One block of memory and where the emulated machine has it.
#[repr(C)]
pub struct MemoryDescriptor {
    pub flags: u64,
    pub ptr: *mut c_void,
    pub offset: usize,
    pub start: usize,
    /// The address bits that have to be those of `start`.
    pub select: usize,
    pub disconnect: usize,
    pub len: usize,
    pub addrspace: *const c_char,
}

#[repr(C)]
pub struct MemoryMap {
    pub descriptors: *const MemoryDescriptor,
    pub num_descriptors: c_uint,
}

/// A setting: its name, and its value or, when a core lists them, its description.
#[repr(C)]
pub struct Variable {
    pub key: *const c_char,
    pub value: *const c_char,
}

#[repr(C)]
pub struct Message {
    pub text: *const c_char,
    pub frames: c_uint,
}

/// Port, motor (0: the strong one) and strength.
pub type SetRumbleFn = unsafe extern "C" fn(c_uint, c_uint, u16) -> bool;

#[repr(C)]
pub struct RumbleInterface {
    pub set_state: Option<SetRumbleFn>,
}

/// `retro_disk_control_ext_callback`. Its first seven entries are the older
/// `retro_disk_control_callback`.
#[repr(C)]
pub struct DiskControl {
    pub set_eject_state: extern "C" fn(bool) -> bool,
    pub get_eject_state: extern "C" fn() -> bool,
    pub get_image_index: extern "C" fn() -> c_uint,
    pub set_image_index: extern "C" fn(c_uint) -> bool,
    pub get_num_images: extern "C" fn() -> c_uint,
    pub replace_image_index: unsafe extern "C" fn(c_uint, *const GameInfo) -> bool,
    pub add_image_index: extern "C" fn() -> bool,
    pub set_initial_image: Option<unsafe extern "C" fn(c_uint, *const c_char) -> bool>,
    pub get_image_path: Option<unsafe extern "C" fn(c_uint, *mut c_char, usize) -> bool>,
    pub get_image_label: Option<unsafe extern "C" fn(c_uint, *mut c_char, usize) -> bool>,
}
