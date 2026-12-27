//! The DMA controller. A transfer happens at once when it is started; that it is over
//! shows after the time it would have taken.

mod moving;
mod tags;
#[cfg(test)]
mod tests;

use crate::console::{Console, Event};

pub const VIF0: usize = 0;
pub const VIF1: usize = 1;
pub const GIF: usize = 2;
pub const FROM_IPU: usize = 3;
pub const TO_IPU: usize = 4;
pub const SIF0: usize = 5;
pub const FROM_SPR: usize = 8;
pub const TO_SPR: usize = 9;

const RUNS: u32 = 1 << 8;
/// In the control register: the processor gets the bus now and then during a transfer.
const SHARES: u32 = 1 << 1;
const TAG_INTERRUPT: u32 = 1 << 7;
const TAG_TOO: u32 = 1 << 6;
/// Quadwords that one start may move before other things get their turn.
const PORTION: u32 = 1 << 16;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Channel {
    pub chcr: u32,
    pub madr: u32,
    pub qwc: u32,
    pub tadr: u32,
    pub asr: [u32; 2],
    pub sadr: u32,
    /// Tags end with the data at hand.
    last: bool,
    /// Quadwords moved since the last completion was planned.
    moved: u32,
}

kept!(Channel {
    chcr,
    madr,
    qwc,
    tadr,
    asr,
    sadr,
    last,
    moved
});

#[derive(Clone, PartialEq, Debug)]
pub struct Dma {
    pub channels: [Channel; 10],
    pub ctrl: u32,
    pub stat: u32,
    pub pcr: u32,
    pub sqwc: u32,
    pub rbsr: u32,
    pub rbor: u32,
    pub stadr: u32,
    pub enable: u32,
}

kept!(Dma {
    channels,
    ctrl,
    stat,
    pcr,
    sqwc,
    rbsr,
    rbor,
    stadr,
    enable
});

impl Default for Dma {
    fn default() -> Self {
        Self {
            channels: Default::default(),
            // The system switches it on before any program runs.
            ctrl: 1,
            stat: 0,
            pcr: 0,
            sqwc: 0,
            rbsr: 0,
            rbor: 0,
            stadr: 0,
            enable: 0x1201,
        }
    }
}

/// Which channel's registers are at an address.
const fn channel_at(at: u32) -> Option<usize> {
    Some(match at >> 8 & 0xFF {
        0x80 => 0,
        0x90 => 1,
        0xA0 => 2,
        0xB0 => 3,
        0xB4 => 4,
        0xC0 => 5,
        0xC4 => 6,
        0xC8 => 7,
        0xD0 => 8,
        0xD4 => 9,
        _ => return None,
    })
}

impl Console {
    /// `bc0t` and `bc0f`: all the channels that the program chose are done.
    pub fn dma_condition(&self) -> bool {
        (!self.dma.pcr | self.dma.stat) & 0x3FF == 0x3FF
    }

    pub fn dma_interrupts(&self) -> bool {
        self.dma.stat & self.dma.stat >> 16 & 0x3FF != 0
    }

    pub fn read_dma(&mut self, at: u32) -> u32 {
        let dma = &self.dma;
        if let Some(number) = channel_at(at) {
            let channel = &dma.channels[number];
            return match at & 0xF0 {
                0x00 => channel.chcr,
                0x10 => channel.madr,
                0x20 => channel.qwc,
                0x30 => channel.tadr,
                0x40 => channel.asr[0],
                0x50 => channel.asr[1],
                0x80 => channel.sadr,
                _ => 0,
            };
        }
        match at & 0xFFF0 {
            0xE000 => dma.ctrl,
            0xE010 => dma.stat,
            0xE020 => dma.pcr,
            0xE030 => dma.sqwc,
            0xE040 => dma.rbsr,
            0xE050 => dma.rbor,
            0xE060 => dma.stadr,
            _ => 0,
        }
    }

