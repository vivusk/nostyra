//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};
use std::path::Path;

use nostyra_core_kit::{
    local_time, utc_time, AvInfo, Content, Input, Machine, Memory, Outputs, Picture, Startup,
    MAX_PORTS,
};

use crate::clock::{PICTURE, SECOND};
use crate::console::{Console, HIGH, WIDE};

const THREADS_OPTION: &CStr = c"nostyra_psp_threads";
const SAMPLE_RATE: u32 = 44_100;

/// Bits of the console's buttons for the libretro ones: B, Y, Select, Start, up, down, left,
/// right, A, X, L, R. The lower button is the cross.
const PAD_BITS: [u32; 12] = [
    0x4000, 0x8000, 0x1, 0x8, 0x10, 0x40, 0x80, 0x20, 0x2000, 0x1000, 0x100, 0x200,
];

fn buttons(pad: u16) -> u32 {
    let bits = PAD_BITS.iter().enumerate();
    bits.filter(|(i, _)| pad >> i & 1 != 0)
        .fold(0, |all, (_, bit)| all | bit)
}

/// Pictures between two looks at the memory stick.
const FLUSH_EVERY: u64 = 64;

impl Console {
    /// The console is turned on now.
    fn set_time(&mut self) {
        if let Some(time) = local_time().and_then(|time| u64::try_from(time).ok()) {
            self.kernel.start = time;
        }
    }
}

impl Machine for Console {
    const NAME: &'static CStr = c"nostyra_psp";
    const CORE_VERSION: &'static CStr =
        match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
            Ok(version) => version,
            Err(_) => c"",
        };
    const EXTENSIONS: &'static CStr = c"iso|cso|chd|pbp|elf|prx";
    const BUTTONS: c_uint = 12;

    const LOADS_BY_PATH: bool = true;
    const HAS_STICKS: bool = true;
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
        console.set_time();
        Ok(console)
    }

    fn av_info(_: Option<&Self>) -> AvInfo {
        AvInfo {
            width: WIDE,
            height: HIGH,
            max_width: WIDE,
            max_height: HIGH,
            aspect_ratio: WIDE as f32 / HIGH as f32,
            fps: SECOND as f64 / PICTURE as f64,
            sample_rate: SAMPLE_RATE.into(),
        }
    }

    fn ports(_: &[c_uint; MAX_PORTS]) -> usize {
        1
    }

    fn reset(&mut self) {
        Self::reset(self);
        self.set_time();
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        let [right, down, ..] = input.sticks[0];
        let far = |axis: i16| ((i32::from(axis) + 0x8000) >> 8) as u32;
        self.kernel.pad = [buttons(input.pads[0]), far(right) | far(down) << 8];
        self.run_picture(outputs.video);
        // Most is written when a file is closed. This is for what is left.
        let is_time = self.pictures().is_multiple_of(FLUSH_EVERY);
        if is_time && !self.stick.has_failed && !self.is_writing() {
            self.save_stick();
        }
    }

    fn set_save_directory(&mut self, directory: &Path) {
        // The player's clock and the world's are not the same.
        let offset = local_time().zip(utc_time());
        self.stick
            .attach(directory, offset.map_or(0, |(local, utc)| local - utc));
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: &self.picture,
            width: WIDE,
            height: HIGH,
            stride: WIDE,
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

    fn message(&mut self) -> Option<String> {
        self.message.take()
    }
}

nostyra_core_kit::export_libretro_core!(Console);
