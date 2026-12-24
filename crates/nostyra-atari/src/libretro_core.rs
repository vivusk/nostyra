//! Both consoles as one libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{AvInfo, Content, Input, Machine, Memory, Outputs, Picture, MAX_PORTS};

use crate::cart7800::header;
use crate::console2600::{Console2600, CPU_HZ_NTSC, CPU_HZ_PAL};
use crate::console7800::Console7800;
use crate::maria;
use crate::synth::SAMPLE_RATE;
use crate::tia::{HEIGHT, PICTURE_WIDTH};

/// Whichever console the game is for.
pub enum Console {
    /// With the samples of the last frame.
    Atari2600(Box<Console2600>, Vec<i16>),
    Atari7800(Box<Console7800>),
}

/// Whether a game is for the 7800. Both consoles' files can be called `.bin`.
fn is_for_7800(content: &Content<'_>) -> bool {
    let extension = content.path.and_then(|path| path.rsplit('.').next());
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("a78") => true,
        Some("a26") => false,
        _ => header::is_for_7800(content.data),
    }
}

/// Up, down, left and right, as libretro numbers them.
const UP_DOWN: u16 = 0b11 << 4;
const LEFT_RIGHT: u16 = 0b11 << 6;

/// The first four pads. A stick cannot lean to both sides, and games did not expect it:
/// neither counts then.
fn pads(input: &Input) -> [u16; 4] {
    std::array::from_fn(|i| {
        [UP_DOWN, LEFT_RIGHT]
            .into_iter()
            .fold(input.pads[i], |pad, both| {
                if pad & both == both {
                    pad & !both
                } else {
                    pad
                }
            })
    })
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
        if is_for_7800(content) {
            let console = Console7800::new(content.data, content.path)?;
            Some(Self::Atari7800(Box::new(console)))
        } else {
            let console = Console2600::new(content.data, content.path)?;
            Some(Self::Atari2600(Box::new(console), Vec::new()))
        }
    }

    fn av_info(machine: Option<&Self>) -> AvInfo {
        match machine {
            Some(Self::Atari7800(console)) => {
                let television = console.television;
                AvInfo {
                    width: maria::WIDTH,
                    height: television.height,
                    max_width: maria::WIDTH,
                    max_height: maria::HEIGHT,
                    aspect_ratio: television.aspect_ratio,
                    fps: television.hz / f64::from(maria::LINE * television.lines),
                    sample_rate: SAMPLE_RATE,
                }
            }
            Some(Self::Atari2600(console, _)) => {
                av_info_2600(console.is_pal, console.lines, console.bus.tia.screen.height)
            }
            None => av_info_2600(false, 262, 228),
        }
    }

    fn ports(_devices: &[c_uint; MAX_PORTS]) -> usize {
        4
    }

    fn is_pal(&self) -> bool {
        match self {
            Self::Atari2600(console, _) => console.is_pal,
            Self::Atari7800(console) => console.is_pal(),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Atari2600(console, _) => console.reset(),
            Self::Atari7800(console) => console.reset(),
        }
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        match self {
            Self::Atari2600(console, samples) => {
                console.bus.controls.pads = pads(input);
                console.bus.tia.audio.muted = !outputs.audio;
                console.run_frame(outputs.video);
                console.bus.tia.audio.samples(samples);
            }
            Self::Atari7800(console) => {
                console.bus.controls.pads = pads(input);
                console.bus.synth.muted = !outputs.audio;
                console.run_frame(outputs.video);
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
            Self::Atari7800(console) => Picture {
                pixels: &console.bus.maria.display.pixels,
                width: maria::WIDTH,
                height: console.television.height,
                stride: maria::WIDTH,
            },
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        match self {
            Self::Atari2600(_, samples) => samples,
            Self::Atari7800(console) => &mut console.bus.synth.samples,
        }
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match (self, kind) {
            (Self::Atari2600(console, _), Memory::Work) => &mut console.bus.ram,
            (Self::Atari7800(console), Memory::Work) => console.bus.memory.view(),
            _ => &mut [],
        }
    }
}

fn av_info_2600(is_pal: bool, lines: i32, height: usize) -> AvInfo {
    let hz = if is_pal { CPU_HZ_PAL } else { CPU_HZ_NTSC };
    // Pixels are wider than high, and not by the same on both kinds of televisions.
    let pixel = if is_pal { 2.0793 } else { 12.0 / 7.0 };
    AvInfo {
        width: PICTURE_WIDTH,
        height,
        max_width: PICTURE_WIDTH,
        max_height: HEIGHT,
        aspect_ratio: PICTURE_WIDTH as f32 * pixel / height as f32,
        fps: hz / 76.0 / f64::from(lines),
        sample_rate: hz / 38.0,
    }
}

nostyra_core_kit::export_libretro_core!(Console);
