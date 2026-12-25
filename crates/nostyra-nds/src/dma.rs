//! The four DMA channels of each processor.

use nostyra_core_kit::state_fields;

use crate::console::{Console, ARM9};
use crate::interrupts::line;
use crate::video::{LINES, LINE_TIME};

/// What starts a transfer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Start {
    Now,
    VBlank,
    HBlank,
    Line,
    /// A line of a picture from main memory is shown.
    Picture,
    Card,
    Geometry,
    /// Hardware that is not there.
    Never,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Channel {
    pub source: u32,
    pub target: u32,
    pub control: u32,
    /// Where the running transfer is.
    from: u32,
    to: u32,
    pub left: u32,
}

state_fields!(Channel: source, target, control, from, to, left);

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Dma {
    pub channels: [Channel; 4],
    pub fill: [u32; 4],
    /// How many transfers run inside each other. Always 0 when a state is made.
    nested: usize,
}

state_fields!(Dma: channels, fill);

/// Damaged programs start transfers that start each other or never end. When the processor
/// has stood still for so long, there are no more of them for now.
const PATIENCE: u64 = LINE_TIME * LINES as u64;

/// Words that the geometry FIFO gets at a time.
const GEOMETRY_BLOCK: u32 = 112;

impl Channel {
    fn is_on(&self) -> bool {
        self.control >> 31 != 0
    }

    fn start(&self, side: usize) -> Start {
        if side == ARM9 {
            match self.control >> 27 & 7 {
                0 => Start::Now,
                1 => Start::VBlank,
                2 => Start::HBlank,
                3 => Start::Line,
                4 => Start::Picture,
                5 => Start::Card,
                7 => Start::Geometry,
                _ => Start::Never,
            }
        } else {
            match self.control >> 28 & 3 {
                0 => Start::Now,
                1 => Start::VBlank,
                2 => Start::Card,
                _ => Start::Never,
            }
        }
    }

    fn count(&self, side: usize, index: usize) -> u32 {
        let most = match (side, index) {
            (ARM9, _) => 0x20_0000,
            (_, 3) => 0x1_0000,
            _ => 0x4000,
        };
        match self.control & (most - 1) {
            0 => most,
            count => count,
        }
    }
}

impl Console {
    /// A register of the DMA block, from 0x040000B0 on.
    pub(crate) fn read_dma(&self, side: usize, offset: u32) -> u32 {
        if offset >= 0x30 {
            return self.dma[side].fill[((offset as usize - 0x30) / 4) & 3];
        }
        let channel = &self.dma[side].channels[(offset as usize / 12) & 3];
        match offset % 12 {
            0 => channel.source,
            4 => channel.target,
            _ => channel.control,
        }
    }

    pub(crate) fn write_dma(&mut self, side: usize, offset: u32, value: u32, mask: u32, now: u64) {
        if offset >= 0x30 {
            let fill = &mut self.dma[side].fill[((offset as usize - 0x30) / 4) & 3];
            *fill = *fill & !mask | value & mask;
            return;
        }
        let index = (offset as usize / 12) & 3;
        let channel = &mut self.dma[side].channels[index];
        let target = match offset % 12 {
            0 => &mut channel.source,
            4 => &mut channel.target,
            _ => &mut channel.control,
        };
        let old = *target;
        *target = old & !mask | value & mask;
        if offset % 12 != 8 || old >> 31 != 0 || !channel.is_on() {
            return;
        }
        channel.from = channel.source & 0x0FFF_FFFF;
        channel.to = channel.target & 0x0FFF_FFFF;
        channel.left = channel.count(side, index);
        match channel.start(side) {
            Start::Now => self.run_dma(side, index, u32::MAX, now),
            Start::Geometry => self.attend_gx_soon(side, now),
            Start::Card if self.has_card_block() => self.card_event(now),
            _ => {}
        }
    }

