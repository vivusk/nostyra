//! Transfers that the chip does itself.

use super::*;

/// A piece of a copy from the processor's memory.
pub struct Chunk {
    /// Word address.
    pub source: u32,
    pub words: u32,
    /// When it is done.
    pub until: i32,
}

impl Vdp {
    fn dma_length(&self) -> u32 {
        let length = u32::from(self.registers[20]) << 8 | u32::from(self.registers[19]);
        if length == 0 {
            0x1_0000
        } else {
            length
        }
    }

    fn set_dma_length(&mut self, length: u32) {
        self.registers[19] = length as u8;
        self.registers[20] = (length >> 8) as u8;
    }

    fn set_dma_source(&mut self, source: u32) {
        self.registers[21] = source as u8;
        self.registers[22] = (source >> 8) as u8;
    }

    /// The next piece of a copy: as much as fits into the current line. The words then go to
    /// [`store_chunk`](Self::store_chunk).
    pub fn next_chunk(&mut self, now: i32) -> Chunk {
        self.catch_up(now);
        let length = self.dma_length();
        let (line, time) = self.time_in_line(now);
        let accesses = if self.code & 0xF == 1 { 2 } else { 1 };
        let slots = self.slots(self.in_vblank(line));
        let fitting = ((LINE - time) * slots / (LINE * accesses)).max(1);
        let words = length.min(fitting as u32);
        let source = u32::from(self.registers[23] & 0x7F) << 16
            | u32::from(self.registers[22]) << 8
            | u32::from(self.registers[21]);
        self.set_dma_source(source + words);
        self.set_dma_length(length - words);
        let end = now + (words as i32 * accesses * LINE + slots - 1) / slots;
        Chunk {
            source,
            words,
            until: if words < length {
                end.max(now + LINE - time)
            } else {
                end
            },
        }
    }

    /// Returns whether the copy goes on.
    pub fn store_chunk(&mut self, words: impl Iterator<Item = u16>) -> bool {
        for word in words {
            self.store(word);
        }
        self.registers[19] | self.registers[20] != 0
    }

    /// Time for `count` steps of `accesses` each, which may reach into later lines.
    fn dma_end(&self, now: i32, count: u32, accesses: i32) -> i32 {
        let (mut line, time) = self.time_in_line(now);
        let mut left = count as i32 * accesses;
        let mut at = now;
        let mut line_end = now + LINE - time;
        loop {
            let slots = self.slots(self.in_vblank(line));
            let fitting = (line_end - at) * slots / LINE;
            if left <= fitting {
                return at + left * LINE / slots;
            }
            left -= fitting;
            at = line_end;
            line_end += LINE;
            line = (line + 1) % self.lines_per_frame();
        }
    }

    pub(super) fn fill(&mut self, value: u16, now: i32) {
        let length = self.dma_length();
        // The word that starts it is written like any other.
        let start = self.address;
        self.store(value);
        if self.code & 0xF == 1 {
            let step = u32::from(self.registers[15]);
            let mut address = start;
            for _ in 0..length {
                self.write_vram_byte(address ^ 1, (value >> 8) as u8);
                address = (address + step) & 0xFFFF;
            }
            self.address = address;
        } else {
            for _ in 0..length {
                self.store(value);
            }
        }
        self.finish_dma(length);
        self.dma_until = self.dma_end(now, length, 1);
    }

    pub(super) fn copy_within(&mut self, now: i32) {
        let length = self.dma_length();
        let mut source = u32::from(self.registers[22]) << 8 | u32::from(self.registers[21]);
        for _ in 0..length {
            let value = self.vram_byte(source ^ 1);
            self.write_vram_byte(self.address ^ 1, value);
            source = (source + 1) & 0xFFFF;
            self.address = (self.address + u32::from(self.registers[15])) & 0x1_FFFF;
        }
        self.finish_dma(length);
        self.dma_until = self.dma_end(now, length, 2);
    }

    fn finish_dma(&mut self, length: u32) {
        let source = u32::from(self.registers[22]) << 8 | u32::from(self.registers[21]);
        self.set_dma_source(source.wrapping_add(length));
        self.set_dma_length(0);
    }
}
