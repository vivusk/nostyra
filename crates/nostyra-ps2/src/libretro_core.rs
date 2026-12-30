//! `Player` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::state_codec::StateCodec;
use nostyra_core_kit::{
    AvInfo, Content, Input, Machine, Memory, Outputs, Picture, SavedState, Startup, MAX_PORTS,
};

use crate::gs::show::LARGEST;
use crate::player::{Player, CARD_FILE};

const GRAPHICS_OPTION: &CStr = c"nostyra_ps2_graphics";
/// `RETRO_DEVICE_NONE`.
const NO_DEVICE: c_uint = 0;
/// The pad's bits for the libretro buttons: B, Y, Select, Start, up, down, left, right, A,
/// X, L, R, L2, R2, L3, R3.
const PAD_BITS: [u16; 16] = [
    0x4000, 0x8000, 0x0001, 0x0008, 0x0010, 0x0040, 0x0080, 0x0020, 0x2000, 0x1000, 0x0400, 0x0800,
    0x0100, 0x0200, 0x0002, 0x0004,
];

fn stick(far: i16) -> u8 {
    ((i32::from(far) + 0x8000) >> 8) as u8
}

impl Machine for Player {
    const NAME: &'static CStr = c"nostyra_ps2";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"iso|chd|cso|zso|cue|bin|m3u|elf";
    const BUTTONS: c_uint = 16;

    const LOADS_BY_PATH: bool = true;
    const HAS_STICKS: bool = true;
    const HAS_RUMBLE: bool = true;
    const CHANGES_FRAME_RATE: bool = true;
    /// With what the programs of the other processor have open.
    const STATE_SIZE_CHANGES: bool = true;
    const OPTIONS: &'static [(&'static CStr, &'static CStr)] =
        &[(GRAPHICS_OPTION, c"Graphics; normal|low")];
    const OPTIONS_CHANGE: bool = true;

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        let path = startup.content.path.ok_or("The game has no file.")?;
        let mut player = Self::open(path.as_ref())?;
        player.options_changed(startup.option);
        Ok(player)
    }

    fn options_changed(&mut self, option: &dyn Fn(&CStr) -> Option<String>) {
        let low = option(GRAPHICS_OPTION).is_some_and(|graphics| graphics == "low");
        self.console.gs.low.choose(low);
    }

    fn av_info(player: Option<&Self>) -> AvInfo {
        let [width, height] = player.map_or([640, 448], |player| player.shown.size);
        let fifty = player.is_some_and(Self::is_pal);
        AvInfo {
            width,
            height,
            max_width: LARGEST[0] as usize,
            max_height: LARGEST[1] as usize,
            aspect_ratio: player.map_or(4.0 / 3.0, |player| player.shown.shape),
            fps: if fifty { 50.0 } else { 60_000.0 / 1001.0 },
            sample_rate: 48_000.0,
        }
    }

    fn is_pal(&self) -> bool {
        self.console.timing.fifty
    }

    fn reset(&mut self) {
        Self::reset(self);
    }

    fn step(&mut self, input: &Input, _: Outputs) {
        for (port, held) in self.console.side.held.iter_mut().enumerate() {
            held.plugged = input.devices[port] != NO_DEVICE;
            let pressed = PAD_BITS
                .iter()
                .enumerate()
                .filter(|(button, _)| input.pads[port] >> button & 1 != 0)
                .fold(0, |bits, (_, bit)| bits | bit);
            held.buttons = !pressed;
            let [left_x, left_y, right_x, right_y] = input.sticks[port].map(stick);
            held.sticks = [right_x, right_y, left_x, left_y];
        }
        self.run_field();
    }

    fn picture(&mut self) -> Picture<'_> {
        let [width, height] = self.shown.size;
        Picture {
            pixels: &self.shown.pixels,
            width,
            height,
            stride: width,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.sound
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Work => &mut self.console.memory,
            _ => &mut [],
        }
    }

    fn message(&mut self) -> Option<String> {
        self.message.take()
    }

    /// Whoever keeps the file never writes over one that is no card, and puts a new one in
    /// its place only when it is whole.
    fn save_file(&mut self) -> Option<(&'static str, &mut [u8])> {
        Some((CARD_FILE, self.console.side.card_data(0)?))
    }

    fn rumble(&self) -> [[u16; 2]; MAX_PORTS] {
        let mut rumble = [[0; 2]; MAX_PORTS];
        for (port, strengths) in rumble.iter_mut().enumerate().take(2) {
            *strengths = self.console.side.rumble(port).map(|n| u16::from(n) * 0x101);
        }
        rumble
    }
}

/// The console makes and checks its states itself, see `state`; its version counts.
impl SavedState for Player {
    const VERSION: u32 = crate::state::VERSION;
    const MAX_BATTERY_RAM: usize = 0;

    fn tag(&self) -> [u8; 8] {
        crate::state::TAG
    }

    fn battery_ram_size(&self) -> usize {
        0
    }

    fn sync_state(&mut self, _: &mut StateCodec<'_>, _: usize) {}

    fn state_size(&mut self) -> usize {
        self.console.state_size()
    }

    fn save_state(&mut self, buffer: &mut [u8]) -> bool {
        self.console.save_state(buffer)
    }

    fn load_state(&mut self, buffer: &[u8]) -> bool {
        self.console.load_state(buffer)
    }
}

nostyra_core_kit::export_libretro_core!(Player);
