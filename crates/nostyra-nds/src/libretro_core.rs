//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{AvInfo, Content, Input, Machine, Memory, Outputs, Picture, Startup};

use crate::console::Console;
use crate::memory::{MAIN, MAIN_SIZE};
use crate::video::{HEIGHT, LINES, LINE_TIME, WIDTH};

const CLOCK: f64 = 67_027_964.0;
const SAMPLE_RATE: f64 = 32_768.0;

/// libretro numbers of the buttons in the order of KEYINPUT: A, B, Select, Start, right,
/// left, up, down, R, L.
const KEYS: [u16; 10] = [8, 0, 2, 3, 7, 6, 4, 5, 11, 10];
/// X and Y, the first bits of EXTKEYIN.
const MORE_KEYS: [u16; 2] = [9, 1];

fn collect(pad: u16, buttons: &[u16]) -> u16 {
    let pressed = buttons.iter().enumerate();
    pressed.fold(0, |keys, (i, button)| keys | (pad >> button & 1) << i)
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_nds";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"nds|dsi|ids";
    const BUTTONS: c_uint = 16;
    const HAS_STICKS: bool = true;

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        Self::start(startup.content.data)
    }

    fn av_info(_: Option<&Self>) -> AvInfo {
        AvInfo {
            width: WIDTH,
            height: HEIGHT,
            max_width: WIDTH,
            max_height: HEIGHT,
            aspect_ratio: WIDTH as f32 / HEIGHT as f32,
            fps: CLOCK / (LINE_TIME * u64::from(LINES)) as f64,
            sample_rate: SAMPLE_RATE,
        }
    }

    fn reset(&mut self) {
        if let Ok(console) = Self::start(&self.rom) {
            // The frontend knows where the memory lies.
            let Console { memory, .. } = &console;
            self.memory.bytes.copy_from_slice(&memory.bytes[..]);
            let bytes = std::mem::replace(&mut self.memory.bytes, crate::memory::zeroed());
            *self = console;
            self.memory.bytes = bytes;
        }
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        let pad = input.pads[0];
        self.keys = [
            0x3FF & !collect(pad, &KEYS),
            0x7F & !collect(pad, &MORE_KEYS),
        ];
        self.is_visible = outputs.video;
        self.run_frame();
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: &self.picture,
            width: WIDTH,
            height: HEIGHT,
            stride: WIDTH,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.audio
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Battery | Memory::Clock => &mut [],
            Memory::Work => &mut self.memory.bytes[MAIN..MAIN + MAIN_SIZE],
        }
    }
}

nostyra_core_kit::export_libretro_core!(Console);