    /// Starts all channels that wait for something.
    pub(crate) fn trigger_dma(&mut self, side: usize, start: Start, now: u64) {
        for index in 0..4 {
            let channel = &self.dma[side].channels[index];
            if channel.is_on() && channel.start(side) == start {
                self.run_dma(side, index, u32::MAX, now);
            }
        }
    }

    pub(crate) fn gx_is_fed(&self) -> bool {
        let mut channels = self.dma[ARM9].channels.iter();
        channels.any(|channel| channel.is_on() && channel.start(ARM9) == Start::Geometry)
    }

    /// Fills the geometry FIFO while it is less than half full.
    pub(crate) fn feed_gx(&mut self, now: u64) {
        for index in 0..4 {
            loop {
                let channel = &self.dma[ARM9].channels[index];
                let waits = channel.is_on() && channel.start(ARM9) == Start::Geometry;
                if !waits || !self.gx.wants_data() || !self.can_transfer(ARM9, now) {
                    break;
                }
                self.run_dma(ARM9, index, GEOMETRY_BLOCK, now);
                self.gx.catch_up(now);
            }
        }
    }

    fn can_transfer(&self, side: usize, now: u64) -> bool {
        self.cores[side].clock < now + PATIENCE && self.dma[side].nested < 4
    }

    /// Moves up to `most` units. The processor stands still meanwhile.
    fn run_dma(&mut self, side: usize, index: usize, most: u32, now: u64) {
        if !self.can_transfer(side, now) {
            return;
        }
        let channel = &mut self.dma[side].channels[index];
        let control = channel.control;
        let words = control >> 26 & 1 != 0;
        let size: u32 = if words { 4 } else { 2 };
        let step = |way: u32| match way & 3 {
            0 | 3 => size,
            1 => size.wrapping_neg(),
            _ => 0,
        };
        let (next_from, next_to) = (step(control >> 23), step(control >> 21));
        let count = channel.left.min(most);
        channel.left -= count;
        let is_over = channel.left == 0;
        let (from, to) = (channel.from & !(size - 1), channel.to & !(size - 1));
        channel.from = from.wrapping_add(next_from.wrapping_mul(count));
        channel.to = to.wrapping_add(next_to.wrapping_mul(count));
        self.dma[side].nested += 1;
        let time = if side == ARM9 {
            self.copy::<0>([from, to], [next_from, next_to], count, words, now)
        } else {
            self.copy::<1>([from, to], [next_from, next_to], count, words, now)
        };
        self.dma[side].nested -= 1;
        self.cores[side].clock += time;
        if !is_over {
            return;
        }
        let channel = &mut self.dma[side].channels[index];
        let repeats = control >> 25 & 1 != 0 && channel.start(side) != Start::Now;
        if repeats {
            channel.left = channel.count(side, index);
            if control >> 21 & 3 == 3 {
                channel.to = channel.target & 0x0FFF_FFFF;
            }
        } else {
            channel.control &= !(1 << 31);
        }
        if control >> 30 & 1 != 0 {
            self.request(side, line::DMA << index);
        }
    }

    /// Copies, and gives the time it takes.
    fn copy<const SIDE: usize>(
        &mut self,
        [mut from, mut to]: [u32; 2],
        [next_from, next_to]: [u32; 2],
        count: u32,
        words: bool,
        now: u64,
    ) -> u64 {
        let mut first = 0;
        for i in 0..count {
            let wait = if words {
                let (value, wait) = self.load_any::<SIDE, 4>(from, now);
                wait + self.store_any::<SIDE, 4>(to, value, now)
            } else {
                let (value, wait) = self.load_any::<SIDE, 2>(from, now);
                wait + self.store_any::<SIDE, 2>(to, value, now)
            };
            if i == 0 {
                first = wait;
            }
            from = from.wrapping_add(next_from);
            to = to.wrapping_add(next_to);
        }
        // One bus cycle for each access, two for words through a bus of 16 bits.
        let narrow = |address: u32| words && matches!(address >> 24, 2 | 5 | 6);
        let each = 2 + u64::from(narrow(from)) + u64::from(narrow(to));
        first + 2 * each * u64::from(count)
    }
}
