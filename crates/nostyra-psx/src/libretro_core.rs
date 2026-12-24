//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{AvInfo, Content, Input, Machine, Memory, Outputs, Picture};

use crate::beam::frame_rate;
use crate::console::Console;
use crate::scan_out::{View, MAX_HEIGHT, MAX_WIDTH};

const SAMPLE_RATE: u32 = 44_100;

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_psx";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"exe";
    const BUTTONS: c_uint = 16;

    fn load(content: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let mut console = Self::new(false);
        console.start_program(content.data).then_some(console)
    }

    fn av_info(console: Option<&Self>) -> AvInfo {
        AvInfo {
            width: 320,
            height: 240,
            max_width: MAX_WIDTH,
            max_height: MAX_HEIGHT,
            aspect_ratio: 4.0 / 3.0,
            fps: console.map_or(60.0, |console| {
                frame_rate(console.gpu.beam.pal, console.gpu.beam.interlaced)
            }),
            sample_rate: SAMPLE_RATE.into(),
        }
    }

    fn is_pal(&self) -> bool {
        self.gpu.beam.pal
    }

    fn reset(&mut self) {}

    fn step(&mut self, _: &Input, outputs: Outputs) {
        self.run_frame();
        if outputs.video {
            self.view = self.gpu.scan_out(&mut self.picture);
        }
    }

    fn picture(&mut self) -> Picture<'_> {
        let View { width, height, .. } = self.view;
        Picture {
            pixels: &self.picture,
            width,
            height,
            stride: width,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.audio
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Battery | Memory::Clock => &mut [],
            Memory::Work => &mut self.memory.ram[..],
        }
    }
}

nostyra_core_kit::export_libretro_core!(Console);
