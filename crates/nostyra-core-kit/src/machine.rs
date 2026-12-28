//! What a core tells the frontend about its machine.

use std::ffi::{c_uint, CStr};
use std::ops::Range;
use std::path::Path;

use crate::libretro_types::DEVICE_JOYPAD;
use crate::{KeptFile, SavedState};

/// Controller ports a frontend may set up.
pub const MAX_PORTS: usize = 8;

/// The game file.
pub struct Content<'a> {
    pub data: &'a [u8],
    /// Where it came from, if the frontend says so. Cores for several systems tell them
    /// apart by the extension; the file itself is already in `data`.
    pub path: Option<&'a str>,
}

/// What there is when a game starts. Machines that need no more than the game file and
/// firmware implement [`Machine::load`] and never see this.
pub struct Startup<'a> {
    pub content: Content<'a>,
    /// Reads a file from the frontend's system directory.
    pub firmware: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// What the user chose for one of [`Machine::OPTIONS`].
    pub option: &'a dyn Fn(&CStr) -> Option<String>,
}

/// The controllers during one frame.
pub struct Input {
    /// Pressed buttons per port: bit n is the libretro joypad button n (B, Y, Select,
    /// Start, Up, Down, Left, Right, A, X, L, R, ...).
    pub pads: [u16; MAX_PORTS],
    /// What the frontend plugged into each port (`RETRO_DEVICE_*`).
    pub devices: [c_uint; MAX_PORTS],
    /// Per port: left stick right and down, right stick right and down. Always 0 without
    /// [`Machine::HAS_STICKS`].
    pub sticks: [[i16; 4]; MAX_PORTS],
    /// Per port: how far the left and the right trigger (L2 and R2) are pressed, from 0 to
    /// 0x7FFF. Always 0 without [`Machine::HAS_TRIGGERS`], and where a frontend only knows
    /// buttons: look at `pads` as well.
    pub triggers: [[i16; 2]; MAX_PORTS],
    /// Where a finger or the mouse presses on the picture, right and down: from -0x7FFF to
    /// 0x7FFF. Always `None` without [`Machine::HAS_POINTER`].
    pub pointer: Option<[i16; 2]>,
    /// Where the mouse is, pressed or not. It stays 0 where a frontend only knows presses:
    /// look for changes.
    pub mouse: [i16; 2],
}

impl Input {
    pub const NONE: Self = Self {
        pads: [0; MAX_PORTS],
        devices: [DEVICE_JOYPAD; MAX_PORTS],
        sticks: [[0; 4]; MAX_PORTS],
        triggers: [[0; 2]; MAX_PORTS],
        pointer: None,
        mouse: [0; 2],
    };
}

/// What the frontend wants from a frame. Skipping work it does not want is where most of
/// the speed with unlimited fps comes from.
#[derive(Clone, Copy)]
pub struct Outputs {
    pub video: bool,
    pub audio: bool,
}

/// The finished picture: XRGB8888, lines `stride` pixels apart.
pub struct Picture<'a> {
    pub pixels: &'a [u32],
    pub width: usize,
    pub height: usize,
    pub stride: usize,
}

/// Picture and sound format.
pub struct AvInfo {
    pub width: usize,
    pub height: usize,
    pub max_width: usize,
    pub max_height: usize,
    pub aspect_ratio: f32,
    pub fps: f64,
    pub sample_rate: f64,
}

/// Memory the frontend may read and write directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    /// Battery RAM, the `.srm` file.
    Battery,
    /// The cartridge clock.
    Clock,
    Work,
}

/// A drive whose discs the user can change.
pub trait DiscDrive {
    fn count(&self) -> usize;
    /// The disc in the drive, or the one that goes in when it is closed.
    fn index(&self) -> usize;
    /// Chooses a disc while the drive is open. False if that is not possible.
    fn select(&mut self, index: usize) -> bool;
    fn is_open(&self) -> bool;
    fn set_open(&mut self, open: bool);
    /// A short name to show.
    fn label(&self, index: usize) -> Option<String>;
}

/// An emulated machine with a game in it.
pub trait Machine: SavedState + Send + Sized {
    /// Core name, version and file extensions (`"sfc|smc"`).
    const NAME: &'static CStr;
    const CORE_VERSION: &'static CStr;
    const EXTENSIONS: &'static CStr;
    /// How many libretro joypad buttons to ask for, counted from B.
    const BUTTONS: c_uint;

    /// The machine reads its game from the disk, piece by piece: [`Content::data`] is empty.
    const LOADS_BY_PATH: bool = false;
    const HAS_STICKS: bool = false;
    const HAS_TRIGGERS: bool = false;
    /// Part of the picture is a touch screen.
    const HAS_POINTER: bool = false;
    const HAS_RUMBLE: bool = false;
    /// [`discs`](Self::discs) answers.
    const HAS_DISCS: bool = false;
    /// The frame rate depends on what the program does.
    const CHANGES_FRAME_RATE: bool = false;
    /// One state may be larger than the one before.
    const STATE_SIZE_CHANGES: bool = false;
    /// Name of each option, and `"What it is; default|other|..."`.
    const OPTIONS: &'static [(&'static CStr, &'static CStr)] = &[];
    /// Options may change while the game runs: [`options_changed`](Self::options_changed)
    /// hears of it.
    const OPTIONS_CHANGE: bool = false;

