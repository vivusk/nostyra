//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};
use std::ops::Range;

use nostyra_core_kit::{
    AvInfo, Content, Input, Machine, Memory, Outputs, Picture, Startup, MAX_PORTS,
};

use crate::ai::{NTSC_CLOCK, PAL_CLOCK, RATE};
use crate::console::Console;
use crate::paks::Plugged;
use crate::vi::{MAX_HEIGHT, MAX_WIDTH};

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_n64";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"n64|v64|z64";
    const BUTTONS: c_uint = 14;
    const HAS_STICKS: bool = true;
    const HAS_RUMBLE: bool = true;

    const OPTIONS: &'static [(&'static CStr, &'static CStr)] = &[
        (
            c"nostyra_n64_drawing_thread",
            c"Draw on a second processor; enabled|disabled",
        ),
        (
            c"nostyra_n64_pak1",
            c"In controller 1; automatic|controller pak|rumble pak",
        ),
    ];

    fn load(content: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        Self::new(content.data)
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        let mut console = Self::new(startup.content.data).ok_or_else(String::new)?;
        let choice = (startup.option)(c"nostyra_n64_drawing_thread");
        console.draw_on_a_thread(choice.as_deref() != Some("disabled"));
        console.si.paks.first = match (startup.option)(c"nostyra_n64_pak1").as_deref() {
            Some("controller pak") => Plugged::Memory,
            Some("rumble pak") => Plugged::Motor,
            _ => console.si.paks.first,
        };
        Ok(console)
    }

    fn av_info(console: Option<&Self>) -> AvInfo {
        AvInfo {
            width: 320,
            height: 240,
            max_width: MAX_WIDTH,
            max_height: MAX_HEIGHT,
            aspect_ratio: 4.0 / 3.0,
            // Two fields have 525 lines of 3094 clocks each, or 625 of 3178, and pictures
            // that are not interlaced have one line more.
            fps: if console.is_some_and(Self::is_pal) {
                PAL_CLOCK as f64 / (313.0 * 3178.0)
            } else {
                NTSC_CLOCK as f64 / (263.0 * 3094.0)
            },
            sample_rate: RATE as f64,
        }
    }

    fn ports(_: &[c_uint; MAX_PORTS]) -> usize {
        4
    }

    fn is_pal(&self) -> bool {
        self.cartridge.is_pal
    }

    fn reset(&mut self) {
        self.restart();
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        self.run_frame(input, outputs);
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: &self.vi.pixels,
            width: self.vi.width,
            height: self.vi.height,
            stride: MAX_WIDTH,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.ai.samples
    }

    fn rumble(&self) -> [[u16; 2]; MAX_PORTS] {
        // There is one motor, and it only turns or stands still.
        std::array::from_fn(|port| {
            let turns = port < 4 && self.si.paks.is_turning(port);
            [if turns { 0xFFFF } else { 0 }, 0]
        })
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Battery => &mut self.saves.bytes[..],
            Memory::Clock => &mut [],
            Memory::Work => {
                // Two machines on a network compare it, so nothing may be missing.
                self.recall_drawing();
                &mut self.ram.bytes[..]
            }
        }
    }

    fn memory_place(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Work => &mut self.ram.bytes[..],
            _ => self.memory(kind),
        }
    }

    fn prepare_memory(&mut self, kind: Memory, bytes: Range<usize>) {
        if kind == Memory::Work {
            self.before_reading(bytes.start, bytes.len());
        }
    }
}

nostyra_core_kit::export_libretro_core!(Console);
