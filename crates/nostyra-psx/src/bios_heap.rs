//! The two heaps of the built-in BIOS. A block starts with a word that holds its size, and
//! in bit 0 whether it is free.

use crate::bios::place;
use crate::console::Console;
use crate::memory::RAM;

const FREE: u32 = 1;
const END: u32 = 0xFFFF_FFFE;

impl Console {
    /// `heap` is where its first and last address are kept.
    pub(crate) fn start_heap(&mut self, heap: u32, start: u32, size: u32) {
        let start = start.wrapping_add(3) & !3;
        let size = size.min(RAM as u32) & !3;
        let end = start.wrapping_add(size.saturating_sub(4));
        self.poke32(heap, start);
        self.poke32(heap + 4, end);
        if size >= 12 {
            self.poke32(start, (size - 8) | FREE);
            self.poke32(end, END);
        }
    }

    pub(crate) fn heap_call(&mut self, heap: u32, size: u32) {
        let block = self.allocate(heap, size);
        self.give(block);
    }

    /// Takes the first free block that is large enough. 0: there is none.
    pub(crate) fn allocate(&mut self, heap: u32, size: u32) -> u32 {
        if size > RAM as u32 {
            return 0;
        }
        let size = ((size + 3) & !3).max(4);
        let (mut block, end) = (self.peek32(heap), self.peek32(heap + 4));
        // A damaged one could reach over the end of all addresses.
        if end > u32::MAX - 8 || end.wrapping_sub(block) > RAM as u32 {
            return 0;
        }
        while block < end {
            self.clock += 10;
            let header = self.peek32(block);
            let mut length = header & !3;
            if length > end - block {
                return 0;
            }
            if header & FREE != 0 {
                // Free neighbours become one block.
                loop {
                    self.clock += 10;
                    let behind = block + 4 + length;
                    let next = self.peek32(behind);
                    if behind >= end || next & FREE == 0 || next & !3 > end - behind {
                        break;
                    }
                    length += 4 + (next & !3);
                }
                if length >= size {
                    let rest = length - size;
                    if rest >= 8 {
                        self.poke32(block, size);
                        self.poke32(block + 4 + size, (rest - 4) | FREE);
                    } else {
                        self.poke32(block, length);
                    }
                    return block + 4;
                }
                self.poke32(block, length | FREE);
            }
            block += 4 + length;
        }
        0
    }

    pub(crate) fn release(&mut self, block: u32) {
        let header = block.wrapping_sub(4);
        self.poke32(header, self.peek32(header) | FREE);
    }

    pub(crate) fn reallocate(&mut self) {
        let (old, size) = (self.arg(0), self.arg(1));
        if old != 0 && size == 0 {
            return self.release(old);
        }
        let new = self.allocate(place::USER_HEAP, size);
        if old != 0 && new != 0 {
            for i in 0..size {
                self.poke8(new.wrapping_add(i), self.peek8(old.wrapping_add(i)));
            }
            self.clock += u64::from(size) * 4;
            self.release(old);
        }
        self.give(new);
    }
}
