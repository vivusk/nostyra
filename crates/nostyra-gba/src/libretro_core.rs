//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{
    local_time, AvInfo, Content, Input, Machine, Memory, Outputs, Picture, MAX_PORTS,
};

use crate::cartridge::Cartridge;
use crate::console::{Console, CLOCK_RATE, HEIGHT, WIDTH};
use crate::ppu::FRAME;
use crate::sound::SAMPLE_RATE;

/// libretro numbers of the buttons, in the console's order: A, B, Select, Start, right,
/// left, up, down, R, L.
const BUTTONS: [u16; 10] = [8, 0, 2, 3, 7, 6, 4, 5, 11, 10];

fn console_keys(pad: u16) -> u16 {
    (0..10).fold(0, |keys, i| keys | (pad >> BUTTONS[i] & 1) << i)
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_gba";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"gba";
    const BUTTONS: c_uint = 12;

    fn load(content: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let cartridge = Cartridge::parse(content.data).ok()?;
        Some(Self::new(&cartridge))
    }

    fn av_info(_: Option<&Self>) -> AvInfo {
        AvInfo {
            width: WIDTH,
            height: HEIGHT,
            max_width: WIDTH,
            max_height: HEIGHT,
            aspect_ratio: WIDTH as f32 / HEIGHT as f32,
            fps: f64::from(CLOCK_RATE) / FRAME as f64,
            sample_rate: SAMPLE_RATE.into(),
        }
    }

    fn ports(_: &[c_uint; MAX_PORTS]) -> usize {
        1
    }

    fn reset(&mut self) {
        Self::reset(self);
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        if self.has_clock() {
            self.set_time(local_time());
        }
        self.set_muted(!outputs.audio);
        self.run_frame(console_keys(input.pads[0]), outputs.video);
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: Self::picture(self),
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
