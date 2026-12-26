//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};

use nostyra_core_kit::{
    AvInfo, Content, DiscDrive, Input, Machine, Memory, Outputs, Picture, Startup, MAX_PORTS,
};

use crate::aica::SAMPLE_RATE;
use crate::console::Console;

const THREADS_OPTION: &CStr = c"nostyra_dreamcast_threads";
/// `RETRO_DEVICE_NONE`.
const NO_DEVICE: c_uint = 0;

/// Bits of the controller for the libretro buttons: B, Y, Select, Start, up, down, left,
/// right, A, X. The button to the right is B here, and the lower one is A.
const PAD_BITS: [u16; 10] = [2, 10, 16, 3, 4, 5, 6, 7, 1, 9];

fn controller_buttons(pad: u16) -> u16 {
    let pressed = PAD_BITS
        .iter()
        .enumerate()
        .fold(0_u32, |buttons, (i, bit)| {
            buttons | u32::from(pad >> i & 1) << bit
        });
    !(pressed as u16)
}

/// The console has a battery for its calendar. Only here does it learn the date: whoever runs
/// the machine without a frontend gets the same results every day.
fn set_date(console: &mut Console) {
    if let Some(seconds) = nostyra_core_kit::local_time() {
        console.bus.aica.set_date(seconds, console.clock);
    }
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_dreamcast";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"gdi|cue|chd|m3u|elf";
    const BUTTONS: c_uint = 14;

    const LOADS_BY_PATH: bool = true;
    const HAS_STICKS: bool = true;
    const HAS_TRIGGERS: bool = true;
    const HAS_RUMBLE: bool = true;
    const HAS_DISCS: bool = true;
    const CHANGES_FRAME_RATE: bool = true;
    const OPTIONS: &'static [(&'static CStr, &'static CStr)] =
        &[(THREADS_OPTION, c"Drawing threads; auto|1|2|3|4|6")];

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        let path = startup.content.path.ok_or("The game has no file.")?;
        let mut console = Self::open(path.as_ref())?;
        let threads = (startup.option)(THREADS_OPTION)
            .and_then(|threads| threads.parse::<usize>().ok())
            .unwrap_or_else(|| {
                std::thread::available_parallelism().map_or(1, |count| count.get().clamp(1, 4))
            });
        console.set_threads(threads.clamp(1, 8) - 1);
        set_date(&mut console);
        Ok(console)
    }

    fn av_info(console: Option<&Self>) -> AvInfo {
        AvInfo {
            width: 640,
            height: 480,
            max_width: 1024,
            max_height: 600,
            aspect_ratio: 4.0 / 3.0,
            fps: console.map_or(60.0, |console| console.bus.pvr.registers.frame_rate()),
            sample_rate: SAMPLE_RATE.into(),
        }
    }

    fn ports(_: &[c_uint; MAX_PORTS]) -> usize {
        4
    }

    fn is_pal(&self) -> bool {
        self.bus.pvr.registers.is_pal()
    }

    fn reset(&mut self) {
        Self::reset(self);
        set_date(self);
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        for (port, pad) in self.bus.maple.pads.iter_mut().enumerate() {
            pad.is_connected = input.devices[port] != NO_DEVICE;
            pad.buttons = controller_buttons(input.pads[port]);
            // A button is a trigger that is pressed as far as it goes.
            let trigger = |i: usize| match input.triggers[port][i] {
                0 => (input.pads[port] >> (12 + i) & 1) as u8 * 0xFF,
                far => (far >> 7) as u8,
            };
            (pad.left_trigger, pad.right_trigger) = (trigger(0), trigger(1));
            pad.stick =
                [0, 1].map(|axis| ((i32::from(input.sticks[port][axis]) + 0x8000) >> 8) as u8);
        }
        self.run_picture(outputs.video, outputs.audio);
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: &self.picture.dots,
            width: self.picture.width,
            height: self.picture.height,
            stride: self.picture.width,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.audio
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Work => &mut self.memory.ram[..],
            _ => &mut [],
        }
    }

    /// rcheevos asks for the main memory where the processor sees it.
    fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        add(0x0C00_0000, &mut self.memory.ram[..]);
    }

    fn save_file(&mut self) -> Option<(&'static str, &mut [u8])> {
        let [card, ..] = &mut self.bus.maple.cards;
        Some(("nostyra.A1.bin", &mut card.data[..]))
    }

    fn save_file_name(&self) -> Option<String> {
        Some(self.save_names[0].clone())
    }

    /// The cards of the other three controllers.
    fn more_save_files(&mut self) -> Vec<(String, &mut [u8])> {
        let cards = self.bus.maple.cards.iter_mut();
        let names = self.save_names.iter().cloned();
        names
            .zip(cards.map(|card| &mut card.data[..]))
            .skip(1)
            .collect()
    }

    fn discs(&mut self) -> Option<&mut dyn DiscDrive> {
        (self.count() > 0).then_some(self)
    }

    /// The pack has one motor, which is as slow as the strong one of other controllers.
    fn rumble(&self) -> [[u16; 2]; MAX_PORTS] {
        let mut rumble = [[0; 2]; MAX_PORTS];
        let maple = &self.bus.maple;
        for ((strengths, motor), pad) in rumble.iter_mut().zip(&maple.motors).zip(&maple.pads) {
            if pad.is_connected {
                strengths[0] = (motor.strength(self.clock) * 0xFFFF / 7) as u16;
            }
        }
        rumble
    }

    fn message(&mut self) -> Option<String> {
        self.message.take()
    }
}

nostyra_core_kit::export_libretro_core!(Console);
