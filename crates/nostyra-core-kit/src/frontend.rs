//! The libretro calls, for any [`Machine`]. [`export_libretro_core!`](crate::export_libretro_core)
//! makes them a core's C functions.
//!
//! libretro calls a core from one thread at a time; the lock around the frontend turns that
//! promise into something the compiler can check. A panic cannot cross into C: `extern "C"`
//! functions abort on unwinding.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_uint, c_void, CStr};
use std::path::Path;

use crate::libretro_types::*;
use crate::{Content, Input, Machine, Memory, Outputs, MAX_PORTS};

/// The frontend's callbacks.
struct Host {
    environment: Option<EnvironmentFn>,
    video: Option<VideoFn>,
    audio: Option<AudioBatchFn>,
    input_poll: Option<InputPollFn>,
    input_state: Option<InputStateFn>,
}

impl Host {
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

    /// Sends the machine's memory map, if it has one.
    fn announce_memory(&self, machine: &mut impl Machine) {
        let mut descriptors = Vec::new();
        machine.memory_map(&mut |address, block| {
            if block.is_empty() {
                return;
            }
            let start = address as usize;
            let varying = block.len().next_power_of_two() - 1;
            assert!(start & varying == 0, "no such block at {address:#x}");
            descriptors.push(MemoryDescriptor {
                flags: 0,
                ptr: block.as_mut_ptr().cast(),
                offset: 0,
                start,
                select: !varying,
                disconnect: 0,
                len: block.len(),
                addrspace: std::ptr::null(),
            });
        });
        if descriptors.is_empty() {
            return;
        }
        let mut map = MemoryMap {
            descriptors: descriptors.as_ptr(),
            num_descriptors: descriptors.len() as c_uint,
        };
        // The frontend copies the list. One that has no use for it says no.
        self.environment(ENV_SET_MEMORY_MAPS, &mut map);
    }

    fn read_pad(&self, port: usize, buttons: c_uint) -> u16 {
        let Some(state) = self.input_state else {
            return 0;
        };
        (0..buttons).fold(0, |pad, id| {
            // SAFETY: the frontend's callback takes plain integers.
            let pressed = unsafe { state(port as c_uint, DEVICE_JOYPAD, 0, id) } != 0;
            pad | u16::from(pressed) << id
        })
    }
}

/// The frontend's side of a core and the machine it plays.
pub struct Frontend<M> {
    host: Host,
    devices: [c_uint; MAX_PORTS],
    machine: Option<M>,
}

impl<M: Machine> Frontend<M> {
    #[allow(clippy::new_without_default)] // only ever built in a static
    pub const fn new() -> Self {
        Self {
            host: Host {
                environment: None,
                video: None,
                audio: None,
                input_poll: None,
                input_state: None,
            },
            devices: Input::NONE.devices,
            machine: None,
        }
    }

    pub fn set_environment(&mut self, callback: Option<EnvironmentFn>) {
        self.host.environment = callback;
    }

    pub fn set_video(&mut self, callback: Option<VideoFn>) {
        self.host.video = callback;
    }

    pub fn set_audio(&mut self, callback: Option<AudioBatchFn>) {
        self.host.audio = callback;
    }

    pub fn set_input_poll(&mut self, callback: Option<InputPollFn>) {
        self.host.input_poll = callback;
    }

    pub fn set_input_state(&mut self, callback: Option<InputStateFn>) {
        self.host.input_state = callback;
    }

    pub fn set_device(&mut self, port: c_uint, device: c_uint) {
        if let Some(slot) = self.devices.get_mut(port as usize) {
            *slot = device;
        }
    }

    pub fn deinit(&mut self) {
        self.devices = Input::NONE.devices;
        self.machine = None;
    }

    pub fn system_info() -> SystemInfo {
        SystemInfo {
            library_name: M::NAME.as_ptr(),
            library_version: M::CORE_VERSION.as_ptr(),
            valid_extensions: M::EXTENSIONS.as_ptr(),
            need_fullpath: false,
            block_extract: false,
        }
    }

    pub fn av_info(&self) -> SystemAvInfo {
        let info = M::av_info(self.machine.as_ref());
        SystemAvInfo {
            geometry: GameGeometry {
                base_width: info.width as c_uint,
                base_height: info.height as c_uint,
                max_width: info.max_width as c_uint,
                max_height: info.max_height as c_uint,
                aspect_ratio: info.aspect_ratio,
            },
            timing: SystemTiming {
                fps: info.fps,
                sample_rate: info.sample_rate,
            },
        }
    }

