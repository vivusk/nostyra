//! The display: which line is shown when, and what it looks like.
//!
//! Timer 0 counts lines, timer 2 frames. The line that is being shown is copied from memory,
//! together with the colors at that moment, when its transfer to the LCD begins. Nobody
//! needs to look at the copies before the frame is complete.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::bus::Ram;
use crate::timers::{Counter, NEVER};

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 102;
const BYTES: usize = WIDTH / 2;
/// Colors: 16 bytes with green in the lower half, then 16 with blue and red.
pub const PALETTE: usize = 32;
/// Lines between timer 2's borrow and the first one on the display.
const BLANK_LINES: i64 = 3;
/// The address of the picture is taken over at the start of the last of them.
const LATCH_LINE: i64 = 2;
/// The transfer of a line takes the last 1920 ticks of its time.
const TRANSFER: i64 = 1920;

/// Bits of DISPCTL.
const ON: u8 = 0x01;
const FLIP: u8 = 0x02;

/// A line as it was sent to the LCD.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// Whether there is anything but darkness.
    pub on: bool,
    pub palette: [u8; PALETTE],
    pub pens: [u8; BYTES],
}

state_fields!(Line: on, palette, pens);

impl Line {
    pub const DARK: Self = Self {
        on: false,
        palette: [0; PALETTE],
        pens: [0; BYTES],
    };
}

pub struct Video {
    /// DISPCTL and DISPADR.
    pub control: u8,
    pub address: u16,
    /// DISPADR as it was when the frame began.
    shown: u16,
    pub palette: [u8; PALETTE],
    /// Borrows of timer 0 since timer 2's.
    lines_passed: i64,
    /// What comes next: taking over the address, then the lines, one after the other.
    step: u8,
    /// Two frames: one is complete, the other in the making.
    frames: Frames,
    complete: bool,
}

state_fields!(Video: control, address, shown, palette, lines_passed, step, frames, complete);

struct Frames(Box<[[Line; HEIGHT]; 2]>);

impl StateItem for Frames {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        self.0.as_mut().sync(codec);
    }
}

impl Video {
    pub fn new() -> Self {
        Self {
            control: 0,
            address: 0,
            shown: 0,
            palette: [0; PALETTE],
            lines_passed: 0,
            step: 0,
            frames: Frames(Box::new([[Line::DARK; HEIGHT]; 2])),
            complete: false,
        }
    }

    pub fn repair(&mut self) {
        self.lines_passed = self.lines_passed.clamp(0, 1 << 20);
        self.step = self.step.min(HEIGHT as u8 + 1);
    }

    /// A write to 0xFDA0 to 0xFDBF. There are only the four bits of green.
    #[inline]
    pub fn set_color(&mut self, address: u16, value: u8) {
        let there = if address & 0x10 == 0 { 0x0F } else { 0xFF };
        self.palette[usize::from(address & 0x1F)] = value & there;
    }

    /// The last complete frame.
    pub fn frame(&self) -> &[Line; HEIGHT] {
        &self.frames.0[usize::from(self.complete)]
    }

    pub fn pass_lines(&mut self, count: i64) {
        self.lines_passed += count;
    }

    /// Timer 2 borrowed; timer 0 has done so `lines` times since.
    pub fn start_frame(&mut self, lines: i64) {
        let making = &mut self.frames.0[usize::from(!self.complete)];
        // Lines that the timers did not leave room for.
        let from = usize::from(self.step).saturating_sub(1).min(HEIGHT);
        making[from..].fill(Line::DARK);
        self.complete = !self.complete;
        self.lines_passed = lines;
        self.step = 0;
    }

    /// When the next step is due. `rows` and `frame` are timers 0 and 2.
    pub fn next(&self, rows: &Counter, frame: &Counter) -> i64 {
        let visible = usize::from(frame.backup).saturating_sub(2).min(HEIGHT);
        if rows.period == 0 || frame.next >= NEVER || usize::from(self.step) > visible {
            return NEVER;
        }
        // The borrow of timer 0 that starts the line in question.
        let line = match self.step {
            0 => LATCH_LINE,
            step => BLANK_LINES - 1 + i64::from(step),
        };
        let start = rows.next + (line - self.lines_passed - 1) * rows.period;
        if self.step == 0 {
            start
        } else {
            start + (rows.period - TRANSFER).max(0)
        }
    }

    /// Does what is due and returns whether the display starts to read a line.
    pub fn work(&mut self, ram: &Ram) -> bool {
        let step = usize::from(self.step);
        self.step += 1;
        let Some(index) = step.checked_sub(1) else {
            self.shown = self.address & 0xFFFC;
            return false;
        };
        let on = self.control & ON != 0;
        let line = &mut self.frames.0[usize::from(!self.complete)][index];
        line.on = on;
        line.palette = self.palette;
        if !on {
            line.pens = [0; BYTES];
            return false;
        }
        let distance = (index * BYTES) as u16;
        if self.control & FLIP == 0 {
            let at = self.shown.wrapping_add(distance);
            match ram[usize::from(at)..].first_chunk() {
                Some(bytes) => line.pens = *bytes,
                None => {
                    line.pens =
                        std::array::from_fn(|i| ram[usize::from(at.wrapping_add(i as u16))]);
                }
            }
        } else {
            // The address is that of the last byte, and all goes backwards.
            let at = (self.shown | 3).wrapping_sub(distance);
            line.pens =
                std::array::from_fn(|i| ram[usize::from(at.wrapping_sub(i as u16))].rotate_left(4));
        }
        true
    }
}