    pub fn write_dma(&mut self, at: u32, value: u32) {
        let dma = &mut self.dma;
        if let Some(number) = channel_at(at) {
            let channel = &mut dma.channels[number];
            match at & 0xF0 {
                0x00 => {
                    if channel.chcr & RUNS != 0 {
                        // While it runs only stopping it does something.
                        if value & RUNS == 0 {
                            channel.chcr &= !RUNS;
                            self.plan(Event::Dma0 as usize + number, u64::MAX);
                        }
                        return;
                    }
                    channel.chcr = value;
                    if value & RUNS != 0 {
                        // A chain that is begun with data at hand goes by the tag that is
                        // in the register already.
                        let tag = value >> 28 & 7;
                        channel.last = value >> 2 & 3 == 1
                            && channel.qwc > 0
                            && (matches!(tag, 0 | 7)
                                || value >> 31 != 0 && value & TAG_INTERRUPT != 0);
                        self.run_channel(number);
                    }
                }
                0x10 => channel.madr = value & !15,
                0x20 => channel.qwc = value & 0xFFFF,
                0x30 => channel.tadr = value & !15,
                0x40 => channel.asr[0] = value & !15,
                0x50 => channel.asr[1] = value & !15,
                0x80 => channel.sadr = value & 0x3FF0,
                _ => {}
            }
            return;
        }
        match at & 0xFFF0 {
            0xE000 => {
                dma.ctrl = value;
                self.start_waiting_channels();
            }
            0xE010 => {
                dma.stat = (dma.stat & !(value & 0xFFFF)) ^ (value & 0xFFFF_0000);
                self.look_soon();
            }
            0xE020 => dma.pcr = value,
            0xE030 => dma.sqwc = value,
            0xE040 => dma.rbsr = value,
            0xE050 => dma.rbor = value,
            0xE060 => dma.stadr = value,
            _ => {}
        }
    }

    /// The channels of the scratchpad, which never wait for a unit, keep the bus until they
    /// are done, and the processor waits when it wants to reach a register, unless it was
    /// told to get its turns. So it is in ps2tek ("D_CTRL"), if it is read backwards; the
    /// film player of a game relies on it: it starts the next transfer without looking.
    pub fn wait_for_bus(&mut self) {
        for number in [FROM_SPR, TO_SPR] {
            let event = Event::Dma0 as usize + number;
            while self.dma.channels[number].chcr & RUNS != 0
                && self.dma.ctrl & SHARES == 0
                && self.events[event] != u64::MAX
            {
                let left = self.events[event].saturating_sub(self.now());
                self.cpu.slice -= left as i32;
                self.events[event] = u64::MAX;
                self.channel_due(number);
            }
        }
    }

    /// Channels that were started while the controller stood still.
    pub fn start_waiting_channels(&mut self) {
        for number in 0..10 {
            let waits = self.events[Event::Dma0 as usize + number] == u64::MAX;
            if self.dma.channels[number].chcr & RUNS != 0 && waits {
                self.run_channel(number);
            }
        }
    }

    /// The channel that takes its data out of the ring in main memory, if there is one.
    fn ring_reader(&self) -> Option<usize> {
        match self.dma.ctrl >> 2 & 3 {
            2 => Some(VIF1),
            3 => Some(GIF),
            _ => None,
        }
    }

