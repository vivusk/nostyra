//! The consoles as one libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{
    AvInfo, Content, Input, Machine, Memory, Outputs, Picture, SavedState, StateCodec, MAX_PORTS,
};

use crate::cartridge8::MAX_BATTERY;
use crate::console8::{Console8, SAMPLE_RATE};
use crate::system::System;
use crate::video8;

/// `RETRO_DEVICE_SUBCLASS`es as Genesis Plus GX numbers them.
const DEVICE_MASTER_TAP: c_uint = 2049;

/// The console a game is for.
pub enum Console {
    EightBit(Box<Console8>),
}

impl SavedState for Console {
    const VERSION: u32 = 1;
    const MAX_BATTERY_RAM: usize = MAX_BATTERY;

    fn tag(&self) -> [u8; 8] {
        match self {
            Self::EightBit(console) => console.system.tag(),
        }
    }

    fn battery_ram_size(&self) -> usize {
        match self {
            Self::EightBit(console) => console.battery_ram_size(),
        }
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        match self {
            Self::EightBit(console) => console.sync_state(codec, battery_ram),
        }
    }
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_sega";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"md|gen|smd|bin|sms|gg|sg";
    const BUTTONS: c_uint = 12;

    fn load(content: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        match System::of_file(content.path) {
            System::MegaDrive => None,
            system => Some(Self::EightBit(Box::new(Console8::new(
                system,
                content.data,
            )?))),
        }
    }

    fn av_info(machine: Option<&Self>) -> AvInfo {
        let Some(Self::EightBit(console)) = machine else {
            return AvInfo {
                width: 320,
                height: 224,
                max_width: 320,
                max_height: 240,
                aspect_ratio: 4.0 / 3.0,
                fps: 59.922_743,
                sample_rate: SAMPLE_RATE,
            };
        };
        let (_, width, height) = console.picture();
        AvInfo {
            width,
            height,
            max_width: video8::WIDTH,
            max_height: video8::MAX_HEIGHT,
            // The same as Genesis Plus GX: 8:7 pixels, and the Game Gear's 4:3 screen.
            aspect_ratio: if width == 160 { 4.0 / 3.0 } else { 32.0 / 21.0 },
            fps: console.fps(),
            sample_rate: SAMPLE_RATE,
        }
    }

    fn is_pal(&self) -> bool {
        match self {
            Self::EightBit(console) => console.pal,
        }
    }

    fn ports(devices: &[c_uint; MAX_PORTS]) -> usize {
        if devices[0] == DEVICE_MASTER_TAP {
            5
        } else {
            2
        }
    }

    fn reset(&mut self) {
        match self {
            Self::EightBit(console) => console.reset(),
        }
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        match self {
            Self::EightBit(console) => {
                let tap = input.devices[0] == DEVICE_MASTER_TAP;
                console.run_frame(&input.pads, tap, outputs.video, outputs.audio);
            }
        }
    }

    fn picture(&mut self) -> Picture<'_> {
        match self {
            Self::EightBit(console) => {
                let (pixels, width, height) = console.picture();
                Picture {
                    pixels,
                    width,
                    height,
                    stride: video8::WIDTH,
                }
            }
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        match self {
            Self::EightBit(console) => console.audio(),
        }
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match (self, kind) {
            (Self::EightBit(console), Memory::Battery) => console.battery_ram(),
            (Self::EightBit(console), Memory::Work) => console.work_ram(),
            (_, Memory::Clock) => &mut [],
        }
    }
}

nostyra_core_kit::export_libretro_core!(Console);
