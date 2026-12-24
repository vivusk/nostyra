//! The DMA controller: registers, and the ways to move data.

use nostyra_core_kit::state_fields;

use crate::console::Console;
use crate::interrupts::line;
use crate::memory::RAM;

pub const CHANNELS: usize = 7;

/// Devices by channel number.
pub mod channel {
    pub const MDEC_IN: usize = 0;
    pub const MDEC_OUT: usize = 1;
    pub const GPU: usize = 2;
    pub const CDROM: usize = 3;
    pub const SPU: usize = 4;
    pub const ORDERING_TABLE: usize = 6;
}

mod control {
    pub const FROM_RAM: u32 = 1;
    pub const BACKWARD: u32 = 1 << 1;
    pub const CHOPPED: u32 = 1 << 8;
    pub const BUSY: u32 = 1 << 24;
    pub const FORCED: u32 = 1 << 28;
    pub const WRITABLE: u32 = 0x7177_0703;
}

/// Cycles per word, without what the row changes of the memory cost.
const WORD_TIME: [u64; CHANNELS] = [1, 1, 1, 24, 4, 20, 1];
/// The SPU takes 24 halfwords during each sample, so it makes the blocks wait.
const SOUND_WORD_TIME: u64 = 64;

/// Command lists run ahead of the GPU by this much: about what its buffer holds.
const LIST_LEAD: u64 = 600;
/// A list is looked at again after this time, so that endless ones end.
const LIST_TIME: u64 = 8192;

pub const NEVER: u64 = u64::MAX;

#[derive(Clone, Copy)]
pub struct Channel {
    pub base: u32,
    pub count: u32,
    pub control: u32,
    /// When to look at the running transfer again. [`NEVER`] also if it waits for the device.
    pub due: u64,
    /// All data is moved; what is left is the time that it takes.
    is_over: bool,
}
state_fields!(Channel: base, count, control, due, is_over);

pub struct Dma {
    pub channels: [Channel; CHANNELS],
    /// Which channels are on, and their priorities.
    pub enable: u32,
    interrupt: u32,
}
state_fields!(Dma: channels, enable, interrupt);

impl Dma {
    pub fn new() -> Self {
        let idle = Channel {
            base: 0,
            count: 0,
            control: 0,
            due: NEVER,
            is_over: false,
        };
        let mut channels = [idle; CHANNELS];
        channels[channel::ORDERING_TABLE].control = control::BACKWARD;
        Self {
            channels,
            enable: 0x0765_4321,
            interrupt: 0,
        }
    }

    pub fn next(&self) -> u64 {
        self.channels
            .iter()
            .fold(NEVER, |next, channel| next.min(channel.due))
    }

    fn is_running(&self, n: usize) -> bool {
        self.channels[n].control & control::BUSY != 0 && self.enable >> (4 * n + 3) & 1 != 0
    }

    fn interrupts(&self) -> bool {
        self.interrupt & 1 << 15 != 0
            || self.interrupt & 1 << 23 != 0 && self.interrupt & 0x7F00_0000 != 0
    }

    fn read(&self, address: u32) -> u32 {
        let n = (address >> 4 & 7) as usize;
        match (n, address & 0xC) {
            (0..CHANNELS, 0) => self.channels[n].base,
            (0..CHANNELS, 4) => self.channels[n].count,
            (0..CHANNELS, _) => self.channels[n].control,
            (_, 0) => self.enable,
            (_, 4) => self.interrupt | u32::from(self.interrupts()) << 31,
            (_, 8) => 0x7FFA_C68B,
            _ => 0x00FF_FFF7,
        }
    }
}

impl Console {
    pub(crate) fn read_dma(&self, address: u32) -> u32 {
        self.dma.read(address)
    }

    pub(crate) fn write_dma(&mut self, address: u32, value: u32, now: u64) {
        let n = (address >> 4 & 7) as usize;
        match (n, address & 0xC) {
            (0..CHANNELS, 0) => self.dma.channels[n].base = value & 0xFF_FFFF,
            (0..CHANNELS, 4) => self.dma.channels[n].count = value,
            (0..CHANNELS, _) => {
                let channel = &mut self.dma.channels[n];
                channel.control = if n == channel::ORDERING_TABLE {
                    value & (control::BUSY | control::FORCED | 1 << 30) | control::BACKWARD
                } else {
                    value & control::WRITABLE
                };
                channel.due = NEVER;
                channel.is_over = false;
                self.serve_dma(n, now);
            }
            (_, 0) => {
                self.dma.enable = value;
                for n in 0..CHANNELS {
                    if self.dma.channels[n].due == NEVER {
                        self.serve_dma(n, now);
                    }
                }
            }
            (_, 4) => self.change_dma_interrupt(|interrupt| {
                let flags = *interrupt & 0x7F00_0000 & !value;
                *interrupt = value & 0x00FF_803F | flags;
            }),
            _ => {}
        }
    }

