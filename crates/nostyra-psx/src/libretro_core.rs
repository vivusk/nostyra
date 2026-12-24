//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{
    AvInfo, Content, DiscDrive, Input, Machine, Memory, Outputs, Picture, Startup,
};

use crate::beam::frame_rate;
use crate::console::Console;
use crate::scan_out::{View, MAX_HEIGHT, MAX_WIDTH};

const SAMPLE_RATE: u32 = 44_100;
const BIOS_OPTION: &CStr = c"nostyra_psx_bios";

/// libretro numbers of the buttons, in the order of the controller's bits: Select, L3, R3,
/// Start, up, right, down, left, L2, R2, L1, R1, triangle, circle, cross, square.
const PAD_BITS: [u16; 16] = [2, 14, 15, 3, 4, 7, 5, 6, 12, 13, 10, 11, 9, 8, 0, 1];

/// The controller's own form: 0 for a pressed button. Its cross can only be pushed to one
/// side: opposite directions cancel each other.
fn controller_buttons(pad: u16) -> u16 {
    let mut pressed = (0..16).fold(0, |buttons, i| buttons | (pad >> PAD_BITS[i] & 1) << i);
    for both in [0x50, 0xA0] {
        if pressed & both == both {
            pressed &= !both;
        }
    }
    !pressed
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_psx";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"cue|chd|pbp|m3u|bin|iso|img|exe";
    const BUTTONS: c_uint = 16;

    const LOADS_BY_PATH: bool = true;
    const HAS_DISCS: bool = true;
    const CHANGES_FRAME_RATE: bool = true;
    const OPTIONS: &'static [(&'static CStr, &'static CStr)] =
        &[(BIOS_OPTION, c"BIOS; built-in|from file")];

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        let path = startup.content.path.ok_or("The game has no file.")?;
        let wants_file = (startup.option)(BIOS_OPTION).is_some_and(|value| value == "from file");
        Self::open(path.as_ref(), startup.firmware, wants_file)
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

    fn reset(&mut self) {
        Self::reset(self);
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        for (port, &pad) in self.ports.iter_mut().zip(&input.pads) {
            port.pad.buttons = controller_buttons(pad);
        }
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
            Memory::Battery => &mut self.ports[0].card.data[..],
            Memory::Clock => &mut [],
            Memory::Work => &mut self.memory.ram[..],
        }
    }

    fn message(&mut self) -> Option<String> {
        self.message.take()
    }

    fn save_file(&mut self) -> Option<(&'static str, &mut [u8])> {
        Some(("pcsx-card2.mcd", &mut self.ports[1].card.data[..]))
    }

    fn discs(&mut self) -> Option<&mut dyn DiscDrive> {
        (self.discs.count() > 0).then_some(self)
    }
}

impl DiscDrive for Console {
    fn count(&self) -> usize {
        self.discs.count()
    }

    fn index(&self) -> usize {
        self.discs.index()
    }

    fn select(&mut self, index: usize) -> bool {
        self.cdrom.is_open && self.discs.select(index)
    }

    fn is_open(&self) -> bool {
        self.cdrom.is_open
    }

    fn set_open(&mut self, open: bool) {
        self.set_lid(open);
    }

    fn label(&self, index: usize) -> Option<String> {
        self.discs.label(index)
    }
}

nostyra_core_kit::export_libretro_core!(Console);
