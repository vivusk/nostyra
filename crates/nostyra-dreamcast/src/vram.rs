//! Video memory. Textures see it as rows of 64 bits, everything else as two halves of 32 bits
//! that lie side by side in those rows. It is kept the way textures see it.

use crate::halves::Halves;
use crate::memory::zeroed;

pub const VRAM: usize = 8 << 20;
pub const PAGE: usize = 0x1000;
pub const PAGES: usize = VRAM / PAGE;

pub struct Vram {
    pub data: Box<[u8; VRAM]>,
    /// Per page, when it was changed last, on a clock of its own. Not part of a state.
    changes: Box<[u32; PAGES]>,
    time: u32,
    /// Lines of pictures that did not go here.
    pub halves: Halves,
}

/// Where a byte of the 32-bit view is.
#[inline(always)]
pub fn narrow(address: u32) -> usize {
    ((address & 0x3F_FFFC) << 1 | address >> 20 & 4 | address & 3) as usize
}

impl Vram {
    pub fn new() -> Self {
        Self {
            data: zeroed!(u8, VRAM),
            changes: zeroed!(u32, PAGES),
            time: 1,
            halves: Halves::new(),
        }
    }

    #[inline(always)]
    pub fn place(address: u32) -> usize {
        if address & 0x0100_0000 == 0 {
            address as usize & (VRAM - 1)
        } else {
            narrow(address)
        }
    }

    #[inline(always)]
    pub fn touch(&mut self, at: usize) {
        self.changes[at / PAGE % PAGES] = self.time;
    }

    pub fn touch_all(&mut self) {
        self.changes.fill(self.time);
    }

    /// From now on, changes count as later than the ones before. Gives the new time.
    pub fn next_time(&mut self) -> u32 {
        self.time += 1;
        self.time
    }

    pub fn read(&self, address: u32, size: u32) -> u32 {
        let at = Self::place(address);
        (0..size as usize).fold(0, |value, i| {
            value | u32::from(self.data[(at + i) & (VRAM - 1)]) << (8 * i)
        })
    }

    pub fn write(&mut self, address: u32, size: u32, value: u32) {
        let at = Self::place(address);
        for i in 0..size as usize {
            self.data[(at + i) & (VRAM - 1)] = (value >> (8 * i)) as u8;
        }
        self.touch(at);
    }

    #[inline(always)]
    pub fn read32(&self, address: u32) -> u32 {
        word(&self.data, address)
    }

    /// Writes a word of the 32-bit view.
    #[inline(always)]
    pub fn write32(&mut self, address: u32, value: u32) {
        let at = narrow(address & !3) & (VRAM - 4);
        self.data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        self.touch(at);
    }

    /// Writes words of the 32-bit view from one place on. They go to every second word of memory.
    pub fn write_words(&mut self, address: u32, words: &[[u8; 4]]) {
        let at = narrow(address & !3) & (VRAM - 4);
        let (start, side) = (at & !7, at & 4);
        let pairs = self.data[start..].as_chunks_mut::<8>().0;
        if pairs.len() < words.len() {
            // The view goes on at its beginning, or in its other half.
            for (at, word) in (address & !3..).step_by(4).zip(words) {
                self.write32(at, u32::from_le_bytes(*word));
            }
            return;
        }
        for (pair, word) in pairs.iter_mut().zip(words) {
            pair[side..side + 4].copy_from_slice(word);
        }
        let end = start + words.len() * 8;
        for page in (start..end).step_by(PAGE).chain(end.checked_sub(8)) {
            self.touch(page);
        }
    }

    pub fn write_block(&mut self, address: u32, block: &[u8; 32]) {
        let address = address & !31;
        if address & 0x0100_0000 == 0 {
            let at = address as usize & (VRAM - 32);
            self.data[at..at + 32].copy_from_slice(block);
            self.touch(at);
        } else {
            for (i, bytes) in block.as_chunks::<4>().0.iter().enumerate() {
                self.write32(address + i as u32 * 4, u32::from_le_bytes(*bytes));
            }
        }
    }

    pub fn read_block(&self, address: u32, block: &mut [u8; 32]) {
        for (i, bytes) in block.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *bytes = self.read(address & !31 | (i as u32 * 4), 4).to_le_bytes();
        }
    }

    /// Brings a copy up to date that was made at the time `since`.
    pub fn update(&self, copy: &mut [u8; VRAM], times: &mut [u32; PAGES], since: u32) {
        for (page, changed) in self.changes.iter().enumerate() {
            if *changed >= since {
                let bytes = page * PAGE..(page + 1) * PAGE;
                copy[bytes.clone()].copy_from_slice(&self.data[bytes]);
                times[page] = *changed;
            }
        }
    }
}

/// Many words of the 32-bit view, from one place on. They lie in every second word of memory.
pub fn read_words(data: &[u8; VRAM], address: u32, words: &mut [u32]) {
    let at = narrow(address & !3) & (VRAM - 4);
    let (start, side) = (at & !7, at >> 2 & 1);
    let pairs = data[start..].as_chunks::<8>().0;
    if pairs.len() < words.len() {
        // The view goes on at its beginning, or in its other half.
        for (at, word) in (address & !3..).step_by(4).zip(words) {
            *word = self::word(data, at);
        }
        return;
    }
    for (word, pair) in words.iter_mut().zip(pairs) {
        let pair = u64::from_le_bytes(*pair);
        *word = (pair >> (32 * side)) as u32;
    }
}

/// A word of the 32-bit view.
#[inline(always)]
pub fn word(data: &[u8; VRAM], address: u32) -> u32 {
    let at = narrow(address & !3) & (VRAM - 4);
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_the_same_as_word_by_word() {
        let mut vram = Vram::new();
        // In both halves, from odd words, across a page, and beyond the end of a half and of all.
        for address in [0, 0x1004, 0x7F8, 0x40_0010, 0x3F_FFF0, 0x7F_FFF8] {
            for (at, value) in (address..).step_by(4).zip(1..=50) {
                vram.write32(at, value * 0x0101_0301);
            }
            let mut read = [0; 50];
            read_words(&vram.data, address, &mut read);
            assert!(read
                .iter()
                .zip(1..)
                .all(|(read, i)| *read == i * 0x0101_0301));
        }
    }
}
