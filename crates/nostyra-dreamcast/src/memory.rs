//! Main memory, and what is decoded of it.

use crate::code::{Covered, PIECES};

pub const RAM: usize = 16 << 20;
/// Instructions that fit into it.
pub const OPS: usize = RAM / 2;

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

pub struct MemoryBox {
    pub ram: Box<[u8; RAM]>,
    pub ops: Box<[u64; OPS]>,
    pub marks: Box<[u8; PIECES]>,
    pub covered: Covered,
}

impl MemoryBox {
    pub fn new() -> Self {
        Self {
            ram: zeroed!(u8, RAM),
            ops: zeroed!(u64, OPS),
            marks: zeroed!(u8, PIECES),
            covered: Covered::default(),
        }
    }

    pub fn parts(&mut self) -> Memory<'_> {
        Memory {
            ram: &mut self.ram,
            ops: &mut self.ops,
            marks: &mut self.marks,
            covered: &mut self.covered,
        }
    }
}

/// The parts as references of their own: the main loop then knows that writing to memory
/// does not move any of them.
pub struct Memory<'a> {
    pub ram: &'a mut [u8; RAM],
    pub ops: &'a mut [u64; OPS],
    pub marks: &'a mut [u8; PIECES],
    pub covered: &'a mut Covered,
}

impl Memory<'_> {
    pub fn again(&mut self) -> Memory<'_> {
        Memory {
            ram: self.ram,
            ops: self.ops,
            marks: self.marks,
            covered: self.covered,
        }
    }

    pub fn read32(&self, address: u32) -> u32 {
        let at = address as usize & (RAM - 4);
        u32::from_le_bytes([
            self.ram[at],
            self.ram[at + 1],
            self.ram[at + 2],
            self.ram[at + 3],
        ])
    }

    /// Writes from outside of the processor. True if decoded code has changed.
    pub fn write32(&mut self, address: u32, value: u32) -> bool {
        self.write(address, &value.to_le_bytes())
    }

    /// Reads up to the end of memory, then from its beginning.
    pub fn read(&self, address: u32, into: &mut [u8]) {
        let mut at = address as usize % RAM;
        let mut into = into;
        while !into.is_empty() {
            let size = into.len().min(RAM - at);
            let (now, later) = into.split_at_mut(size);
            now.copy_from_slice(&self.ram[at..at + size]);
            (into, at) = (later, 0);
        }
    }

    pub fn write(&mut self, address: u32, data: &[u8]) -> bool {
        let mut at = address as usize % RAM;
        let mut data = data;
        let mut has_changed = false;
        while !data.is_empty() {
            let size = data.len().min(RAM - at);
            let (now, later) = data.split_at(size);
            self.ram[at..at + size].copy_from_slice(now);
            has_changed |= self.forget_range(at, size);
            (data, at) = (later, 0);
        }
        has_changed
    }
}
