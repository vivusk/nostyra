//! The RDRAM.
//!
//! The console is big-endian. Memory is kept in 32-bit words of the usual little-endian
//! order instead, which makes words quick everywhere, also in WebAssembly, which cannot swap
//! bytes. Byte `n` of the console is at `n ^ 3`, the 16 bits at `n` are at `n ^ 2`.

use std::ops::Range;

/// With the Expansion Pak.
pub const RAM: usize = 8 << 20;
/// Pages have marks for those who have to know when somebody touches them.
pub const PAGE: usize = 4096;
pub const PAGES: usize = RAM / PAGE;

pub mod mark {
    /// Somewhere on the page is decoded code.
    pub const CODE: u8 = 1;
    /// The drawing thread has a copy of the page with everything in it.
    pub const COPIED: u8 = 1 << 1;
    /// The copy is newer than the page in some part: something was drawn there.
    pub const AWAY: u8 = 1 << 2;
}

/// Takes some bytes apart at the borders of pages. Behind the end of RAM it begins anew.
pub fn pieces(at: usize, length: usize) -> impl Iterator<Item = Range<usize>> {
    let end = at + length.min(RAM);
    let mut next = at;
    std::iter::from_fn(move || {
        let from = next;
        next = end.min((from / PAGE + 1) * PAGE);
        let place = from % RAM;
        (from < end).then(|| place..place + next - from)
    })
}

pub struct Ram {
    pub bytes: Box<[u8; RAM]>,
    /// The ninth bits that only RDP and VI can see: two per 16 bits.
    pub hidden: Box<[u8; RAM / 2]>,
    /// See [`mark`].
    pub marks: Box<[u8; PAGES]>,
}

pub fn zeroed<const N: usize>() -> Box<[u8; N]> {
    match vec![0; N].into_boxed_slice().try_into() {
        Ok(bytes) => bytes,
        Err(_) => unreachable!("the length is N"),
    }
}

impl Ram {
    pub fn new() -> Self {
        Self {
            bytes: zeroed(),
            hidden: zeroed(),
            marks: zeroed(),
        }
    }

    #[inline(always)]
    pub fn marks_at(&self, at: u32) -> u8 {
        self.marks[at as usize / PAGE % PAGES]
    }

    #[inline(always)]
    pub fn read8(&self, at: u32) -> u8 {
        self.bytes[(at as usize & (RAM - 1)) ^ 3]
    }

    #[inline(always)]
    pub fn read16(&self, at: u32) -> u16 {
        let at = (at as usize & (RAM - 2)) ^ 2;
        u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    #[inline(always)]
    pub fn read32(&self, at: u32) -> u32 {
        let at = at as usize & (RAM - 4);
        let b = &self.bytes;
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }

    /// Four bytes from any address.
    pub fn read32_anywhere(&self, at: u32) -> u32 {
        if at & 3 == 0 {
            return self.read32(at);
        }
        u32::from_be_bytes(std::array::from_fn(|n| self.read8(at + n as u32)))
    }

    /// The hidden bits that go with a word that is not written by the pixel pipeline: copies
    /// of the lowest bit of each half.
    #[inline(always)]
    pub fn set_hidden(&mut self, at: u32, value: u32) {
        let at = (at as usize & (RAM - 4)) / 2;
        self.hidden[at] = (value >> 16 & 1) as u8 * 3;
        self.hidden[at + 1] = (value & 1) as u8 * 3;
    }

    #[inline(always)]
    pub fn read64(&self, at: u32) -> u64 {
        let at = at as usize & (RAM - 8);
        let b = &self.bytes;
        u64::from_le_bytes([
            b[at],
            b[at + 1],
            b[at + 2],
            b[at + 3],
            b[at + 4],
            b[at + 5],
            b[at + 6],
            b[at + 7],
        ])
        .rotate_left(32)
    }

    #[inline(always)]
    pub fn write8(&mut self, at: u32, value: u8) {
        self.bytes[(at as usize & (RAM - 1)) ^ 3] = value;
    }

    #[inline(always)]
    pub fn write16(&mut self, at: u32, value: u16) {
        let at = (at as usize & (RAM - 2)) ^ 2;
        self.bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    #[inline(always)]
    pub fn write32(&mut self, at: u32, value: u32) {
        let at = at as usize & (RAM - 4);
        self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[inline(always)]
    pub fn write64(&mut self, at: u32, value: u64) {
        let at = at as usize & (RAM - 8);
        self.bytes[at..at + 8].copy_from_slice(&value.rotate_left(32).to_le_bytes());
    }
}
