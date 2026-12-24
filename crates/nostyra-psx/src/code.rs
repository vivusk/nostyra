//! Decoded code, and the timing of the instruction cache.
//!
//! Programs run in blocks: from where a jump leads to, up to the next jump. Where a block
//! ends depends only on the opcodes, never on what happens to be decoded already, so that a
//! loaded state goes on exactly like the original.
//!
//! The cache itself only counts for timing. What runs is always what is in memory.

use crate::console::Console;
use crate::memory::{zeroed, Size, Word, RAM, ROM};
use crate::op::{decode, ends_block, is_jump, Op};

const RAM_OPS: usize = RAM / 4;
const OPS: usize = (RAM + ROM) / 4;

/// The longest block, without the slot of its jump.
const LONGEST: usize = 32;

const LINES: usize = 256;
/// Cache control: the instruction cache is on.
const CACHE_ON: u32 = 1 << 11;
/// A tag that no address fits.
const EMPTY: u32 = u32::MAX;

pub struct Code {
    ops: Box<[Op; OPS]>,
    /// How many instructions the block has that starts here. 0: not known yet.
    runs: Box<[u8; OPS]>,
    /// Which 64-byte pieces of RAM decoded instructions depend on.
    marks: Box<[bool; RAM / 64]>,
    /// The address of the first instruction that each line holds.
    pub tags: [u32; LINES],
    pub cache_control: u32,
}

/// Where the decoded form of the instruction at an address is.
#[inline(always)]
pub fn code_index(pc: u32) -> Option<usize> {
    let physical = pc & 0x1FFF_FFFF;
    if pc & 0x5F80_0003 == 0 && pc >> 29 != 1 {
        Some((physical as usize & (RAM - 1)) >> 2)
    } else if matches!(pc >> 29, 0 | 4 | 5) && physical >> 19 == 0x1FC0_0000 >> 19 && pc & 3 == 0 {
        Some(RAM_OPS + ((physical as usize & (ROM - 1)) >> 2))
    } else {
        None
    }
}

impl Code {
    pub fn new() -> Self {
        Self {
            ops: match vec![Op::UNDECODED; OPS].into_boxed_slice().try_into() {
                Ok(ops) => ops,
                Err(_) => unreachable!("the length is OPS"),
            },
            runs: zeroed(),
            marks: zeroed(),
            tags: [EMPTY; LINES],
            cache_control: 0,
        }
    }

    #[inline(always)]
    pub fn op(&self, at: usize) -> Op {
        self.ops[at]
    }

    #[inline(always)]
    pub fn run(&self, at: usize) -> u32 {
        self.runs[at].into()
    }

    /// Tells of a write to RAM.
    #[inline(always)]
    pub fn written(&mut self, at: usize) {
        if self.marks[(at & (RAM - 1)) >> 6] {
            self.forget(at >> 2, 1);
        }
    }

    /// Tells of a write to a longer piece of RAM.
    pub fn written_range(&mut self, start: usize, length: usize) {
        if length == 0 {
            return;
        }
        for piece in start >> 6..=(start + length - 1) >> 6 {
            if self.marks.get(piece) == Some(&true) {
                self.forget(piece << 4, 16);
            }
        }
    }

    /// Forgets instructions and all that depends on them.
    #[inline(never)]
    fn forget(&mut self, at: usize, count: usize) {
        let ops = at.saturating_sub(1)..(at + count + 1).min(RAM_OPS);
        if self.ops[ops.clone()].iter().all(|op| *op == Op::UNDECODED) {
            return;
        }
        self.runs[at.saturating_sub(LONGEST + 1)..ops.end].fill(0);
        self.ops[ops].fill(Op::UNDECODED);
    }

    pub fn forget_all(&mut self) {
        self.ops.fill(Op::UNDECODED);
        self.runs.fill(0);
        self.marks.fill(false);
    }

    /// Writes with the cache cut off from memory: that is how programs empty it.
    pub fn drop_line(&mut self, address: u32) {
        self.tags[address as usize >> 4 & (LINES - 1)] = EMPTY;
    }
}

impl Console {
    /// The opcode at an address in RAM or ROM.
    pub(crate) fn opcode_at(&self, pc: u32) -> u32 {
        if pc & 0x1F80_0000 == 0 {
            self.memory.word(pc)
        } else {
            Word::read(&self.memory.rom[..], pc as usize & (ROM - 4))
        }
    }

    /// Decodes the block at `start` and returns its length.
    #[inline(never)]
    pub(crate) fn decode_block(&mut self, start: u32, at: usize) -> u32 {
        let region_end = if at < RAM_OPS { RAM_OPS } else { OPS };
        let mut before = self.opcode_at(start.wrapping_sub(4));
        let mut opcode = self.opcode_at(start);
        let mut length = 0;
        let mut in_slot = false;
        loop {
            let behind = self.opcode_at(start.wrapping_add(4 * length as u32 + 4));
            let is_last = at + length + 1 == region_end;
            let has_bios = self.has_built_in_bios(at + length);
            self.code.ops[at + length] = decode(opcode, before, behind, has_bios, is_last);
            length += 1;
            let jumps = is_jump(opcode);
            if in_slot
                || ends_block(opcode)
                || !jumps && length >= LONGEST
                || at + length == region_end
            {
                break;
            }
            in_slot = jumps;
            before = opcode;
            opcode = behind;
        }
        if at < RAM_OPS {
            // The neighbours count, too.
            for piece in at.saturating_sub(1) >> 4..=(at + length).min(RAM_OPS - 1) >> 4 {
                self.code.marks[piece] = true;
            }
        }
        self.code.runs[at] = length as u8;
        length as u32
    }

    /// Lets the time pass that it takes to fetch the instructions of a block. `start` has to
    /// be an address of code.
    #[inline(always)]
    pub(crate) fn fetch(&mut self, start: u32, length: u32) {
        if start >> 29 == 5 || self.code.cache_control & CACHE_ON == 0 {
            // A word at a time, from RAM or from the narrow ROM.
            let wait = if start & 0x1F80_0000 == 0 { 4 } else { 24 };
            self.clock += u64::from(length) * wait;
            return;
        }
        let end = start.wrapping_add(length * 4);
        let mut address = start;
        while address < end {
            let line = address as usize >> 4 & (LINES - 1);
            let words = 4 - (address >> 2 & 3);
            // In the line, and not before the first word that it holds.
            if address.wrapping_sub(self.code.tags[line]) > address & 0xF {
                self.code.tags[line] = address;
                self.clock += if address & 0x1F80_0000 == 0 {
                    u64::from(words) + 3
                } else {
                    u64::from(words) * 24
                };
            }
            address = address.wrapping_add(words * 4);
        }
    }
}
