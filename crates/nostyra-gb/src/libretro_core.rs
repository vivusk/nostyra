//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{AvInfo, Content, Input, Machine, Memory, Outputs, Picture, MAX_PORTS};

use crate::bus::CLOCK_RATE;
use crate::cartridge::Cartridge;
use crate::clock::unix_time;
use crate::console::Console;
use crate::ppu::{HEIGHT, WIDTH};
use crate::ppu_timing::FRAME;
use crate::sound::SAMPLE_RATE;

/// libretro numbers of the buttons, in the console's order: right, left, up, down, A, B,
/// Select, Start.
const BUTTONS: [u16; 8] = [7, 6, 4, 5, 8, 0, 2, 3];

/// The console's cross can only be pushed to one side: opposite directions cancel each other,
/// as in mGBA. Games are not made for both at once.
fn console_buttons(pad: u16) -> u8 {
    let buttons = (0..8).fold(0, |buttons, i| {
        buttons | ((pad >> BUTTONS[i] & 1) as u8) << i
    });
    [0b0011, 0b1100].into_iter().fold(buttons, |buttons, both| {
        if buttons & both == both {
            buttons & !both
        } else {
            buttons
        }
    })
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_gb";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"gb|gbc";
    const BUTTONS: c_uint = 9;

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
            fps: CLOCK_RATE as f64 / FRAME as f64,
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
        if self.needs_time() {
            self.update_clocks(unix_time());
        }
        let buttons = console_buttons(input.pads[0]);
        let axis = |positive: u8, negative: u8| {
            (buttons >> positive & 1) as i8 - (buttons >> negative & 1) as i8
        };
        self.tilt(axis(1, 0), axis(2, 3));
        self.set_muted(!outputs.audio);
        self.run_frame(buttons, outputs.video);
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
            Memory::Clock => self.clock_memory(),
            Memory::Work => self.work_ram(),
        }
    }

    fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        Self::memory_map(self, add);
    }
}

nostyra_core_kit::export_libretro_core!(Console);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opposite_directions_cancel_each_other() {
        // libretro: up 4, down 5, left 6, right 7, A 8.
        let press = |numbers: &[u16]| console_buttons(numbers.iter().map(|n| 1 << n).sum());
        assert_eq!(press(&[7]), 0x01);
        assert_eq!(press(&[6, 4, 8]), 0x16);
        assert_eq!(press(&[6, 7]), 0);
        assert_eq!(press(&[4, 5, 6]), 0x02);
        assert_eq!(press(&[4, 5, 6, 7, 8]), 0x10);
    }
}
