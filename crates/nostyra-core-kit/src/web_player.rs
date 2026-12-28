//! The browser's side of a core, for any [`Machine`]: what the frontend is for libretro.
//! libretro's callbacks are function pointers, which a page cannot simply provide, so the
//! page calls plain functions instead (`web_exports`).
//!
//! Texts and files pass through one buffer: the page asks for room, writes, and calls;
//! what comes back lies there as well.

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::rc::Rc;

use content_file_source::with_source;

use crate::web_files::{PageFiles, ReadPageFile};
use crate::{AvInfo, Content, Input, KeptFile, Machine, Memory, Outputs, Startup, MAX_PORTS};

/// Memory that the page keeps in files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedMemory {
    /// [`Memory::Battery`].
    Battery,
    /// [`Memory::Clock`].
    Clock,
    /// [`Machine::save_file`], unless it is named after the game (`named_file`).
    SaveFile,
}

impl SavedMemory {
    /// The page's number for it.
    pub fn of_number(number: u32) -> Option<Self> {
        [Self::Battery, Self::Clock, Self::SaveFile]
            .get(number as usize)
            .copied()
    }

    fn of<M: Machine>(self, machine: &mut M) -> &mut [u8] {
        match self {
            Self::Battery => machine.memory(Memory::Battery),
            Self::Clock => machine.memory(Memory::Clock),
            Self::SaveFile if machine.save_file_name().is_some() => &mut [],
            Self::SaveFile => machine.save_file().map_or(&mut [], |(_, memory)| memory),
        }
    }
}

/// One of the files that the machine names after the game: [`Machine::save_file`] if it has
/// such a name, then those of [`Machine::more_save_files`].
fn named_file<M: Machine>(machine: &mut M, index: usize) -> Option<(String, &mut [u8])> {
    let name = machine.save_file_name();
    let more = index.checked_sub(usize::from(name.is_some()));
    match (name, more) {
        (Some(name), None) => machine.save_file().map(|(_, memory)| (name, memory)),
        (_, more) => machine.more_save_files().into_iter().nth(more?),
    }
}

pub struct WebPlayer<M> {
    machine: Option<M>,
    files: PageFiles,
    /// What the player has chosen, by the name in [`Machine::OPTIONS`].
    options: BTreeMap<String, String>,
    input: Input,
    buffer: Vec<u8>,
    /// The last picture drawn, RGBA without gaps between the lines.
    pixels: Vec<u32>,
    size: [usize; 2],
    samples: Vec<i16>,
    message: Option<String>,
}

impl<M: Machine> WebPlayer<M> {
    pub fn new(read: ReadPageFile) -> Self {
        Self {
            machine: None,
            files: PageFiles::new(read),
            options: BTreeMap::new(),
            input: Input::NONE,
            buffer: Vec::new(),
            pixels: Vec::new(),
            size: [0; 2],
            samples: Vec::new(),
            message: None,
        }
    }

    /// Room for `size` bytes.
    pub fn buffer(&mut self, size: usize) -> &mut [u8] {
        make_room(&mut self.buffer, size);
        &mut self.buffer
    }

    /// What the last call left in the buffer.
    pub fn answered(&self) -> &[u8] {
        &self.buffer
    }

    /// Leaves an answer in the buffer and returns its length.
    fn answer(&mut self, bytes: &[u8]) -> usize {
        self.buffer(bytes.len()).copy_from_slice(bytes);
        bytes.len()
    }

    /// `name version`.
    pub fn describe_core(&mut self) -> usize {
        let text = [M::NAME, M::CORE_VERSION].map(|text| text.to_string_lossy());
        self.answer(text.join(" ").as_bytes())
    }

    /// Offers a file for [`start`](Self::start) that the page reads on demand. Its path is
    /// in the buffer.
    pub fn add_file(&mut self, number: u32, len: u64) {
        let path = String::from_utf8_lossy(&self.buffer).into_owned();
        self.files.add(&path, number, len);
    }

