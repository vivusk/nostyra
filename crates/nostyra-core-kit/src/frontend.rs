//! The libretro calls, for any [`Machine`]. [`export_libretro_core!`](crate::export_libretro_core)
//! makes them a core's C functions.
//!
//! libretro calls a core from one thread at a time; the lock around the frontend turns that
//! promise into something the compiler can check. A panic cannot cross into C: `extern "C"`
//! functions abort on unwinding.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_uint, c_void, CStr, CString};
use std::path::{Path, PathBuf};

use crate::libretro_types::*;
use crate::save_file::SaveFile;
use crate::{Content, DiscDrive, Input, Machine, Memory, Outputs, Startup, MAX_PORTS};

/// How long messages stay on the screen, in frames.
const MESSAGE_FRAMES: c_uint = 300;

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

    /// The same for a list that the frontend goes through up to its end mark.
    fn environment_list<T>(&self, command: c_uint, list: &mut [T]) -> bool {
        let Some(callback) = self.environment else {
            return false;
        };
        // SAFETY: as in `environment`; the pointer is valid for every element.
        unsafe { callback(command, list.as_mut_ptr().cast()) }
    }

    /// One of the frontend's directories.
    fn directory(&self, command: c_uint) -> Option<PathBuf> {
        let mut directory: *const c_char = std::ptr::null();
        if !self.environment(command, &mut directory) || directory.is_null() {
            return None;
        }
        // SAFETY: not null, and the frontend hands out a C string that outlives this call.
        let directory = unsafe { CStr::from_ptr(directory) }.to_str().ok()?;
        Some(Path::new(directory).to_owned())
    }

    /// Reads a firmware file from the frontend's system directory.
    fn system_file(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.directory(ENV_GET_SYSTEM_DIRECTORY)?.join(name)).ok()
    }

    fn option(&self, name: &CStr) -> Option<String> {
        let mut variable = Variable {
            key: name.as_ptr(),
            value: std::ptr::null(),
        };
        if !self.environment(ENV_GET_VARIABLE, &mut variable) || variable.value.is_null() {
            return None;
        }
        // SAFETY: not null, and the frontend hands out a C string that outlives this call.
        let value = unsafe { CStr::from_ptr(variable.value) };
        value.to_str().ok().map(str::to_owned)
    }

    /// Whether an option has changed since the last question.
    fn has_new_options(&self) -> bool {
        let mut has_new = false;
        self.environment(ENV_GET_VARIABLE_UPDATE, &mut has_new) && has_new
    }

    fn show(&self, message: Option<String>) {
        let text = message.filter(|text| !text.is_empty());
        if let Some(text) = text.and_then(|text| CString::new(text).ok()) {
            let mut message = Message {
                text: text.as_ptr(),
                frames: MESSAGE_FRAMES,
            };
            self.environment(ENV_SET_MESSAGE, &mut message);
        }
    }

    fn read_sticks(&self, port: usize) -> [i16; 4] {
        let Some(state) = self.input_state else {
            return [0; 4];
        };
        // SAFETY: the frontend's callback takes plain integers.
        [(0, 0), (0, 1), (1, 0), (1, 1)]
            .map(|(stick, axis)| unsafe { state(port as c_uint, DEVICE_ANALOG, stick, axis) })
    }

    fn read_triggers(&self, port: usize) -> [i16; 2] {
        let Some(state) = self.input_state else {
            return [0; 2];
        };
        // SAFETY: the frontend's callback takes plain integers.
        [BUTTON_L2, BUTTON_R2].map(|button| unsafe {
            state(port as c_uint, DEVICE_ANALOG, ANALOG_BUTTONS, button).max(0)
        })
    }

    /// Where the pointer is, and whether it presses.
    fn read_pointer(&self) -> ([i16; 2], bool) {
        let Some(state) = self.input_state else {
            return ([0; 2], false);
        };
        // SAFETY: the frontend's callback takes plain integers.
        let [x, y, pressed] = [0, 1, 2].map(|id| unsafe { state(0, DEVICE_POINTER, 0, id) });
        ([x, y], pressed != 0)
    }

    fn rumble_function(&self) -> Option<SetRumbleFn> {
        let mut interface = RumbleInterface { set_state: None };
        self.environment(ENV_GET_RUMBLE_INTERFACE, &mut interface)
            .then_some(interface.set_state)?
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

/// Where a block of memory is. Null if there is none.
#[repr(C)]
pub struct MemoryPlace {
    pub data: *mut c_void,
    pub size: usize,
}

fn place_of(memory: Option<&mut [u8]>) -> (*mut c_void, usize) {
    match memory {
        Some(memory) if !memory.is_empty() => (memory.as_mut_ptr().cast(), memory.len()),
        _ => (std::ptr::null_mut(), 0),
    }
}

/// Writes a C string. False if there is no text, or it does not fit.
///
/// # Safety
/// `to` must be null or valid for writes of `size` bytes.
unsafe fn write_text(text: Option<String>, to: *mut c_char, size: usize) -> bool {
    let Some(text) = text.and_then(|text| CString::new(text).ok()) else {
        return false;
    };
    let text = text.as_bytes_with_nul();
    if to.is_null() || text.len() > size {
        return false;
    }
    // SAFETY: not null, and there is room for the text by the contract.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr().cast(), to, text.len()) };
    true
}

fn kind_of(id: c_uint) -> Option<Memory> {
    match id {
        MEMORY_SAVE_RAM => Some(Memory::Battery),
        MEMORY_RTC => Some(Memory::Clock),
        MEMORY_SYSTEM_RAM => Some(Memory::Work),
        _ => None,
    }
}

/// Which of [`Machine::more_save_files`] is meant, counted from 1.
fn save_file_index(id: c_uint) -> Option<usize> {
    let index = id.checked_sub(MEMORY_SAVE_FILE)?;
    (index > 0 && index.is_multiple_of(MEMORY_SAVE_FILE)).then_some((index >> 8) as usize)
}

/// The frontend's side of a core and the machine it plays.
pub struct Frontend<M> {
    host: Host,
    devices: [c_uint; MAX_PORTS],
    machine: Option<M>,
    save_file: Option<SaveFile>,
    /// In the order of [`Machine::more_save_files`].
    more_save_files: Vec<SaveFile>,
    set_rumble: Option<SetRumbleFn>,
    /// What the motors were last told to do.
    rumble: [[u16; 2]; MAX_PORTS],
    /// The frame rate and the shape of the picture that the frontend was last told, for
    /// machines that change them.
    rate_and_shape: (f64, f32),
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
            save_file: None,
            more_save_files: Vec::new(),
            set_rumble: None,
            rumble: [[0; 2]; MAX_PORTS],
            rate_and_shape: (0.0, 0.0),
        }
    }

    pub fn set_environment(&mut self, callback: Option<EnvironmentFn>) {
        self.host.environment = callback;
        if !M::OPTIONS.is_empty() {
            let end = Variable {
                key: std::ptr::null(),
                value: std::ptr::null(),
            };
            let options = M::OPTIONS.iter().map(|(key, value)| Variable {
                key: key.as_ptr(),
                value: value.as_ptr(),
            });
            let mut list: Vec<Variable> = options.chain([end]).collect();
            // The frontend goes on from the first one to the end, so it needs a pointer that
            // is good for the whole list.
            self.host.environment_list(ENV_SET_VARIABLES, &mut list[..]);
        }
    }

    /// Gives the frontend the functions to change discs with, for machines that have any.
    pub fn offer_discs(&mut self, discs: &'static DiskControl) {
        if M::HAS_DISCS {
            let mut version: c_uint = 0;
            let is_new = self
                .host
                .environment(ENV_GET_DISK_CONTROL_VERSION, &mut version)
                && version >= 1;
            let command = if is_new {
                ENV_SET_DISK_CONTROL_EXT
            } else {
                ENV_SET_DISK_CONTROL
            };
            if let Some(callback) = self.host.environment {
                // SAFETY: the frontend's callback, given the table that libretro.h
                // documents for the command; frontends only read it.
                unsafe { callback(command, std::ptr::from_ref(discs).cast_mut().cast()) };
            }
        }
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
        let port = port as usize;
        let Some(slot) = self.devices.get_mut(port) else {
            return;
        };
        let has_changed = std::mem::replace(slot, device) != device;
        if let Some(machine) = self.machine.as_mut().filter(|_| has_changed) {
            machine.device_changed(port, device);
        }
    }

    /// Tells a machine that has just started what is not as it expects.
    fn announce_devices(machine: &mut M, devices: &[c_uint; MAX_PORTS]) {
        for (port, (device, usual)) in devices.iter().zip(&Input::NONE.devices).enumerate() {
            if device != usual {
                machine.device_changed(port, *device);
            }
        }
    }

    pub fn deinit(&mut self) {
        self.devices = Input::NONE.devices;
        self.unload_game();
    }

    pub fn system_info() -> SystemInfo {
        SystemInfo {
            library_name: M::NAME.as_ptr(),
            library_version: M::CORE_VERSION.as_ptr(),
            valid_extensions: M::EXTENSIONS.as_ptr(),
            need_fullpath: M::LOADS_BY_PATH,
            block_extract: false,
        }
    }

    pub fn av_info(&self) -> SystemAvInfo {
        Self::av_info_of(self.machine.as_ref())
    }

    fn av_info_of(machine: Option<&M>) -> SystemAvInfo {
        let info = M::av_info(machine);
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
        if game.data.is_null() && !M::LOADS_BY_PATH {
            return false;
        }
        let path = if game.path.is_null() {
            None
        } else {
            // SAFETY: not null, so a C string by the contract.
            unsafe { CStr::from_ptr(game.path) }.to_str().ok()
        };
        let data = if game.data.is_null() {
            &[]
        } else {
            // SAFETY: `data` is not null and holds `size` readable bytes by the contract.
            unsafe { std::slice::from_raw_parts(game.data.cast::<u8>(), game.size) }
        };
        let startup = Startup {
            content: Content { data, path },
            firmware: &|name| self.host.system_file(name),
            option: &|name| self.host.option(name),
        };
        let mut machine = match M::start(&startup) {
            Ok(machine) => machine,
            Err(reason) => {
                self.host.show(Some(reason));
                return false;
            }
        };
        let mut format = PIXEL_FORMAT_XRGB8888;
        if !self.host.environment(ENV_SET_PIXEL_FORMAT, &mut format) {
            return false;
        }
        if let Some(directory) = self.host.directory(ENV_GET_SAVE_DIRECTORY) {
            machine.set_save_directory(&directory);
        }
        let own_name = machine.save_file_name();
        if let Some((name, memory)) = machine.save_file() {
            let name = own_name.as_deref().unwrap_or(name);
            let path = self.host.directory(ENV_GET_SAVE_DIRECTORY);
            let (file, problem) = SaveFile::open(path.map(|path| path.join(name)), memory);
            self.host.show(problem);
            self.save_file = Some(file);
        }
        self.more_save_files.clear();
        for (name, memory) in machine.more_save_files() {
            let path = self.host.directory(ENV_GET_SAVE_DIRECTORY);
            let (file, problem) = SaveFile::open(path.map(|path| path.join(name)), memory);
            self.host.show(problem);
            self.more_save_files.push(file);
        }
        if M::STATE_SIZE_CHANGES {
            let mut quirks = STATE_SIZE_IS_VARIABLE;
            self.host
                .environment(ENV_SET_SERIALIZATION_QUIRKS, &mut quirks);
        }
        if M::HAS_RUMBLE {
            self.set_rumble = self.host.rumble_function();
        }
        self.host.show(machine.message());
        let info = M::av_info(Some(&machine));
        self.rate_and_shape = (info.fps, info.aspect_ratio);
        // The machine has reached its place: from here on its memory does not move.
        let machine = self.machine.insert(machine);
        self.host.announce_memory(machine);
        Self::announce_devices(machine, &self.devices);
        true
    }

    pub fn unload_game(&mut self) {
        if let (Some(file), Some(machine)) = (&mut self.save_file, &mut self.machine) {
            if let Some((_, memory)) = machine.save_file() {
                file.write(memory);
            }
        }
        if let Some(machine) = &mut self.machine {
            let files = self.more_save_files.iter_mut();
            for (file, (_, memory)) in files.zip(machine.more_save_files()) {
                file.write(memory);
            }
        }
        self.save_file = None;
        self.more_save_files.clear();
        self.shake([[0; 2]; MAX_PORTS]);
        self.set_rumble = None;
        self.machine = None;
    }

    /// Tells the motors whose strength has changed.
    fn shake(&mut self, rumble: [[u16; 2]; MAX_PORTS]) {
        let Some(set_rumble) = self.set_rumble else {
            return;
        };
        for (port, (new, old)) in rumble.iter().zip(&self.rumble).enumerate() {
            for (motor, (new, old)) in new.iter().zip(old).enumerate() {
                if new != old {
                    // SAFETY: the frontend's callback takes plain integers.
                    unsafe { set_rumble(port as c_uint, motor as c_uint, *new) };
                }
            }
        }
        self.rumble = rumble;
    }

    pub fn discs(&mut self) -> Option<&mut dyn DiscDrive> {
        self.machine.as_mut()?.discs()
    }

    pub fn set_disc_drive_open(&mut self, open: bool) -> bool {
        self.discs().is_some_and(|discs| {
            discs.set_open(open);
            true
        })
    }

    /// # Safety
    /// `text` must be null or valid for writes of `size` bytes.
    pub unsafe fn disc_label(&mut self, index: c_uint, text: *mut c_char, size: usize) -> bool {
        let label = self.discs().and_then(|discs| discs.label(index as usize));
        // SAFETY: the same contract.
        unsafe { write_text(label, text, size) }
    }

    pub fn reset(&mut self) {
        if let Some(machine) = &mut self.machine {
            machine.reset();
            Self::announce_devices(machine, &self.devices);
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
        if M::HAS_STICKS {
            for (port, sticks) in input.sticks[..ports].iter_mut().enumerate() {
                *sticks = host.read_sticks(port);
            }
        }
        if M::HAS_TRIGGERS {
            for (port, triggers) in input.triggers[..ports].iter_mut().enumerate() {
                *triggers = host.read_triggers(port);
            }
        }
        if M::HAS_POINTER {
            let (at, pressed) = host.read_pointer();
            input.pointer = pressed.then_some(at);
            input.mouse = at;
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
        if M::OPTIONS_CHANGE && host.has_new_options() {
            machine.options_changed(&|name| host.option(name));
        }
        machine.step(&input, outputs);
        host.show(machine.message());
        if M::CHANGES_FRAME_RATE {
            let info = M::av_info(Some(machine));
            let now = (info.fps, info.aspect_ratio);
            if now != self.rate_and_shape {
                self.rate_and_shape = now;
                let mut info = Self::av_info_of(Some(machine));
                host.environment(ENV_SET_SYSTEM_AV_INFO, &mut info);
            }
        }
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
        if let (Some(file), Some((_, memory))) = (&mut self.save_file, machine.save_file()) {
            file.frame_passed(memory);
        }
        let files = self.more_save_files.iter_mut();
        for (file, (_, memory)) in files.zip(machine.more_save_files()) {
            file.frame_passed(memory);
        }
        if M::HAS_RUMBLE {
            let rumble = machine.rumble();
            self.shake(rumble);
        }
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
        let Some(machine) = &mut self.machine else {
            return false;
        };
        let is_loaded = machine.load_state(buffer);
        self.host.show(machine.message());
        is_loaded
    }

    pub fn region(&self) -> c_uint {
        if self.machine.as_ref().is_some_and(M::is_pal) {
            REGION_PAL
        } else {
            REGION_NTSC
        }
    }

    pub fn memory(&mut self, id: c_uint) -> (*mut c_void, usize) {
        let machine = self.machine.as_mut();
        place_of(machine.and_then(|machine| match id {
            // Not `or_else`: the borrow of the first would last.
            MEMORY_SAVE_FILE if machine.save_file().is_none() => machine.own_save_file(),
            MEMORY_SAVE_FILE => machine.save_file().map(|(_, memory)| memory),
            _ => match save_file_index(id) {
                Some(index) => {
                    let mut files = machine.more_save_files().into_iter();
                    files.nth(index - 1).map(|(_, memory)| memory)
                }
                None => Some(machine.memory(kind_of(id)?)),
            },
        }))
    }

    /// The name of one of the files that the core reads and writes by itself: 0 is
    /// [`Machine::save_file`] or [`Machine::own_save_file`], then come those of [`Machine::more_save_files`]. `None` also
    /// for a file that could not be read and stays as it is.
    fn save_file_name(&mut self, index: usize) -> Option<String> {
        let machine = self.machine.as_mut()?;
        let Some(more) = index.checked_sub(1) else {
            if machine.save_file().is_none() {
                return machine.own_save_file_name().map(str::to_owned);
            }
            self.save_file.as_ref().filter(|file| file.is_used())?;
            let own_name = machine.save_file_name();
            return own_name.or_else(|| machine.save_file().map(|(name, _)| name.to_owned()));
        };
        self.more_save_files
            .get(more)
            .filter(|file| file.is_used())?;
        let mut files = machine.more_save_files().into_iter();
        files.nth(more).map(|(name, _)| name)
    }

    /// Writes that name as a C string. False if there is none, or it does not fit.
    ///
    /// # Safety
    /// `text` must be null or valid for writes of `size` bytes.
    pub unsafe fn write_save_file_name(
        &mut self,
        index: c_uint,
        text: *mut c_char,
        size: usize,
    ) -> bool {
        let name = self.save_file_name(index as usize);
        // SAFETY: the same contract.
        unsafe { write_text(name, text, size) }
    }

    /// The same without waiting for what is in it.
    pub fn memory_place(&mut self, id: c_uint) -> MemoryPlace {
        let (data, size) = match (&mut self.machine, kind_of(id)) {
            (Some(machine), Some(kind)) => place_of(Some(machine.memory_place(kind))),
            _ => self.memory(id),
        };
        MemoryPlace { data, size }
    }

    pub fn prepare_memory(&mut self, id: c_uint, offset: usize, length: usize) {
        if let (Some(machine), Some(kind)) = (&mut self.machine, kind_of(id)) {
            let size = machine.memory_place(kind).len();
            let bytes = offset.min(size)..offset.saturating_add(length).min(size);
            if !bytes.is_empty() {
                machine.prepare_memory(kind, bytes);
            }
        }
    }
}
