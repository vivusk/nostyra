//! The four DMA channels.

use nostyra_core_kit::state_fields;

use crate::console::{Console, IRQ_DMA};
use crate::memory::ROM;

/// Clocks from the trigger until the processor has to stop.
const START_DELAY: u64 = 3;
const NEVER: u64 = u64::MAX;

const REPEATS: u16 = 0x200;
const WORDS: u16 = 0x400;
const INTERRUPTS: u16 = 0x4000;
const ON: u16 = 0x8000;

#[derive(Clone, Copy, PartialEq)]
pub enum Trigger {
    AtOnce,
    VBlank,
    HBlank,
    /// Sound for channels 1 and 2, the video capture for channel 3.
    Special,
}

pub struct Channel {
    /// As written: source, destination, count, control.
    pub source: u32,
    pub target: u32,
    pub count: u16,
    pub control: u16,
    /// The transfer in progress.
    from: u32,
    to: u32,
    left: u32,
    start: u64,
    /// The first unit takes longer.
    fresh: bool,
    /// The value moved last. It is moved again where nothing can be read.
    latch: u32,
}

state_fields!(Channel: source, target, count, control, from, to, left, start, fresh, latch);

impl Default for Channel {
    fn default() -> Self {
        Self {
            source: 0,
            target: 0,
            count: 0,
            control: 0,
            from: 0,
            to: 0,
            left: 0,
            start: NEVER,
            fresh: true,
            latch: 0,
        }
    }
}

impl Channel {
    pub fn is_on(&self) -> bool {
        self.control & ON != 0
    }

    fn trigger(&self) -> Trigger {
        [
            Trigger::AtOnce,
            Trigger::VBlank,
            Trigger::HBlank,
            Trigger::Special,
        ][usize::from(self.control >> 12 & 3)]
    }

    pub fn waits_for(&self, trigger: Trigger) -> bool {
        self.is_on() && self.trigger() == trigger
    }

    fn begin(&mut self, clock: u64) {
        if self.start == NEVER {
            self.start = clock + START_DELAY;
            self.fresh = true;
        }
    }
}

#[derive(Default)]
pub struct Dma {
    pub channels: [Channel; 4],
}

state_fields!(Dma: channels);

impl Dma {
    pub fn is_due(&self, clock: u64) -> bool {
        self.channels.iter().any(|channel| channel.start <= clock)
    }

    /// The next start after the present; what is due already is seen by `is_due`.
    pub fn next_start(&self, clock: u64) -> u64 {
        let starts = self.channels.iter().map(|channel| channel.start);
        starts.filter(|&start| start > clock).min().unwrap_or(NEVER)
    }

    /// Which of the two sound buffers a channel waits to fill.
    pub fn feeds_sound(&self) -> [bool; 2] {
        [0x0400_00A0, 0x0400_00A4].map(|address| {
            self.channels[1..3]
                .iter()
                .any(|c| c.waits_for(Trigger::Special) && c.target & !3 == address)
        })
    }

    pub fn waits_for(&self, trigger: Trigger) -> bool {
        self.channels
            .iter()
            .any(|channel| channel.waits_for(trigger))
    }

    /// For states from a damaged file.
    pub fn repair(&mut self, clock: u64) {
        for channel in &mut self.channels {
            channel.left = channel.left.min(0x1_0000);
            if channel.start != NEVER {
                channel.start = channel.start.min(clock + START_DELAY);
            }
        }
    }
}

/// How many units an address stays within its 128 KiB.
fn units_to_border(address: u32, step: u32, size: u32) -> u32 {
    let inside = address & 0x1_FFFF;
    if step == size {
        (0x2_0000 - inside) / size
    } else if step == 0 {
        u32::MAX
    } else {
        inside / size + 1
    }
}

/// Address change per unit: up, down, none.
fn step(control: u16, at: u32, size: u32) -> u32 {
    match control >> at & 3 {
        1 => size.wrapping_neg(),
        2 => 0,
        _ => size,
    }
}