    /// Every change of the interrupt register: the processor hears of it when the summary
    /// of all its bits goes from 0 to 1.
    fn change_dma_interrupt(&mut self, change: impl FnOnce(&mut u32)) {
        let was = self.dma.interrupts();
        change(&mut self.dma.interrupt);
        if !was && self.dma.interrupts() {
            self.interrupts.request(line::DMA);
        }
    }

    /// Goes on with a transfer: when it is started, when it is due, and when the device has
    /// become ready.
    pub(crate) fn serve_dma(&mut self, n: usize, now: u64) {
        if !self.dma.is_running(n) {
            self.dma.channels[n].due = NEVER;
            return;
        }
        if n == channel::SPU {
            self.run_spu(now);
        }
        if self.dma.channels[n].is_over {
            return self.finish_dma(n);
        }
        match self.dma.channels[n].control >> 9 & 3 {
            0 => self.run_burst(n, now),
            1 => self.run_blocks(n, now),
            2 if n == channel::GPU => self.run_list(now),
            _ => self.dma.channels[n].due = NEVER,
        }
    }

    fn finish_dma(&mut self, n: usize) {
        let channel = &mut self.dma.channels[n];
        channel.control &= !(control::BUSY | control::FORCED);
        channel.due = NEVER;
        channel.is_over = false;
        self.change_dma_interrupt(|interrupt| {
            if *interrupt >> (16 + n) & 1 != 0 && *interrupt & 1 << 23 != 0 {
                *interrupt |= 1 << (24 + n);
            }
        });
    }

    /// All data has moved; the transfer ends after `time`.
    fn end_dma_after(&mut self, n: usize, now: u64, time: u64) {
        let channel = &mut self.dma.channels[n];
        channel.is_over = true;
        channel.due = now + time;
    }

    fn word_time(&self, n: usize) -> u64 {
        // The usual slow setting of the drive's port.
        if n == channel::CDROM && self.control[6] & 1 << 8 != 0 {
            40
        } else {
            WORD_TIME[n]
        }
    }

    /// Everything at once. The processor stands still, unless it gets a share of the time.
    fn run_burst(&mut self, n: usize, now: u64) {
        let Channel {
            base,
            count,
            control,
            ..
        } = self.dma.channels[n];
        let is_forced = control & control::FORCED != 0;
        if !is_forced && (n == channel::ORDERING_TABLE || !self.dma_is_ready(n, now)) {
            self.dma.channels[n].due = NEVER;
            return;
        }
        self.dma.channels[n].control &= !control::FORCED;
        let words = match count & 0xFFFF {
            0 => 0x1_0000,
            words => words,
        };
        let end = if n == channel::ORDERING_TABLE {
            self.clear_ordering_table(base, words);
            base
        } else {
            self.move_words(n, base, words, control, now)
        };
        let time = u64::from(words) * self.word_time(n) + u64::from(words >> 4);
        if control & control::CHOPPED != 0 {
            let window = 1 << (control >> 16 & 7);
            let pause = 1 << (control >> 20 & 7);
            self.dma.channels[n].base = end & 0xFF_FFFF;
            self.dma.channels[n].count &= 0xFFFF_0000;
            self.end_dma_after(n, now, time + time / window * pause);
        } else {
            self.clock += time;
            self.finish_dma(n);
        }
    }

    /// Block by block, whenever the device asks for one.
    fn run_blocks(&mut self, n: usize, now: u64) {
        let size = match self.dma.channels[n].count & 0xFFFF {
            0 => 0x1_0000,
            size => size,
        };
        let mut time = 0;
        loop {
            if !self.dma_is_ready(n, now) {
                self.dma.channels[n].due = if time > 0 { now + time } else { NEVER };
                return;
            }
            let Channel {
                base,
                count,
                control,
                ..
            } = self.dma.channels[n];
            let end = self.move_words(n, base, size, control, now + time);
            let word_time = if n == channel::SPU {
                SOUND_WORD_TIME
            } else {
                self.word_time(n)
            };
            time += u64::from(size) * word_time + u64::from(size / 5) + 10;
            let blocks = (count >> 16).wrapping_sub(1) & 0xFFFF;
            let channel = &mut self.dma.channels[n];
            channel.control &= !control::FORCED;
            channel.count = blocks << 16 | count & 0xFFFF;
            channel.base = end & 0xFF_FFFF;
            if blocks == 0 {
                return self.end_dma_after(n, now, time);
            }
            if time >= LIST_TIME {
                channel.due = now + time;
                return;
            }
        }
    }

