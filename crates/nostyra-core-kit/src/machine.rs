//! What a core tells the frontend about its machine.

use std::ffi::{c_uint, CStr};

use crate::libretro_types::DEVICE_JOYPAD;
use crate::SavedState;

/// Controller ports a frontend may set up.
pub const MAX_PORTS: usize = 8;

/// The game file.
pub struct Content<'a> {
    pub data: &'a [u8],
    /// Where it came from, if the frontend says so. Cores for several systems tell them
    /// apart by the extension; the file itself is already in `data`.
    pub path: Option<&'a str>,
}

/// The controllers during one frame.
pub struct Input {
    /// Pressed buttons per port: bit n is the libretro joypad button n (B, Y, Select,
    /// Start, Up, Down, Left, Right, A, X, L, R, ...).
    pub pads: [u16; MAX_PORTS],
    /// What the frontend plugged into each port (`RETRO_DEVICE_*`).
    pub devices: [c_uint; MAX_PORTS],
}

impl Input {
    pub const NONE: Self = Self {
        pads: [0; MAX_PORTS],
        devices: [DEVICE_JOYPAD; MAX_PORTS],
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

/// An emulated machine with a game in it.
pub trait Machine: SavedState + Send + Sized {
    /// Core name, version and file extensions (`"sfc|smc"`).
    const NAME: &'static CStr;
    const CORE_VERSION: &'static CStr;
    const EXTENSIONS: &'static CStr;
    /// How many libretro joypad buttons to ask for, counted from B.
    const BUTTONS: c_uint;

    /// Starts a game; `None` if it is not one this core can run. `firmware` reads a file
    /// from the frontend's system directory.
    fn load(content: &Content<'_>, firmware: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self>;

    /// `None` before a game is loaded.
    fn av_info(machine: Option<&Self>) -> AvInfo;

    fn is_pal(&self) -> bool {
        false
    }

    /// Ports to read, given the plugged-in devices.
    fn ports(_devices: &[c_uint; MAX_PORTS]) -> usize {
        2
    }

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
}
