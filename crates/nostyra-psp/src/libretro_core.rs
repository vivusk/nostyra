//! `Console` as a libretro core.

use std::ffi::{c_uint, CStr};
use std::path::Path;

use nostyra_core_kit::{
    local_time, utc_time, AvInfo, Content, Input, KeptFile, Machine, Memory, Outputs, Picture,
    Startup, MAX_PORTS,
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

/// What the player's clock is ahead of the world's, in seconds.
fn clock_offset() -> i64 {
    let times = local_time().zip(utc_time());
    times.map_or(0, |(local, utc)| local - utc)
}

impl Console {
    /// Has the console go on with the date of the player's clock. It is let run ahead or behind
    /// a little: states may be loaded many times in a second, and time must not jump then.
    fn set_time(&mut self) {
        let Some(time) = local_time().and_then(|time| u64::try_from(time).ok()) else {
            return;
        };
        // Far behind the year 9999, if the player's clock is that wrong.
        let start = time.min(1 << 40).saturating_sub(self.clock / SECOND);
        if start.abs_diff(self.kernel.start) > 2 {
            self.kernel.start = start;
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
        if std::mem::take(&mut self.is_loaded) {
            self.set_time();
        }
        let [right, down, ..] = input.sticks[0];
        let far = |axis: i16| ((i32::from(axis) + 0x8000) >> 8) as u32;
        self.kernel.pad = [buttons(input.pads[0]), far(right) | far(down) << 8];
        self.run_picture(outputs.video);
    }

    fn set_save_directory(&mut self, directory: &Path) {
        self.stick.attach(directory, clock_offset());
        self.message = self.stick.notice.take().or(self.message.take());
    }

    fn kept_files_version(&self) -> u32 {
        self.stick.version()
    }

    fn kept_files(&self) -> Vec<KeptFile<'_>> {
        self.stick.complete_files()
    }

    fn set_kept_files(&mut self, files: &[KeptFile<'_>]) -> Result<(), String> {
        self.stick.take_in(files, clock_offset())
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

#[cfg(test)]
mod tests {
    use super::*;
    use nostyra_core_kit::SavedState;

    /// Hours of play later, the state is loaded in a console that was just turned on.
    #[test]
    fn a_state_goes_on_with_the_date_of_the_day() {
        let mut old = crate::system::idle_console();
        old.clock = 10_000 * SECOND;
        old.kernel.next_gap = old.clock + 1;
        let mut state = vec![0; old.state_size()];
        assert!(old.save_state(&mut state));
        let mut console = crate::system::idle_console();
        console.set_time();
        let now = console.kernel.start;
        assert!(console.load_state(&state) && console.is_loaded);
        console.set_time();
        let date = console.kernel.start + console.clock / SECOND;
        assert!(date.abs_diff(now) <= 5, "{date} is not {now}");
        // A little later or earlier, it does not jump.
        let start = console.kernel.start;
        console.clock += SECOND;
        console.set_time();
        assert_eq!(console.kernel.start, start);
    }
}