    /// Starts a game. The buffer holds its path (`path_len` bytes), then the file itself,
    /// unless the machine reads it on demand.
    pub fn start(&mut self, path_len: usize) -> bool {
        let buffer = std::mem::take(&mut self.buffer);
        let (path, data) = buffer.split_at(path_len.min(buffer.len()));
        let path = String::from_utf8_lossy(path);
        let options = &self.options;
        let startup = Startup {
            content: Content {
                data,
                path: Some(&path),
            },
            firmware: &|_| None,
            option: &|name| chosen(options, name),
        };
        let files = self.files.clone();
        let started = with_source(Rc::new(files), || M::start(&startup));
        self.message = started.as_ref().err().cloned();
        self.machine = started.ok();
        self.take_machine_message();
        self.machine.is_some()
    }

    /// Chooses the value of an option. The buffer holds the option's name (`name_len` bytes),
    /// then the value. It counts from the next start, or from now on if the machine takes it
    /// while a game runs.
    pub fn set_option(&mut self, name_len: usize) {
        let (name, value) = self.buffer.split_at(name_len.min(self.buffer.len()));
        let [name, value] = [name, value].map(|text| String::from_utf8_lossy(text).into_owned());
        self.options.insert(name, value);
        if let Some(machine) = self.machine.as_mut().filter(|_| M::OPTIONS_CHANGE) {
            machine.options_changed(&|name| chosen(&self.options, name));
        }
    }

    fn take_machine_message(&mut self) {
        if let Some(message) = self.machine.as_mut().and_then(M::message) {
            self.message = Some(message);
        }
    }

    pub fn reset(&mut self) {
        if let Some(machine) = &mut self.machine {
            // Some start again from the game's files.
            let files = Rc::new(self.files.clone());
            with_source(files, || machine.reset());
        }
        self.take_machine_message();
    }

    /// The controller at a port; `sticks` as in [`Input::sticks`].
    pub fn set_pad(&mut self, port: usize, buttons: u16, sticks: [i16; 4]) {
        if port < MAX_PORTS {
            self.input.pads[port] = buttons;
            self.input.sticks[port] = sticks;
        }
    }

    /// Where a finger or the mouse presses on the picture, as in [`Input::pointer`].
    pub fn set_pointer(&mut self, pointer: Option<[i16; 2]>) {
        self.input.pointer = pointer.filter(|_| M::HAS_POINTER);
    }

    /// Runs one frame. Without video the last picture stays, without audio there are no
    /// samples.
    pub fn run(&mut self, outputs: Outputs) {
        self.samples.clear();
        let Some(machine) = &mut self.machine else {
            return;
        };
        if M::LOADS_BY_PATH {
            let files = Rc::new(self.files.clone());
            with_source(files, || machine.step(&self.input, outputs));
        } else {
            machine.step(&self.input, outputs);
        }
        std::mem::swap(&mut self.samples, machine.audio());
        if !outputs.audio {
            self.samples.clear();
        }
        if outputs.video {
            let picture = machine.picture();
            self.size = [picture.width, picture.height];
            self.pixels.clear();
            for line in picture
                .pixels
                .chunks(picture.stride.max(1))
                .take(picture.height)
            {
                self.pixels.extend(line[..picture.width].iter().map(rgba));
            }
        }
        self.take_machine_message();
    }

    pub fn av_info(&self) -> AvInfo {
        M::av_info(self.machine.as_ref())
    }

    /// Pixels, width and height.
    pub fn picture(&self) -> (&[u32], usize, usize) {
        (&self.pixels, self.size[0], self.size[1])
    }

    /// Interleaved stereo samples of the last frame.
    pub fn samples(&self) -> &[i16] {
        &self.samples
    }

    /// Puts a copy of the memory into the buffer; 0 if the machine has none.
    pub fn read_memory(&mut self, kind: SavedMemory) -> usize {
        let memory = self.machine.as_mut().map(|machine| kind.of(machine));
        let bytes = memory.map(|memory| memory.to_vec()).unwrap_or_default();
        self.answer(&bytes)
    }

    /// Fills the memory from the buffer, as far as both go. A save file of another size is
    /// refused: it was not understood.
    pub fn write_memory(&mut self, kind: SavedMemory) -> bool {
        let Some(machine) = &mut self.machine else {
            return false;
        };
        let memory = kind.of(machine);
        if memory.is_empty() || (kind == SavedMemory::SaveFile && memory.len() != self.buffer.len())
        {
            return false;
        }
        let shared = memory.len().min(self.buffer.len());
        memory[..shared].copy_from_slice(&self.buffer[..shared]);
        true
    }