impl Console {
    pub(crate) fn write_dma(&mut self, register: u32, value: u16, clock: u64) {
        let index = (register as usize - 0xB0) / 12;
        let channel = &mut self.dma.channels[index];
        let low = |old: u32| old & 0xFFFF_0000 | u32::from(value);
        let high = |old: u32| old & 0xFFFF | u32::from(value) << 16;
        match (register - 0xB0) % 12 {
            0 => channel.source = low(channel.source),
            2 => channel.source = high(channel.source),
            4 => channel.target = low(channel.target),
            6 => channel.target = high(channel.target),
            8 => channel.count = value,
            _ => {
                // What happened before does not concern this channel yet.
                self.run_video_events(clock);
                let channel = &mut self.dma.channels[index];
                let was_on = channel.is_on();
                channel.control = value & if index == 3 { 0xFFE0 } else { 0xF7E0 };
                if !channel.is_on() {
                    channel.start = NEVER;
                } else if !was_on {
                    let inside = if index == 0 { 0x07FF_FFFF } else { 0x0FFF_FFFF };
                    let aligned = if channel.control & WORDS != 0 { !3 } else { !1 };
                    channel.from = channel.source & inside & aligned;
                    self.load_target(index);
                    self.load_count(index);
                    if self.dma.channels[index].trigger() == Trigger::AtOnce {
                        self.dma.channels[index].begin(clock);
                    }
                }
                self.schedule_video();
                self.timers_changed();
            }
        }
    }

    fn load_target(&mut self, index: usize) {
        let channel = &mut self.dma.channels[index];
        let inside = if index == 3 { 0x0FFF_FFFF } else { 0x07FF_FFFF };
        let aligned = if channel.control & WORDS != 0 { !3 } else { !1 };
        channel.to = channel.target & inside & aligned;
    }

    fn load_count(&mut self, index: usize) {
        let channel = &mut self.dma.channels[index];
        let most = if index == 3 { 0x1_0000 } else { 0x4000 };
        let count = u32::from(channel.count) & (most - 1);
        channel.left = if count == 0 { most } else { count };
    }

    /// Something happened that channels may wait for.
    pub(crate) fn trigger_dma(&mut self, trigger: Trigger, clock: u64) {
        for channel in &mut self.dma.channels {
            if channel.waits_for(trigger) {
                channel.begin(clock);
            }
        }
    }

    /// Channel 3 copies a line of video in each of the lines 2 to 161.
    pub(crate) fn capture_video(&mut self, line: u32, clock: u64) {
        let channel = &mut self.dma.channels[3];
        if !channel.waits_for(Trigger::Special) {
            return;
        }
        match line {
            2..162 => channel.begin(clock),
            162 => {
                channel.control &= !ON;
                channel.start = NEVER;
            }
            _ => {}
        }
    }

    /// A sound buffer has room for sixteen bytes.
    pub(crate) fn start_sound_dma(&mut self, fifo: usize, clock: u64) {
        let address = 0x0400_00A0 + 4 * fifo as u32;
        for channel in &mut self.dma.channels[1..3] {
            let feeds = channel.waits_for(Trigger::Special) && channel.target & !3 == address;
            if feeds && channel.start == NEVER {
                channel.begin(clock);
                channel.left = 4;
            }
        }
    }

