//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{
    local_time, AvInfo, Content, Input, Machine, Memory, Outputs, Picture, MAX_PORTS,
};

use crate::cartridge::Cartridge;
use crate::chips::set_host_time;
use crate::console::Console;
use crate::ppu::{MAX_LINES, MAX_WIDTH};

const LINE_CLOCKS: f64 = 1364.0;
const SAMPLE_RATE: f64 = 32_040.0;
/// `RETRO_DEVICE_SUBCLASS(RETRO_DEVICE_JOYPAD, 0)`, the number Snes9x uses, too. A multitap
/// in the second port carries controllers 2 to 5, the libretro ports 1 to 4.
const DEVICE_MULTITAP: c_uint = 257;

fn has_multitap(devices: &[c_uint; MAX_PORTS]) -> bool {
    devices[1] == DEVICE_MULTITAP
}

/// Tells cartridge clocks the user's local time.
fn update_clock() {
    if let Some(seconds) = local_time() {
        set_host_time(seconds);
    }
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_snes";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"sfc|smc";
    /// libretro numbers the buttons in the SNES's own serial order: B to R.
    const BUTTONS: c_uint = 12;

    fn load(content: &Content<'_>, firmware: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let cartridge = Cartridge::parse(content.data, firmware).ok()?;
        update_clock();
        Some(Self::new(&cartridge))
    }

    fn av_info(machine: Option<&Self>) -> AvInfo {
        let (hz, lines) = if machine.is_some_and(Self::is_pal) {
            (21_281_370.0, 312.0)
        } else {
            (21_477_272.0, 262.0)
        };
        AvInfo {
            width: 256,
            height: 224,
            max_width: MAX_WIDTH,
            max_height: MAX_LINES,
            aspect_ratio: 4.0 / 3.0,
            fps: hz / (LINE_CLOCKS * lines),
            sample_rate: SAMPLE_RATE,
        }
    }

    fn is_pal(&self) -> bool {
        Self::is_pal(self)
    }

    fn ports(devices: &[c_uint; MAX_PORTS]) -> usize {
        if has_multitap(devices) {
            5
        } else {
            2
        }
    }

    fn reset(&mut self) {
        Self::reset(self);
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        if !self.clock_memory().is_empty() {
            update_clock();
        }
        // The console reads B first, from the top bit.
        let pad = |port: usize| input.pads[port].reverse_bits();
        self.set_muted(!outputs.audio);
        self.set_multitap(has_multitap(&input.devices).then(|| [2, 3, 4].map(pad)));
        self.run_frame([pad(0), pad(1)], outputs.video);
    }

    fn picture(&mut self) -> Picture<'_> {
        let (pixels, width, height) = Self::picture(self);
        Picture {
            pixels,
            width,
            height,
            stride: MAX_WIDTH,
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
}

nostyra_core_kit::export_libretro_core!(Console);