    /// Puts the name of a file that the machine names after the game into the buffer; 0
    /// behind the last one.
    pub fn named_file_name(&mut self, index: usize) -> usize {
        let file = self.machine.as_mut().and_then(|m| named_file(m, index));
        let name = file.map(|(name, _)| name).unwrap_or_default();
        self.answer(name.as_bytes())
    }

    /// Puts a copy of that file's memory into the buffer; 0 behind the last one.
    pub fn read_named_file(&mut self, index: usize) -> usize {
        let file = self.machine.as_mut().and_then(|m| named_file(m, index));
        let bytes = file.map(|(_, memory)| memory.to_vec()).unwrap_or_default();
        self.answer(&bytes)
    }

    /// Fills that memory from the buffer. A file of another size is refused.
    pub fn write_named_file(&mut self, index: usize) -> bool {
        let file = self.machine.as_mut().and_then(|m| named_file(m, index));
        let memory = file.map(|(_, memory)| memory);
        let Some(memory) = memory.filter(|memory| memory.len() == self.buffer.len()) else {
            return false;
        };
        memory.copy_from_slice(&self.buffer);
        true
    }

    /// Another number each time that the files of [`read_files`](Self::read_files) change.
    pub fn files_version(&self) -> u32 {
        self.machine.as_ref().map_or(0, M::kept_files_version)
    }

    /// Puts a copy of [`Machine::kept_files`] into the buffer, packed (`KeptFile::pack`).
    pub fn read_files(&mut self) -> usize {
        let files = self.machine.as_ref().map(M::kept_files);
        KeptFile::pack(&files.unwrap_or_default(), &mut self.buffer);
        self.buffer.len()
    }

    /// Gives the machine the files in the buffer, packed the same way. If it is false,
    /// [`take_message`](Self::take_message) may say why.
    pub fn write_files(&mut self) -> bool {
        // They can be large, and the machine makes a copy of its own.
        let buffer = std::mem::take(&mut self.buffer);
        let (Some(machine), Some(files)) = (&mut self.machine, KeptFile::unpack(&buffer)) else {
            return false;
        };
        let done = machine.set_kept_files(&files);
        let is_done = done.is_ok();
        self.message = done.err().or(self.message.take());
        is_done
    }

    /// Puts a save state into the buffer; 0 without a game.
    pub fn save_state(&mut self) -> usize {
        let Some(machine) = &mut self.machine else {
            return 0;
        };
        make_room(&mut self.buffer, machine.state_size());
        if machine.save_state(&mut self.buffer) {
            self.buffer.len()
        } else {
            0
        }
    }

    /// Goes on from the save state in the buffer. False, and no change, if it does not fit.
    pub fn load_state(&mut self) -> bool {
        let Some(machine) = &mut self.machine else {
            return false;
        };
        let files = Rc::new(self.files.clone());
        let is_loaded = with_source(files, || machine.load_state(&self.buffer));
        self.take_machine_message();
        is_loaded
    }

    /// Puts something to tell the user into the buffer, once; 0 if there is nothing.
    pub fn take_message(&mut self) -> usize {
        let message = self.message.take().unwrap_or_default();
        self.answer(message.as_bytes())
    }
}

fn chosen(options: &BTreeMap<String, String>, name: &CStr) -> Option<String> {
    options.get(name.to_str().ok()?).cloned()
}

/// Leaves `size` zeros in the buffer. A page never gives memory back, so an old buffer that is
/// too small goes before the new one comes, and the new one is no larger than needed.
fn make_room(buffer: &mut Vec<u8>, size: usize) {
    if buffer.capacity() < size {
        *buffer = Vec::new();
        buffer.reserve_exact(size);
    }
    buffer.clear();
    buffer.resize(size, 0);
}

/// XRGB8888 as the bytes R, G, B, A.
fn rgba(pixel: &u32) -> u32 {
    0xFF00_0000 | (pixel & 0xFF) << 16 | pixel & 0xFF00 | pixel >> 16 & 0xFF
}