    /// Moves words between RAM and a device and returns the address behind the last one.
    fn move_words(&mut self, n: usize, base: u32, words: u32, control: u32, now: u64) -> u32 {
        let step = if control & control::BACKWARD != 0 {
            u32::MAX - 3
        } else {
            4
        };
        let mut address = base & !3;
        if n == channel::SPU {
            let writes = control & control::FROM_RAM != 0;
            self.move_sound(address, words, step, writes);
            return address.wrapping_add(step.wrapping_mul(words));
        }
        if control & control::FROM_RAM != 0 {
            for _ in 0..words {
                let word = self.memory.word(address);
                self.dma_write(n, word, now);
                address = address.wrapping_add(step);
            }
        } else {
            for _ in 0..words {
                let word = self.dma_read(n, now);
                self.poke_word(address, word);
                address = address.wrapping_add(step);
            }
        }
        address
    }

    /// Chains empty entries: each points to the one before it.
    fn clear_ordering_table(&mut self, base: u32, words: u32) {
        let mut address = base & 0xFF_FFFC;
        for i in 0..words {
            // The count may run below address 0, where there is no RAM.
            if address < 0x80_0000 {
                let next = if i + 1 == words {
                    0xFF_FFFF
                } else {
                    address.wrapping_sub(4) & 0xFF_FFFF
                };
                self.poke_word(address, next);
            }
            address = address.wrapping_sub(4) & 0xFF_FFFF;
        }
    }

    /// Sends a chain of commands to the GPU.
    fn run_list(&mut self, now: u64) {
        let mut time = 0;
        loop {
            let ready = self.gpu.busy_until().saturating_sub(LIST_LEAD);
            if !self.dma_is_ready(channel::GPU, now) {
                self.dma.channels[channel::GPU].due = NEVER;
                return;
            }
            if ready > now + time || time >= LIST_TIME {
                self.dma.channels[channel::GPU].due = ready.max(now + time).max(now + 1);
                return;
            }
            let base = self.dma.channels[channel::GPU].base & 0xFF_FFFC;
            let header = self.memory.word(base);
            let words = header >> 24;
            for i in 1..=words {
                let word = self.memory.word(base.wrapping_add(i * 4));
                self.write_gpu([word], now + time);
            }
            time += u64::from(words) + 8;
            let next = header & 0xFF_FFFF;
            self.dma.channels[channel::GPU].base = next;
            // Any address outside of memory ends the list, not just the usual mark.
            if next & 0x80_0000 != 0 {
                if next != 0xFF_FFFF {
                    self.change_dma_interrupt(|interrupt| *interrupt |= 1 << 15);
                }
                return self.end_dma_after(channel::GPU, now, time);
            }
        }
    }

    /// Writes a word to RAM and tells the decoded code.
    pub(crate) fn poke_word(&mut self, address: u32, value: u32) {
        let at = address as usize & (RAM - 4);
        if let Some(target) = self.memory.ram[at..].first_chunk_mut() {
            *target = value.to_le_bytes();
        }
        self.code.written(at);
    }

    /// Whether the device wants to give or take data now.
    fn dma_is_ready(&self, n: usize, now: u64) -> bool {
        match n {
            channel::GPU => self.gpu.is_ready_for_dma(),
            channel::MDEC_IN => self.mdec.is_ready_for_input(),
            channel::MDEC_OUT => self.mdec.is_ready_for_output(now),
            channel::CDROM => self.cdrom.has_data(),
            channel::SPU => {
                let writes = self.dma.channels[n].control & control::FROM_RAM != 0;
                self.spu.is_ready_for_dma(writes)
            }
            _ => false,
        }
    }

    fn dma_read(&mut self, n: usize, now: u64) -> u32 {
        match n {
            channel::MDEC_OUT => self.mdec.read(true, now),
            channel::GPU => self.gpu.read_data(),
            channel::CDROM => u32::from_le_bytes([0; 4].map(|_: u8| self.next_data_byte())),
            _ => 0,
        }
    }

    fn dma_write(&mut self, n: usize, word: u32, now: u64) {
        match n {
            channel::MDEC_IN => self.mdec.write(word, now),
            channel::GPU => self.write_gpu([word], now),
            _ => {}
        }
    }
}