    /// Starts a game; `None` if it is not one this core can run. `firmware` reads a file
    /// from the frontend's system directory.
    fn load(content: &Content<'_>, firmware: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self>;

    /// Starts a game. The error is shown to the user, unless it is empty.
    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        Self::load(&startup.content, startup.firmware).ok_or_else(String::new)
    }

    /// `None` before a game is loaded.
    fn av_info(machine: Option<&Self>) -> AvInfo;

    fn is_pal(&self) -> bool {
        false
    }

    /// Ports to read, given the plugged-in devices.
    fn ports(_devices: &[c_uint; MAX_PORTS]) -> usize {
        2
    }

    /// Something else was plugged into a port, or somebody pressed the button for the sticks
    /// (a device of its own in libretro). Called once per change, not before every frame, so
    /// that the game can go on to choose for itself. After a start and after a reset it is
    /// called for every port that has something else than the usual controller.
    fn device_changed(&mut self, _port: usize, _device: c_uint) {}

    /// The user chose something else for at least one of the options, which `option` reads.
    /// Called before the next frame.
    fn options_changed(&mut self, _option: &dyn Fn(&CStr) -> Option<String>) {}

    fn reset(&mut self);

    /// Runs one frame. Without video the picture may stay as it is, without audio the
    /// samples may be left out; everything the game can notice has to happen as usual.
    fn step(&mut self, input: &Input, outputs: Outputs);

    fn picture(&mut self) -> Picture<'_>;

    /// Interleaved stereo samples since the last call; the caller empties the buffer.
    fn audio(&mut self) -> &mut Vec<i16>;

    /// Empty if the machine has none. The block must not move while the game is loaded:
    /// the frontend keeps the pointer.
    fn memory(&mut self, kind: Memory) -> &mut [u8];

    /// The same block, for a frontend that only asks where it is and how long, as it does
    /// after every frame. A machine that completes its memory in the background need not wait
    /// for that here.
    fn memory_place(&mut self, kind: Memory) -> &mut [u8] {
        self.memory(kind)
    }

    /// The frontend is about to read this part of a block through the pointer that it keeps.
    /// It has to find there what [`memory`](Self::memory) would show.
    fn prepare_memory(&mut self, _kind: Memory, _bytes: Range<usize>) {}

    /// Tells the frontend where the machine has its memory, for achievements: calls `add`
    /// with an address and the block that begins there. Needed where the blocks of
    /// [`memory`](Self::memory) do not say it. The addresses are those of rcheevos
    /// (`consoleinfo.c`), which gives switched banks places of their own: always the same
    /// bank at an address, whichever one the game has selected.
    ///
    /// Asked once per game. The blocks must not move while it is loaded, not on a reset and
    /// not when a state is loaded either. An address has to be a multiple of its block's
    /// length, rounded up to a power of two.
    fn memory_map(&mut self, _add: &mut dyn FnMut(u32, &mut [u8])) {}

    /// Something to tell the user, once.
    fn message(&mut self) -> Option<String> {
        None
    }

    /// Memory that lives in a file of its own in the frontend's save directory, next to the
    /// one for [`Memory::Battery`]: the file's name, and the memory. The frontend can look at
    /// it as [`MEMORY_SAVE_FILE`](crate::libretro_types::MEMORY_SAVE_FILE).
    fn save_file(&mut self) -> Option<(&'static str, &mut [u8])> {
        None
    }

    /// The same for a machine that writes such a file itself, into the
    /// [save directory](Self::set_save_directory): what is in it once it is up to date.
    fn own_save_file(&mut self) -> Option<&mut [u8]> {
        None
    }

    /// The name of the file of [`own_save_file`](Self::own_save_file), for a frontend that
    /// cannot wait until the machine writes it; `None` if the machine leaves the file as it is,
    /// because it could not read it.
    fn own_save_file_name(&self) -> Option<&'static str> {
        None
    }

    /// The name of the file of [`save_file`](Self::save_file), if it depends on the game. Asked
    /// once, after the start.
    fn save_file_name(&self) -> Option<String> {
        None
    }

    /// More memories with files of their own, for machines with several cards: the files'
    /// names, and the memories. Always the same ones in the same order. A file appears once
    /// its memory changes.
    fn more_save_files(&mut self) -> Vec<(String, &mut [u8])> {
        Vec::new()
    }

    /// The frontend's save directory, for machines whose programs make files of their own
    /// there, such as a memory stick. Called once after the start, and not at all where there
    /// is no directory: then the files are only in memory.
    fn set_save_directory(&mut self, _directory: &Path) {}

    /// For a frontend that keeps those files itself because it has no directory: another
    /// number each time that something in [`kept_files`](Self::kept_files) has changed.
    /// Asked after every frame.
    fn kept_files_version(&self) -> u32 {
        0
    }

    /// All files that programs have made or found, without what is only half written.
    fn kept_files(&self) -> Vec<KeptFile<'_>> {
        Vec::new()
    }

    /// What such a frontend has kept. Called once, after the start and before the first
    /// frame, also if there are no files. They come from outside: one that the machine cannot
    /// use is not in [`kept_files`](Self::kept_files) afterwards. An error is shown to the
    /// user, and the game does not go on.
    fn set_kept_files(&mut self, _files: &[KeptFile<'_>]) -> Result<(), String> {
        Ok(())
    }

    fn discs(&mut self) -> Option<&mut dyn DiscDrive> {
        None
    }

    /// Strength of the strong and the weak motor per port.
    fn rumble(&self) -> [[u16; 2]; MAX_PORTS] {
        [[0; 2]; MAX_PORTS]
    }
}
