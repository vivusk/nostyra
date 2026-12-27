//! The DMA controller. A transfer happens at once when it is started; that it is over
//! shows after the time it would have taken.

use crate::bus::{RAM_BYTES, SCRATCH_BYTES};
use crate::console::{Console, Event};
use crate::gif::{long, Path};

pub const VIF0: usize = 0;
pub const VIF1: usize = 1;
pub const GIF: usize = 2;
pub const FROM_IPU: usize = 3;
pub const TO_IPU: usize = 4;
pub const SIF0: usize = 5;
pub const FROM_SPR: usize = 8;
pub const TO_SPR: usize = 9;

const RUNS: u32 = 1 << 8;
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
                self.move_data(number, channel, from_spr);
                portion += channel.qwc;
                let channel = &mut self.dma.channels[number];
                channel.moved += channel.qwc;
                channel.madr = channel.madr.wrapping_add(channel.qwc * 16);
                if from_spr {
                    let dma = &mut self.dma;
                    let madr = &mut dma.channels[number].madr;
                    *madr = dma.rbor | *madr & dma.rbsr;
                }
                self.dma.channels[number].qwc = 0;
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

    fn release(&mut self, number: usize) {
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

    fn next_tag(&mut self, number: usize) {
        let channel = self.dma.channels[number];
        if matches!(number, FROM_SPR) {
            // A chain with the tags in the data: they are in the scratchpad.
            let tag = self.scratch_quad(channel.sadr);
            let low = long(&tag);
            let to = &mut self.dma.channels[number];
            to.sadr = (to.sadr + 16) & 0x3FFF;
            to.qwc = low as u32 & 0xFFFF;
            to.madr = (low >> 32) as u32 & !15;
            to.chcr = to.chcr & 0xFFFF | low as u32 & 0xFFFF_0000;
            to.last = low >> 28 & 7 == 7 || low >> 31 & 1 != 0 && to.chcr & TAG_INTERRUPT != 0;
            return;
        }
        let ring = (self.ring_reader() == Some(number)).then_some((self.dma.rbor, self.dma.rbsr));
        let mut tag = [0; 16];
        if let Some(from) = self.stretch(channel.tadr, 16) {
            tag.copy_from_slice(from);
        }
        let low = long(&tag);
        let address = (low >> 32) as u32 & !15;
        let to = &mut self.dma.channels[number];
        to.qwc = low as u32 & 0xFFFF;
        to.chcr = to.chcr & 0xFFFF | low as u32 & 0xFFFF_0000;
        let behind = channel.tadr.wrapping_add(16);
        let in_ring = |at: u32| ring.map_or(at, |(base, mask)| base | at & mask);
        let depth = channel.chcr >> 4 & 3;
        let id = low >> 28 & 7;
        to.last = low >> 31 & 1 != 0 && to.chcr & TAG_INTERRUPT != 0;
        let after_data = behind.wrapping_add(to.qwc * 16);
        match id {
            0 => {
                to.madr = address;
                to.tadr = in_ring(behind);
                to.last = true;
            }
            1 => {
                to.madr = in_ring(behind);
                to.tadr = in_ring(after_data);
            }
            2 => {
                to.madr = in_ring(behind);
                to.tadr = address;
            }
            3 | 4 => {
                to.madr = address;
                to.tadr = in_ring(behind);
            }
            5 => {
                to.madr = in_ring(behind);
                to.tadr = address;
                if depth < 2 {
                    to.asr[depth as usize] = after_data;
                    to.chcr = to.chcr & !(3 << 4) | (depth + 1) << 4;
                } else {
                    to.last = true;
                }
            }
            6 => {
                to.madr = in_ring(behind);
                if depth > 0 {
                    to.tadr = to.asr[depth as usize - 1];
                    to.chcr = to.chcr & !(3 << 4) | (depth - 1) << 4;
                } else {
                    to.last = true;
                }
            }
            _ => {
                to.madr = in_ring(behind);
                to.last = true;
            }
        }
        to.moved += 1;
        if channel.chcr & TAG_TOO != 0 {
            match number {
                VIF0 | VIF1 => self.feed_vif(number, &tag[8..]),
                _ => {}
            }
        }
        if number == TO_SPR && channel.chcr & TAG_TOO != 0 {
            self.write_scratch(channel.sadr, &tag);
            let to = &mut self.dma.channels[number];
            to.sadr = (to.sadr + 16) & 0x3FFF;
        }
    }

    fn scratch_quad(&self, at: u32) -> [u8; 16] {
        let from = RAM_BYTES + (at as usize & (SCRATCH_BYTES - 16));
        let mut quad = [0; 16];
        quad.copy_from_slice(&self.memory[from..from + 16]);
        quad
    }

    fn write_scratch(&mut self, at: u32, data: &[u8]) {
        for (i, quad) in data.as_chunks::<16>().0.iter().enumerate() {
            let to = RAM_BYTES + ((at as usize + i * 16) & (SCRATCH_BYTES - 16));
            self.memory[to..to + 16].copy_from_slice(quad);
        }
    }

    /// The data of a channel, out of memory; what is not there is zero.
    fn collect(&mut self, number: usize, channel: Channel) -> Vec<u8> {
        let bytes = channel.qwc as usize * 16;
        let mut data = std::mem::take(&mut self.moving);
        data.clear();
        data.reserve(bytes);
        let ring = (self.ring_reader() == Some(number)
            && channel.madr & !self.dma.rbsr == self.dma.rbor)
            .then_some((self.dma.rbor, self.dma.rbsr));
        let mut at = channel.madr;
        while data.len() < bytes {
            let mut count = bytes - data.len();
            // Up to the end of the ring, of the scratchpad, of memory.
            if let Some((_, mask)) = ring {
                count = count.min((mask - (at & mask) + 16) as usize & !15).max(16);
            }
            if at >> 31 != 0 {
                count = count.min(SCRATCH_BYTES - (at as usize & (SCRATCH_BYTES - 1)));
            } else {
                let physical = at as usize & 0x1FFF_FFFF;
                if physical < RAM_BYTES {
                    count = count.min(RAM_BYTES - physical);
                }
            }
            match self.stretch(at, count) {
                Some(from) => data.extend_from_slice(from),
                None => data.resize(data.len() + count, 0),
            }
            at = at.wrapping_add(count as u32);
            if let Some((base, mask)) = ring {
                at = base | at & mask;
            }
        }
        data
    }

    fn move_data(&mut self, number: usize, channel: Channel, into_ring: bool) {
        match number {
            VIF1 if channel.chcr & 1 == 0 => self.receive_from_screen(channel),
            VIF0 | VIF1 | GIF => {
                let data = self.collect(number, channel);
                if number == GIF {
                    self.feed_third_path(&data);
                } else {
                    self.feed_vif(number, &data);
                }
                self.moving = data;
            }
            TO_SPR => {
                let data = self.collect(number, channel);
                self.write_scratch(channel.sadr, &data);
                self.moving = data;
                let to = &mut self.dma.channels[number];
                to.sadr = (to.sadr + channel.qwc * 16) & 0x3FFF;
            }
            _ => self.out_of_scratch(channel, into_ring),
        }
    }

    fn out_of_scratch(&mut self, channel: Channel, into_ring: bool) {
        // Interleaved: so many quadwords moved, so many left out.
        let skips = channel.chcr >> 2 & 3 == 2;
        let (skip, run) = (self.dma.sqwc & 0xFF, self.dma.sqwc >> 16 & 0xFF);
        let mut to = channel.madr;
        for i in 0..channel.qwc {
            let quad = self.scratch_quad(channel.sadr + i * 16);
            if into_ring {
                to = self.dma.rbor | to & self.dma.rbsr;
            }
            let place = to;
            if let Some(memory) = self.stretch(place, 16) {
                memory.copy_from_slice(&quad);
            }
            self.memory_changed(place, 16);
            to = to.wrapping_add(16);
            if skips && run > 0 && (i + 1) % run == 0 {
                to = to.wrapping_add(skip * 16);
            }
        }
        let from = &mut self.dma.channels[FROM_SPR];
        from.sadr = (from.sadr + channel.qwc * 16) & 0x3FFF;
    }

    /// A picture that the graphics chip sends back.
    fn receive_from_screen(&mut self, channel: Channel) {
        let bytes = channel.qwc as usize * 16;
        let mut data = std::mem::take(&mut self.gs.outgoing);
        data.resize(data.len().max(bytes), 0);
        if let Some(to) = self.stretch(channel.madr, bytes) {
            to.copy_from_slice(&data[..bytes]);
        }
        self.memory_changed(channel.madr, bytes as u32);
        data.drain(..bytes);
        self.gs.outgoing = data;
    }

    // ---- the third path to the graphics chip ----

    pub fn third_path_waits(&self) -> bool {
        self.third_at < self.third.len()
    }

    fn third_path_masked(&self) -> bool {
        self.gif_masked || self.loose.gif_mode & 1 != 0
    }

    pub fn feed_third_path(&mut self, data: &[u8]) {
        if !self.third_path_waits() && !self.third_path_masked() {
            self.third_path.take(&mut self.gs, data, false);
            return self.look_at_screen();
        }
        if !self.third_path_waits() {
            self.third.clear();
            self.third_at = 0;
        }
        self.third.extend_from_slice(data);
        self.run_third_path();
    }

    /// `mskpath3`. Programs open the path for a moment to let one packet through.
    pub fn mask_third_path(&mut self, masked: bool) {
        let opens = self.gif_masked && !masked;
        self.gif_masked = masked;
        if opens && self.third_path_waits() && !self.third_path_masked() {
            let data = std::mem::take(&mut self.third);
            self.third_at += self
                .third_path
                .take(&mut self.gs, &data[self.third_at..], true);
            self.third = data;
            self.third_path_moved();
        }
    }

    /// Lets everything through that waits, if the path is open.
    pub fn run_third_path(&mut self) {
        if !self.third_path_waits() || self.third_path_masked() {
            return;
        }
        let data = std::mem::take(&mut self.third);
        self.third_path
            .take(&mut self.gs, &data[self.third_at..], false);
        self.third_at = data.len();
        self.third = data;
        self.third_path_moved();
    }

    fn third_path_moved(&mut self) {
        self.look_at_screen();
        if !self.third_path_waits() {
            self.release(GIF);
        }
    }

    pub fn reset_third_path(&mut self) {
        self.third_path = Path::default();
        self.third.clear();
        self.third_at = 0;
        self.release(GIF);
    }
}
