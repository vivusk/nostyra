//! Both consoles as one libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{AvInfo, Content, Input, Machine, Memory, Outputs, Picture, MAX_PORTS};

use crate::console2600::{Console2600, CPU_HZ_NTSC, CPU_HZ_PAL};
use crate::tia::{HEIGHT, PICTURE_WIDTH};

/// Whichever console the game is for.
pub enum Console {
    Atari2600(Box<Console2600>, Vec<i16>),
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_atari";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"a26|a78|bin";
    const BUTTONS: c_uint = 16;

    fn load(content: &Content<'_>, _firmware: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let console = Console2600::new(content.data, content.path)?;
        Some(Self::Atari2600(Box::new(console), Vec::new()))
    }

    fn av_info(machine: Option<&Self>) -> AvInfo {
        let (pal, lines, height) = match machine {
            Some(Self::Atari2600(c, _)) => (c.is_pal, c.lines, c.bus.tia.screen.height),
            None => (false, 262, 228),
        };
        let hz = if pal { CPU_HZ_PAL } else { CPU_HZ_NTSC };
        AvInfo {
            width: PICTURE_WIDTH,
            height,
            max_width: PICTURE_WIDTH,
            max_height: HEIGHT,
            aspect_ratio: 4.0 / 3.0,
            fps: hz / 76.0 / f64::from(lines),
            sample_rate: hz / 38.0,
        }
    }

    fn ports(_devices: &[c_uint; MAX_PORTS]) -> usize {
        4
    }

    fn is_pal(&self) -> bool {
        match self {
            Self::Atari2600(console, _) => console.is_pal,
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Atari2600(console, _) => console.reset(),
        }
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        match self {
            Self::Atari2600(console, samples) => {
                console.bus.controls.pads.copy_from_slice(&input.pads[..4]);
                console.bus.tia.audio.muted = !outputs.audio;
                console.run_frame(outputs.video);
                console.bus.tia.audio.samples(samples);
            }
        }
    }

    fn picture(&mut self) -> Picture<'_> {
        match self {
            Self::Atari2600(console, _) => Picture {
                pixels: &console.bus.tia.screen.pixels,
                width: PICTURE_WIDTH,
                height: console.bus.tia.screen.height,
                stride: PICTURE_WIDTH,
            },
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        match self {
            Self::Atari2600(_, samples) => samples,
        }
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match (self, kind) {
            (Self::Atari2600(console, _), Memory::Work) => &mut console.bus.ram,
            _ => &mut [],
        }
    }
}

nostyra_core_kit::export_libretro_core!(Console);
