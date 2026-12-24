//! The consoles as one libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{
    AvInfo, Content, Input, Machine, Memory, Outputs, Picture, SavedState, StateCodec, MAX_PORTS,
};

use crate::console8::{Console8, SAMPLE_RATE};
use crate::megadrive::{self, MegaDrive, Plugged};
use crate::system::System;
use crate::vdp;
use crate::video8;

/// `RETRO_DEVICE_SUBCLASS`es as Genesis Plus GX numbers them.
const DEVICE_MASTER_TAP: c_uint = 2049;
const DEVICE_THREE_BUTTONS: c_uint = 257;
const DEVICE_SIX_BUTTONS: c_uint = 513;
const DEVICE_FOUR_WAY: c_uint = 1025;
const DEVICE_FOUR_WAY_SIX: c_uint = 1281;
const DEVICE_TEAM: c_uint = 1537;
const DEVICE_TEAM_SIX: c_uint = 1793;

/// The console a game is for.
pub enum Console {
    EightBit(Box<Console8>),
    MegaDrive(Box<MegaDrive>),
}

impl SavedState for Console {
    const VERSION: u32 = 1;
    const MAX_BATTERY_RAM: usize = megadrive::MAX_BATTERY;

    fn tag(&self) -> [u8; 8] {
        match self {
            Self::EightBit(console) => console.system.tag(),
            Self::MegaDrive(_) => System::MegaDrive.tag(),
        }
    }

    fn battery_ram_size(&self) -> usize {
        match self {
            Self::EightBit(console) => console.battery_ram_size(),
            Self::MegaDrive(console) => console.battery_ram_size(),
        }
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        match self {
            Self::EightBit(console) => console.sync_state(codec, battery_ram),
            Self::MegaDrive(console) => console.sync_state(codec, battery_ram),
        }
    }
}

#[cfg(test)]
impl Console {
    /// Clears what only the ear notices: it stands still while nobody listens.
    pub fn forget_sound(&mut self) {
        match self {
            Self::EightBit(console) => console.forget_sound(),
            Self::MegaDrive(console) => console.forget_sound(),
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
            System::MegaDrive => Some(Self::MegaDrive(Box::new(MegaDrive::new(content.data)?))),
            system => Some(Self::EightBit(Box::new(Console8::new(
                system,
                content.data,
            )?))),
        }
    }

    fn av_info(machine: Option<&Self>) -> AvInfo {
        let console = match machine {
            Some(Self::EightBit(console)) => console,
            Some(Self::MegaDrive(console)) => return megadrive_av_info(console),
            None => {
                return AvInfo {
                    width: 320,
                    height: 224,
                    max_width: 320,
                    max_height: 240,
                    aspect_ratio: 4.0 / 3.0,
                    fps: 59.922_743,
                    sample_rate: SAMPLE_RATE,
                }
            }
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
            Self::MegaDrive(console) => console.pal,
        }
    }

    fn ports(devices: &[c_uint; MAX_PORTS]) -> usize {
        match devices[0] {
            DEVICE_MASTER_TAP => 5,
            DEVICE_FOUR_WAY | DEVICE_FOUR_WAY_SIX | DEVICE_TEAM | DEVICE_TEAM_SIX => 8,
            _ if matches!(devices[1], DEVICE_TEAM | DEVICE_TEAM_SIX) => 5,
            // Some cartridges have ports for two more players.
            _ => 4,
        }
    }

    fn reset(&mut self) {
        match self {
            Self::EightBit(console) => console.reset(),
            Self::MegaDrive(console) => console.reset(),
        }
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        match self {
            Self::EightBit(console) => {
                let tap = input.devices[0] == DEVICE_MASTER_TAP;
                console.run_frame(&input.pads, tap, outputs.video, outputs.audio);
            }
            Self::MegaDrive(console) => {
                let plugged = plugged_in(input.devices, console.six_buttons);
                console.run_frame(&input.pads, plugged, outputs.video, outputs.audio);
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
            Self::MegaDrive(console) => {
                let (pixels, width, height) = console.picture();
                Picture {
                    pixels,
                    width,
                    height,
                    stride: vdp::WIDTH,
                }
            }
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        match self {
            Self::EightBit(console) => console.audio(),
            Self::MegaDrive(console) => console.audio(),
        }
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match (self, kind) {
            (Self::EightBit(console), Memory::Battery) => console.battery_ram(),
            (Self::EightBit(console), Memory::Work) => console.work_ram(),
            (Self::MegaDrive(console), Memory::Battery) => console.battery_ram(),
            (Self::MegaDrive(console), Memory::Work) => console.work_ram(),
            (_, Memory::Clock) => &mut [],
        }
    }
}

/// What is in the Mega Drive's two ports. A box for four players takes the numbers of four.
fn plugged_in(devices: [c_uint; MAX_PORTS], six_buttons: bool) -> [Plugged; 2] {
    if matches!(devices[0], DEVICE_FOUR_WAY | DEVICE_FOUR_WAY_SIX) {
        return [Plugged::FourWayFirst, Plugged::FourWaySecond];
    }
    let mut player = 0;
    [devices[0], devices[1]].map(|device| {
        let first = player;
        player += 1;
        match device {
            0 => Plugged::Nothing,
            DEVICE_TEAM | DEVICE_TEAM_SIX => {
                player += 3;
                Plugged::TeamPlayer(first, device == DEVICE_TEAM_SIX)
            }
            DEVICE_THREE_BUTTONS => Plugged::Pad(first, false),
            DEVICE_SIX_BUTTONS => Plugged::Pad(first, true),
            _ => Plugged::Pad(first, six_buttons),
        }
    })
}

fn megadrive_av_info(console: &MegaDrive) -> AvInfo {
    let (_, width, height) = console.picture();
    AvInfo {
        width,
        height,
        max_width: vdp::WIDTH,
        max_height: vdp::MAX_HEIGHT,
        aspect_ratio: 4.0 / 3.0,
        fps: console.fps(),
        sample_rate: console.sample_rate(),
    }
}

nostyra_core_kit::export_libretro_core!(Console);
