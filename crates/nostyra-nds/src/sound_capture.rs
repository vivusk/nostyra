//! Writes sound back to memory, mostly to play it again as an echo.

use nostyra_core_kit::state_fields;

use crate::sound::Line;
use crate::sound_channel::TICKS;

/// Bits of SNDCAPxCNT.
const ADDS: u32 = 1;
const TAKES_CHANNEL: u32 = 1 << 1;
const ONCE: u32 = 1 << 2;
const BYTES: u32 = 1 << 3;
const RUNS: u32 = 1 << 7;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Capture {
    /// SNDCAPxCNT, DAD and LEN.
    pub control: u32,
    pub target: u32,
    pub length: u32,
    /// Ticks until the next sample.
    until: u32,
    /// In bytes.
    position: u32,
}

state_fields!(Capture: control, target, length, until, position);

impl Capture {
    pub fn write_control(&mut self, value: u32, mask: u32, until: u32) {
        let was_running = self.runs();
        self.control = (self.control & !mask | value & mask) & 0x8F;
        if !was_running && self.runs() {
            (self.until, self.position) = (until, 0);
        }
    }

    fn runs(&self) -> bool {
        self.control & RUNS != 0
    }

    /// The second channel is added to the first one.
    pub fn adds(&self) -> bool {
        self.control & (RUNS | ADDS) == RUNS | ADDS
    }

    pub fn takes_channel(&self) -> bool {
        self.control & TAKES_CHANNEL != 0
    }

    pub fn has_bytes(&self) -> bool {
        self.control & BYTES != 0
    }

    pub fn repair(&mut self) {
        self.until = self.until.min(0x1_0000 + TICKS);
        self.position &= 0x3_FFFF;
        self.length &= 0xFFFF;
    }

    /// What is captured from two channels, with the bugs of the hardware.
    pub fn combine(&self, a: &Line, b: &Line) -> Line {
        std::array::from_fn(|i| {
            if self.control & ADDS != 0 {
                // Without a limit: the sign may change.
                (a[i] + b[i]) << 8 >> 8
            } else if a[i] < 0 && b[i] < 0 {
                -0x80_0000
            } else {
                a[i]
            }
        })
    }

    /// Goes on by up to `left` ticks. If a sample is due it gives the address and the sample;
    /// one of 8 bits lies in the upper half.
    pub fn take(&mut self, level: i32, left: &mut u32, period: u32) -> Option<(u32, i16)> {
        if !self.runs() {
            return None;
        }
        if self.until > *left {
            self.until -= *left;
            *left = 0;
            return None;
        }
        *left -= self.until;
        self.until = period;
        let address = self.target.wrapping_add(self.position);
        let bits = if self.has_bytes() { 16 } else { 8 };
        // Towards zero from the middle on.
        let level = level.wrapping_add(if level < 0 { 1 << (bits - 1) } else { 0 });
        self.position += if self.has_bytes() { 1 } else { 2 };
        if self.position >= 4 * self.length.max(1) {
            self.position = 0;
            if self.control & ONCE != 0 {
                self.control &= !RUNS;
            }
        }
        Some((address, (level >> 8) as i16))
    }
}
