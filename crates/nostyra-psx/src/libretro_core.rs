//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{
    AvInfo, Content, DiscDrive, Input, Machine, Memory, Outputs, Picture, Startup, MAX_PORTS,
};

use crate::beam::frame_rate;
use crate::console::Console;
use crate::pad::{Kind, Pad};
use crate::port::SLOTS;
use crate::scan_out::{View, MAX_HEIGHT, MAX_WIDTH};

const SAMPLE_RATE: u32 = 44_100;
const BIOS_OPTION: &CStr = c"nostyra_psx_bios";
const PAD_OPTION: &CStr = c"nostyra_psx_controllers";
const MULTITAP_OPTION: &CStr = c"nostyra_psx_multitap";
/// `RETRO_DEVICE_NONE`.
const NO_DEVICE: c_uint = 0;
/// `RETRO_DEVICE_SUBCLASS(RETRO_DEVICE_ANALOG, 1)`: the usual controller, after its analog
/// button was pressed.
const STICKS_ON: c_uint = 2 << 8 | 5;
/// How far the left stick has to be pushed to count as the cross.
const HALF_WAY: i16 = i16::MAX / 2;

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

/// The left stick as buttons of the cross, for libretro: up, down, left, right from 4 on.
fn stick_as_cross([right, down]: [i16; 2]) -> u16 {
    [
        down <= -HALF_WAY,
        down >= HALF_WAY,
        right <= -HALF_WAY,
        right >= HALF_WAY,
    ]
    .into_iter()
    .zip(4..)
    .fold(0, |pad, (is_pushed, id)| pad | u16::from(is_pushed) << id)
}

impl Console {
    /// Plugs in new controllers, and adaptors for four of them.
    pub fn plug(&mut self, kind: Kind, adaptors: [bool; 2]) {
        self.plugged = (kind, adaptors);
        for port in &mut self.ports {
            port.pads = [kind; SLOTS].map(Pad::new);
        }
        self.plug_in();
    }

    /// The controllers in the order of the players.
    fn players(&mut self) -> impl Iterator<Item = &mut Pad> {
        self.ports.iter_mut().flat_map(|port| {
            let places = port.places();
            &mut port.pads[..places]
        })
    }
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
    const HAS_STICKS: bool = true;
    const HAS_RUMBLE: bool = true;
    const HAS_DISCS: bool = true;
    const CHANGES_FRAME_RATE: bool = true;
    const OPTIONS: &'static [(&'static CStr, &'static CStr)] = &[
        (BIOS_OPTION, c"BIOS; built-in|from file"),
        (
            PAD_OPTION,
            c"Controllers; dualshock|dualshock, analog on|digital",
        ),
        (MULTITAP_OPTION, c"Multitap; none|port 1|port 2|both ports"),
    ];

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        let path = startup.content.path.ok_or("The game has no file.")?;
        let wants_file = (startup.option)(BIOS_OPTION).is_some_and(|value| value == "from file");
        let mut console = Self::open(path.as_ref(), startup.firmware, wants_file)?;
        let kind = match (startup.option)(PAD_OPTION).as_deref() {
            Some("dualshock, analog on") => Kind::Analog,
            Some("digital") => Kind::Digital,
            _ => Kind::DualShock,
        };
        let adaptors = match (startup.option)(MULTITAP_OPTION).as_deref() {
            Some("port 1") => [true, false],
            Some("port 2") => [false, true],
            Some("both ports") => [true; 2],
            _ => [false; 2],
        };
        console.plug(kind, adaptors);
        Ok(console)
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

    /// Two players, or up to eight with adaptors: those at the first port come first.
    fn ports(_: &[c_uint; MAX_PORTS]) -> usize {
        MAX_PORTS
    }

    fn is_pal(&self) -> bool {
        self.gpu.beam.pal
    }

    fn device_changed(&mut self, port: usize, device: c_uint) {
        if let Some(pad) = self.players().nth(port).filter(|_| device != NO_DEVICE) {
            pad.switch_sticks(device == STICKS_ON);
        }
    }

    fn reset(&mut self) {
        Self::reset(self);
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        for (player, pad) in self.players().enumerate() {
            let [right, down, ..] = input.sticks[player];
            let cross = if pad.uses_sticks() {
                0
            } else {
                stick_as_cross([right, down])
            };
            pad.buttons = controller_buttons(input.pads[player] | cross);
            let [left_x, left_y, right_x, right_y] =
                input.sticks[player].map(|axis| ((i32::from(axis) + 0x8000) >> 8) as u8);
            pad.sticks = [right_x, right_y, left_x, left_y];
            pad.is_connected = input.devices[player] != NO_DEVICE;
        }
        self.is_audible = outputs.audio;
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

    fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        add(0, &mut self.memory.ram[..]);
        add(0x1F80_0000, &mut self.memory.scratchpad);
    }

    fn message(&mut self) -> Option<String> {
        self.message.take()
    }

    fn save_file(&mut self) -> Option<(&'static str, &mut [u8])> {
        Some(("pcsx-card2.mcd", &mut self.ports[1].card.data[..]))
    }

    fn rumble(&self) -> [[u16; 2]; MAX_PORTS] {
        let mut rumble = [[0; 2]; MAX_PORTS];
        let pads = self
            .ports
            .iter()
            .flat_map(|port| &port.pads[..port.places()]);
        for (rumble, pad) in rumble.iter_mut().zip(pads) {
            *rumble = [
                u16::from(pad.large_motor) * 0x101,
                u16::from(pad.small_motor) * 0xFFFF,
            ];
        }
        rumble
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