    /// # Safety
    /// `game` must be null or point to a `retro_game_info` whose `data` holds `size` bytes
    /// and whose `path` is null or a C string.
    pub unsafe fn load_game(&mut self, game: *const GameInfo) -> bool {
        // SAFETY: null or valid by this function's contract.
        let Some(game) = (unsafe { game.as_ref() }) else {
            return false;
        };
        if game.data.is_null() {
            return false;
        }
        let path = if game.path.is_null() {
            None
        } else {
            // SAFETY: not null, so a C string by the contract.
            unsafe { CStr::from_ptr(game.path) }.to_str().ok()
        };
        let content = Content {
            // SAFETY: `data` is not null and holds `size` readable bytes by the contract.
            data: unsafe { std::slice::from_raw_parts(game.data.cast::<u8>(), game.size) },
            path,
        };
        let Some(machine) = M::load(&content, &|name| self.host.system_file(name)) else {
            return false;
        };
        let mut format = PIXEL_FORMAT_XRGB8888;
        if !self.host.environment(ENV_SET_PIXEL_FORMAT, &mut format) {
            return false;
        }
        // The machine has reached its place: from here on its memory does not move.
        let machine = self.machine.insert(machine);
        self.host.announce_memory(machine);
        true
    }

    pub fn unload_game(&mut self) {
        self.machine = None;
    }

    pub fn reset(&mut self) {
        if let Some(machine) = &mut self.machine {
            machine.reset();
        }
    }

    pub fn run(&mut self) {
        let host = &self.host;
        if let Some(poll) = host.input_poll {
            // SAFETY: the frontend's callback takes no arguments.
            unsafe { poll() };
        }
        let mut input = Input {
            devices: self.devices,
            ..Input::NONE
        };
        let ports = M::ports(&input.devices).min(MAX_PORTS);
        for (port, pad) in input.pads[..ports].iter_mut().enumerate() {
            *pad = host.read_pad(port, M::BUTTONS);
        }
        let mut enabled = VIDEO_ENABLED | AUDIO_ENABLED;
        if !host.environment(ENV_GET_AUDIO_VIDEO_ENABLE, &mut enabled) {
            enabled = VIDEO_ENABLED | AUDIO_ENABLED;
        }
        let outputs = Outputs {
            video: enabled & VIDEO_ENABLED != 0,
            audio: enabled & AUDIO_ENABLED != 0,
        };
        let Some(machine) = &mut self.machine else {
            return;
        };
        machine.step(&input, outputs);
        if let Some(video) = host.video {
            let picture = machine.picture();
            assert!(picture.width <= picture.stride);
            assert!(picture.pixels.len() >= picture.stride * picture.height);
            // A null picture tells the frontend to keep showing the last one.
            let data = if outputs.video {
                picture.pixels.as_ptr().cast()
            } else {
                std::ptr::null()
            };
            let (width, height) = (picture.width as c_uint, picture.height as c_uint);
            // SAFETY: `pixels` holds `height` lines of `stride` pixels, checked above, and
            // outlives the call.
            unsafe { video(data, width, height, picture.stride * 4) };
        }
        let samples = machine.audio();
        if let Some(audio) = host.audio.filter(|_| outputs.audio) {
            // SAFETY: the buffer holds `len / 2` stereo frames and outlives the call.
            unsafe { audio(samples.as_ptr(), samples.len() / 2) };
        }
        samples.clear();
    }

    pub fn state_size(&mut self) -> usize {
        self.machine.as_mut().map_or(0, M::state_size)
    }

    /// # Safety
    /// `data` must be null or valid for reads and writes of `size` bytes.
    pub unsafe fn save_state(&mut self, data: *mut c_void, size: usize) -> bool {
        if data.is_null() {
            return false;
        }
        // SAFETY: not null and valid for `size` bytes by the contract.
        let buffer = unsafe { std::slice::from_raw_parts_mut(data.cast::<u8>(), size) };
        self.machine.as_mut().is_some_and(|m| m.save_state(buffer))
    }

    /// # Safety
    /// `data` must be null or valid for reads of `size` bytes.
    pub unsafe fn load_state(&mut self, data: *const c_void, size: usize) -> bool {
        if data.is_null() {
            return false;
        }
        // SAFETY: not null and valid for `size` bytes by the contract.
        let buffer = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) };
        self.machine.as_mut().is_some_and(|m| m.load_state(buffer))
    }

    pub fn region(&self) -> c_uint {
        if self.machine.as_ref().is_some_and(M::is_pal) {
            REGION_PAL
        } else {
            REGION_NTSC
        }
    }

    pub fn memory(&mut self, id: c_uint) -> (*mut c_void, usize) {
        let kind = match id {
            MEMORY_SAVE_RAM => Memory::Battery,
            MEMORY_RTC => Memory::Clock,
            MEMORY_SYSTEM_RAM => Memory::Work,
            _ => return (std::ptr::null_mut(), 0),
        };
        match self.machine.as_mut().map(|machine| machine.memory(kind)) {
            Some(memory) if !memory.is_empty() => (memory.as_mut_ptr().cast(), memory.len()),
            _ => (std::ptr::null_mut(), 0),
        }
    }
}
