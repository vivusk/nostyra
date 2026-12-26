//! Main memory, what is decoded of it, and the small memory inside of the processor.

use crate::code::PREFIX_REACH;

/// Main memory of the first model.
pub const RAM: usize = 32 << 20;
pub const RAM_START: u32 = 0x0800_0000;
/// Instructions that fit into it.
pub const OPS: usize = RAM / 4;
/// Bytes that share a mark.
pub const PIECE: usize = 64;
pub const PIECES: usize = RAM / PIECE;
/// Bytes that share a number for their last change.
pub const PAGE: usize = 4096;
pub const PAGES: usize = RAM / PAGE;
/// Memory in the processor.
pub const SCRATCH: usize = 16 << 10;
pub const SCRATCH_START: u32 = 0x0001_0000;

/// Marks of a piece: there is decoded code of it, or somebody keeps a copy.
pub const CODE: u8 = 1;
pub const COPIED: u8 = 2;

/// A large array on the heap. Its pages cost nothing until they are used.
macro_rules! zeroed {
    ($kind:ty, $size:expr) => {
        match <Box<[$kind; $size]>>::try_from(vec![0; $size].into_boxed_slice()) {
            Ok(array) => array,
            Err(_) => unreachable!("the length is right"),
        }
    };
}
pub(crate) use zeroed;

/// Bits of an address that say which copy of memory is meant: with or without the cache, for
/// the kernel or for programs.
#[inline(always)]
pub const fn plain(address: u32) -> u32 {
    address & 0x3FFF_FFFF
}

/// Where a block of `size` bytes begins in main memory, if it is there as a whole.
#[inline(always)]
pub const fn in_ram(address: u32, size: usize) -> Option<usize> {
    let place = plain(address).wrapping_sub(RAM_START) as usize;
    if size <= RAM && place <= RAM - size {
        Some(place)
    } else {
        None
    }
}

pub struct MemoryBox {
    pub ram: Box<[u8; RAM]>,
    pub ops: Box<[u64; OPS]>,
    pub marks: Box<[u8; PIECES]>,
    pub changes: Box<[u32; PAGES]>,
    /// Goes up whenever a piece with a copy changes.
    pub time: u32,
}

impl MemoryBox {
    pub fn new() -> Self {
        Self {
            ram: zeroed!(u8, RAM),
            ops: zeroed!(u64, OPS),
            marks: zeroed!(u8, PIECES),
            changes: zeroed!(u32, PAGES),
            time: 1,
        }
    }

    pub fn parts(&mut self) -> Memory<'_> {
        Memory {
            ram: &mut self.ram,
            ops: &mut self.ops,
            marks: &mut self.marks,
            changes: &mut self.changes,
            time: &mut self.time,
        }
    }
}

/// The parts as references of their own: the main loop then knows that writing to memory
/// does not move any of them.
pub struct Memory<'a> {
    pub ram: &'a mut [u8; RAM],
    pub ops: &'a mut [u64; OPS],
    pub marks: &'a mut [u8; PIECES],
    changes: &'a mut [u32; PAGES],
    time: &'a mut u32,
}

impl Memory<'_> {
    pub fn again(&mut self) -> Memory<'_> {
        Memory {
            ram: self.ram,
            ops: self.ops,
            marks: self.marks,
            changes: self.changes,
            time: self.time,
        }
    }

    #[inline(always)]
    pub fn opcode(&self, at: usize) -> u32 {
        let place = at % OPS * 4;
        u32::from_le_bytes([
            self.ram[place],
            self.ram[place + 1],
            self.ram[place + 2],
            self.ram[place + 3],
        ])
    }

    /// Something was written to pieces with marks. True if decoded code has changed.
    #[inline(never)]
    pub fn touch(&mut self, place: usize, size: usize) -> bool {
        let mut has_changed = false;
        for piece in place / PIECE..=(place + size - 1) / PIECE {
            let mark = std::mem::take(&mut self.marks[piece]);
            if mark & COPIED != 0 {
                *self.time = self.time.wrapping_add(1);
                self.changes[piece * PIECE / PAGE] = *self.time;
            }
            if mark & CODE != 0 {
                has_changed |= self.forget_code(piece * PIECE);
            }
        }
        has_changed
    }

    /// The code of a piece is not what was decoded any more.
    fn forget_code(&mut self, place: usize) -> bool {
        let first = place / 4;
        // A prefix in this piece may be for an instruction that is a bit behind it.
        let last = (first + PIECE / 4 - 1 + PREFIX_REACH).min(OPS - 1);
        // The instruction before may have looked at the first one here.
        if self.ops[first.saturating_sub(1)..=last]
            .iter()
            .all(|&op| op == 0)
        {
            return false;
        }
        // All runs that reach this place begin on its page, or behind it. What is decoded on the one before
        // does not depend on it: its last instruction is decoded whenever it runs.
        let start = first / crate::code::PAGE * crate::code::PAGE;
        self.ops[start..=last].fill(0);
        true
    }

    /// Somebody keeps a copy of this block and wants to know when it changes.
    pub fn watch(&mut self, place: usize, size: usize) {
        let last = (place + size).min(RAM).div_ceil(PIECE);
        for mark in &mut self.marks[place / PIECE..last] {
            *mark |= COPIED;
        }
    }

    /// The time on [`Memory::now`]'s clock when a block changed for the last time.
    pub fn changed_at(&self, place: usize, size: usize) -> u32 {
        let last = ((place + size.max(1) - 1) / PAGE).min(PAGES - 1);
        let changes = self.changes[place / PAGE..=last].iter();
        changes.copied().max().unwrap_or(0)
    }

    pub fn now(&self) -> u32 {
        *self.time
    }

    /// Everything may have changed.
    pub fn forget_everything(&mut self) {
        *self.time += 1;
        self.changes.fill(*self.time);
        for piece in 0..PIECES {
            if std::mem::take(&mut self.marks[piece]) & CODE != 0 {
                self.ops[piece * PIECE / 4..][..PIECE / 4].fill(0);
            }
        }
    }

    /// Writes a block from outside of the processor.
    pub fn write(&mut self, place: usize, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        self.ram[place..place + data.len()].copy_from_slice(data);
        self.touch(place, data.len());
    }
}
