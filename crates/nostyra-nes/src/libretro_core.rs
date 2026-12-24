//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{AvInfo, Content, Input, Machine, Memory, Outputs, Picture, MAX_PORTS};

use crate::cartridge::{Cartridge, Region};
use crate::console::{cpu_hz, Console};
use crate::ppu::{HEIGHT, WIDTH};
use crate::synth::SAMPLE_RATE;

/// `RETRO_DEVICE_SUBCLASS(RETRO_DEVICE_JOYPAD, 0)`, the number Mesen uses, too. On the third
/// or fourth port it stands for the Four Score, which has all four controllers.
const DEVICE_FOUR_SCORE: c_uint = 257;

/// Where libretro has the NES's buttons, in the console's order: A, B, Select, Start, up,
/// down, left, right.
const BUTTONS: [u32; 8] = [8, 0, 2, 3, 4, 5, 6, 7];

fn has_four_score(devices: &[c_uint; MAX_PORTS]) -> bool {
    devices[2..4].contains(&DEVICE_FOUR_SCORE)
}

fn buttons(pad: u16) -> u8 {
    BUTTONS
        .iter()
        .enumerate()
        .fold(0, |held, (bit, id)| held | ((pad >> id & 1) as u8) << bit)
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_nes";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"nes";
    /// Up to A.
    const BUTTONS: c_uint = 9;

    fn load(content: &Content<'_>, _firmware: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        Self::new(&Cartridge::parse(content.data, content.path)?)
    }

    fn av_info(machine: Option<&Self>) -> AvInfo {
        let region = machine.map_or(Region::Ntsc, Self::region);
        // NTSC consoles leave out a dot every other frame. Pixels are not square.
        let (cycles, pixel_aspect) = match region {
            Region::Ntsc => ((341.0 * 262.0 - 0.5) / 3.0, 8.0 / 7.0),
            Region::Pal => (341.0 * 312.0 / 3.2, 1.3862),
            Region::Dendy => (341.0 * 312.0 / 3.0, 1.3862),
        };
        AvInfo {
            width: WIDTH,
            height: HEIGHT,
            max_width: WIDTH,
            max_height: HEIGHT,
            aspect_ratio: (WIDTH as f64 * pixel_aspect / HEIGHT as f64) as f32,
            fps: cpu_hz(region) / cycles,
            sample_rate: SAMPLE_RATE,
        }
    }

    fn is_pal(&self) -> bool {
        self.region() != Region::Ntsc
    }

    fn ports(devices: &[c_uint; MAX_PORTS]) -> usize {
        if has_four_score(devices) {
            4
        } else {
            2
        }
    }

    fn reset(&mut self) {
        Self::reset(self);
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        let pads = std::array::from_fn(|port| buttons(input.pads[port]));
        self.hold_buttons(pads, has_four_score(&input.devices));
        self.set_muted(!outputs.audio);
        self.run_frame(outputs.video);
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: self.pixels(),
            width: WIDTH,
            height: HEIGHT,
            stride: WIDTH,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        Self::audio(self)
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Battery => self.battery_ram(),
            Memory::Clock => &mut [],
            Memory::Work => self.work_ram(),
        }
    }

    fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        Self::memory_map(self, add);
    }
}

nostyra_core_kit::export_libretro_core!(Console);