    /// Lets the most important channel work until it is done or something else happens.
    pub(crate) fn run_dma(&mut self) {
        let clock = self.time.clock;
        let due = self.dma.channels.iter().position(|c| c.start <= clock);
        let Some(index) = due else { return };
        let is_sound =
            matches!(index, 1 | 2) && self.dma.channels[index].waits_for(Trigger::Special);
        let channel = &mut self.dma.channels[index];
        let control = channel.control;
        let words = is_sound || control & WORDS != 0;
        let size = if words { 4 } else { 2 };
        // The size can change while the channel is on.
        channel.from &= !(size - 1);
        channel.to &= !(size - 1);
        let channel = &self.dma.channels[index];
        // The cartridge only counts up.
        let from_step = if (8..14).contains(&(channel.from >> 24)) {
            size
        } else {
            step(control, 7, size)
        };
        let to_step = if is_sound { 0 } else { step(control, 5, size) };
        let (source, target) = (self.region(channel.from), self.region(channel.to));
        let [first, next] = if words {
            [
                source.long + target.long,
                source.next_long + target.next_long,
            ]
        } else {
            [
                source.short + target.short,
                source.next_short + target.next_short,
            ]
        }
        .map(u64::from);
        if channel.fresh {
            let both = source.cartridge && target.cartridge;
            // The cartridge's first access can be faster than the next ones.
            self.time.clock = self.time.clock + if both { 4 } else { 2 } + first - next;
            if index == 3 && channel.to >> 24 == 0xD {
                self.backup.expect_bits(channel.left);
            }
        } else if source.cartridge && channel.from & 0x1_FFFF == 0 {
            // The cartridge's address counter has 16 bits.
            let [first, next] = if words {
                [source.long, source.next_long]
            } else {
                [source.short, source.next_short]
            }
            .map(u64::from);
            self.time.clock = self.time.clock + first - next;
        }
        let channel = &mut self.dma.channels[index];
        channel.fresh = false;
        let mut end = self.next_event.max(self.time.clock + 1);
        if matches!(channel.to >> 24, 5..=7) {
            // What comes after a line is drawn is too late for it.
            end = end.min(self.next_line_drawn());
        }
        let channel = &mut self.dma.channels[index];
        let fitting = (end - self.time.clock).div_ceil(next);
        let (from, to) = (channel.from, channel.to);
        // Other memory has other times, so blocks end at borders.
        let left = channel.left;
        let count = u64::from(left).min(fitting) as u32;
        let count = count
            .min(units_to_border(from, from_step, size))
            .min(units_to_border(to, to_step, size));
        channel.left -= count;
        channel.from = from.wrapping_add(from_step.wrapping_mul(count));
        channel.to = to.wrapping_add(to_step.wrapping_mul(count));
        let clock = self.time.clock;
        let in_order = from_step == size && to_step == size;
        if !(in_order && self.copy(index, [from, to], count, size)) {
            self.move_units(index, [from, to], [from_step, to_step], count, words, next);
        }
        self.time.clock = clock + u64::from(count) * next;
        self.time = self.after_pause(self.time, source.cartridge || target.cartridge);
        if self.dma.channels[index].left == 0 {
            self.finish_dma(index);
        }
    }

    fn move_units(
        &mut self,
        index: usize,
        [mut from, mut to]: [u32; 2],
        [from_step, to_step]: [u32; 2],
        count: u32,
        words: bool,
        cycles: u64,
    ) {
        let mut clock = self.time.clock;
        let mut latch = self.dma.channels[index].latch;
        for _ in 0..count {
            // Below 0x2000000 there is only the BIOS, which DMA cannot read.
            let readable = from >> 24 >= 2;
            if words {
                if readable {
                    latch = self.read32(from, clock);
                }
                self.write32(to, latch, clock);
            } else {
                if readable {
                    latch = u32::from(self.read16(from, clock)) * 0x1_0001;
                }
                self.write16(to, (latch >> (8 * (to & 2))) as u16, clock);
            }
            from = from.wrapping_add(from_step);
            to = to.wrapping_add(to_step);
            clock += cycles;
        }
        self.dma.channels[index].latch = latch;
    }

    /// Copies a whole block at once if it lies in plain memory on both sides.
    fn copy(&mut self, index: usize, [from, to]: [u32; 2], count: u32, unit: u32) -> bool {
        #[cfg(test)]
        if self.waiting.no_shortcuts {
            return false;
        }
        let size = count * unit;
        let (Some(source), Some(target)) = (self.block(from, size), self.block(to, size)) else {
            return false;
        };
        if target >= ROM || source < target + size as usize && target < source + size as usize {
            return false;
        }
        self.write_block(source, target, size as usize, self.time.clock);
        let last = from + size - unit;
        let clock = self.time.clock;
        self.dma.channels[index].latch = if unit == 4 {
            self.read32(last, clock)
        } else {
            u32::from(self.read16(last, clock)) * 0x1_0001
        };
        true
    }

    fn finish_dma(&mut self, index: usize) {
        let clock = self.time.clock;
        let channel = &mut self.dma.channels[index];
        channel.start = NEVER;
        let control = channel.control;
        if control & REPEATS != 0 && channel.trigger() != Trigger::AtOnce {
            self.load_count(index);
            if control >> 5 & 3 == 3 {
                self.load_target(index);
            }
        } else {
            channel.control &= !ON;
            self.timers_changed();
        }
        if control & INTERRUPTS != 0 {
            self.request(IRQ_DMA << index, clock);
        }
    }
}