    /// Runs a channel as far as it goes.
    pub fn run_channel(&mut self, number: usize) {
        if self.dma.ctrl & 1 == 0 || self.dma.enable >> 16 & 1 != 0 {
            return;
        }
        match number {
            SIF0..=7 => return self.run_side_channel(number),
            FROM_IPU | TO_IPU => return self.ipu_goes_on(),
            _ => {}
        }
        let begun = self.vu1_free_at.max(self.now());
        let mut portion = 0;
        loop {
            let channel = self.dma.channels[number];
            if channel.qwc > 0 {
                let from_spr = number == FROM_SPR && self.ring_reader().is_some();
                // Interleaved: so many quadwords moved, so many left out.
                let (skip, run) = (self.dma.sqwc & 0xFF, self.dma.sqwc >> 16 & 0xFF);
                let is_interleaved = channel.chcr >> 2 & 3 == 2 && run > 0;
                let count = if is_interleaved {
                    channel.qwc.min(run)
                } else {
                    channel.qwc
                };
                let part = Channel {
                    qwc: count,
                    ..channel
                };
                self.move_data(number, part, from_spr);
                portion += count;
                let channel = &mut self.dma.channels[number];
                channel.moved += count;
                channel.madr = channel.madr.wrapping_add(count * 16);
                if from_spr {
                    let dma = &mut self.dma;
                    let madr = &mut dma.channels[number].madr;
                    *madr = dma.rbor | *madr & dma.rbsr;
                }
                let channel = &mut self.dma.channels[number];
                channel.qwc -= count;
                if is_interleaved {
                    channel.madr = channel.madr.wrapping_add(skip * 16);
                    if channel.qwc > 0 {
                        continue;
                    }
                }
            }
            if channel.chcr >> 2 & 3 != 1 || channel.last {
                break;
            }
            if self.ring_reader() == Some(number) {
                let end = self.dma.channels[FROM_SPR].madr;
                if channel.tadr == end {
                    // It goes on when there is more in the ring.
                    self.dma.stat |= 1 << 14;
                    return;
                }
            }
            if portion > PORTION {
                // Goes on after the time that this took.
                let now = self.now();
                self.dma.channels[number].moved = 0;
                self.plan(Event::Dma0 as usize + number, now + u64::from(portion) * 2);
                self.dma.channels[number].last = false;
                self.resuming |= 1 << number;
                return;
            }
            self.next_tag(number);
        }
        // The vector unit's programs hold up what comes behind them.
        let now = self.now();
        let mut time = now + 16 + u64::from(self.dma.channels[number].moved) * 2;
        self.dma.channels[number].moved = 0;
        if number == VIF1 {
            time = time.max(self.vu1_begun_at.min(begun + 4_000_000));
            if self.vifs[1].stopped {
                self.held_back |= 1 << number;
                return;
            }
        } else if number == VIF0 && self.vifs[0].stopped || number == GIF && self.third_path_waits()
        {
            self.held_back |= 1 << number;
            return;
        }
        self.plan(Event::Dma0 as usize + number, time);
    }

    /// Whether a channel that moves data bit by bit has some to move.
    pub fn channel_runs(&self, number: usize) -> bool {
        self.dma.channels[number].chcr & RUNS != 0
            && self.dma.ctrl & 1 != 0
            && self.dma.enable >> 16 & 1 == 0
            // It is over; that just does not show yet.
            && self.events[Event::Dma0 as usize + number] == u64::MAX
    }

    /// Such a channel goes on with its next tag, if it has one.
    pub fn next_part(&mut self, number: usize) -> bool {
        let channel = self.dma.channels[number];
        if channel.chcr >> 2 & 3 != 1 || channel.last {
            return false;
        }
        self.next_tag(number);
        true
    }

    pub fn finish_channel(&mut self, number: usize) {
        let now = self.now();
        self.plan(Event::Dma0 as usize + number, now + 32);
    }

    /// A unit goes on that had stopped; perhaps its channel is over now.
    pub fn vif_went_on(&mut self, unit: usize) {
        if !self.vifs[unit].stopped {
            self.release(unit);
        }
    }

    pub(crate) fn release(&mut self, number: usize) {
        if self.held_back >> number & 1 != 0 {
            self.held_back &= !(1 << number);
            let now = self.now();
            self.plan(Event::Dma0 as usize + number, now + 16);
        }
    }

    pub fn channel_due(&mut self, number: usize) {
        if self.resuming >> number & 1 != 0 {
            self.resuming &= !(1 << number);
            return self.run_channel(number);
        }
        self.channel_over(number);
        // More for whoever reads the ring.
        if let (FROM_SPR, Some(reader)) = (number, self.ring_reader()) {
            let waits = self.events[Event::Dma0 as usize + reader] == u64::MAX;
            if self.dma.channels[reader].chcr & RUNS != 0 && waits {
                self.run_channel(reader);
            }
        }
    }

    pub fn channel_over(&mut self, number: usize) {
        self.dma.channels[number].chcr &= !RUNS;
        self.dma.stat |= 1 << number;
        if self.dma.stat >> (16 + number) & 1 != 0 {
            self.look_soon();
        }
    }
}
