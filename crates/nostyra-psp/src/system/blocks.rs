//! Blocks of main memory.

use super::{errors, object, wait};
use crate::console::Console;

/// Where programs and their memory are.
pub const USER: std::ops::Range<u32> = 0x0880_0000..0x0A00_0000;
/// Memory that programs may borrow from the system.
pub const VOLATILE: [u32; 2] = [0x0840_0000, 0x0040_0000];

impl Console {
    /// Blocks in use: start and size.
    fn used(&self) -> Vec<[u32; 2]> {
        let objects = self.kernel.objects().iter();
        let mut used: Vec<_> = objects
            .filter(|object| object.kind == object::BLOCK)
            .map(|object| [object.values[0], object.values[1]])
            .collect();
        used.sort_unstable();
        used
    }

    /// Free memory between the blocks: from, and to.
    fn gaps(&self) -> Vec<[u32; 2]> {
        let mut at = USER.start;
        let mut gaps = Vec::new();
        for [start, size] in self.used().into_iter().chain([[USER.end, 0]]) {
            if start > at {
                gaps.push([at, start]);
            }
            at = at.max(start.saturating_add(size));
        }
        gaps
    }

    /// Blocks have so many bytes. There are none without any, which would share their place.
    fn whole(size: u32) -> Option<u32> {
        size.checked_next_multiple_of(256).filter(|&size| size > 0)
    }

    /// Gives a free block, at the lower or the upper end of memory.
    pub fn allocate(&mut self, size: u32, from_above: bool, align: u32) -> Option<u32> {
        let size = Self::whole(size)?;
        let align = align.max(256).checked_next_power_of_two()?;
        let fits = |&[from, to]: &[u32; 2]| {
            let start = if from_above {
                to.checked_sub(size)? & !(align - 1)
            } else {
                from.checked_next_multiple_of(align)?
            };
            (start >= from && start.checked_add(size)? <= to).then_some(start)
        };
        let gaps = self.gaps();
        let start = if from_above {
            gaps.iter().rev().find_map(fits)
        } else {
            gaps.iter().find_map(fits)
        }?;
        self.kernel
            .add(object::BLOCK, [0; 32], [start, size, 0, 0, 0, 0])?;
        Some(start)
    }

    /// A block at an address that the program chooses.
    pub fn allocate_at(&mut self, start: u32, size: u32) -> Option<u32> {
        let size = Self::whole(size)?;
        let end = start.checked_add(size)?;
        self.gaps()
            .iter()
            .find(|[from, to]| *from <= start && end <= *to)?;
        self.kernel
            .add(object::BLOCK, [0; 32], [start, size, 0, 0, 0, 0])?;
        Some(start)
    }

    pub fn block_at(&self, start: u32) -> Option<u32> {
        let mut objects = self.kernel.objects().iter();
        objects
            .find(|object| object.kind == object::BLOCK && object.values[0] == start)
            .map(|object| object.uid)
    }

    pub fn free(&mut self, start: u32) {
        if let Some(uid) = self.block_at(start) {
            self.kernel.remove(object::BLOCK, uid);
        }
    }
}

pub fn allocate(c: &mut Console) -> u32 {
    let [how, size, address] = [2, 3, 4].map(|i| c.a(i));
    let start = match how {
        0 => c.allocate(size, false, 256),
        1 => c.allocate(size, true, 256),
        2 => c.allocate_at(address & !255, size),
        3 => c.allocate(size, false, address),
        _ => c.allocate(size, true, address),
    };
    start
        .and_then(|start| c.block_at(start))
        .unwrap_or(errors::ILLEGAL_SIZE)
}

pub fn free(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.kernel
        .remove(object::BLOCK, uid)
        .map_or(errors::NO_CHUNK, |_| 0)
}

pub fn address(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.kernel
        .object(object::BLOCK, uid)
        .map_or(0, |block| block.values[0])
}

pub fn largest(c: &mut Console) -> u32 {
    let gaps = c.gaps().into_iter();
    gaps.map(|[from, to]| to - from).max().unwrap_or(0) & !255
}

pub fn total(c: &mut Console) -> u32 {
    c.gaps().into_iter().map(|[from, to]| to - from).sum()
}

impl Console {
    /// The memory that only one can have, if nobody has it. Its address and size are written
    /// for the program.
    pub fn take_volatile(&mut self, to: u32, size: u32) -> bool {
        if self.kernel.has_volatile {
            return false;
        }
        self.kernel.has_volatile = true;
        if to != 0 {
            self.write_word(to, VOLATILE[0]);
        }
        if size != 0 {
            self.write_word(size, VOLATILE[1]);
        }
        true
    }
}

pub fn lock_volatile(c: &mut Console) -> u32 {
    let [mode, to, size] = [0, 1, 2].map(|i| c.a(i));
    if mode != 0 {
        errors::ILLEGAL_MODE_VALUE
    } else if c.take_volatile(to, size) {
        0
    } else {
        c.sleep_for(wait::VOLATILE, 0, [to, size, 0, 0], 0)
    }
}

pub fn try_volatile(c: &mut Console) -> u32 {
    if c.a(0) != 0 {
        errors::ILLEGAL_MODE_VALUE
    } else if c.take_volatile(c.a(1), c.a(2)) {
        0
    } else {
        errors::VOLATILE_IN_USE
    }
}

pub fn unlock_volatile(c: &mut Console) -> u32 {
    if c.a(0) != 0 {
        return errors::ILLEGAL_MODE_VALUE;
    }
    if !std::mem::take(&mut c.kernel.has_volatile) {
        return errors::SEMAPHORE_OVERFLOW;
    }
    c.serve(wait::VOLATILE, 0);
    0
}
