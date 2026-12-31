//! What becomes of the console's instructions, for every machine. The instructions of the
//! machine that runs the core come from `machine::asm`, which has the same functions on all
//! of them; what they do is what ARM64 does with the instruction of that name.
//!
//! All registers of the program have a place in the machine's registers that never changes,
//! so blocks lead from one to the next without loading or storing any. Whatever is rare is
//! left to the interpreter, one instruction at a time: `execute`.

mod access;
mod block;
mod floating;
mod integer;
pub mod names;

use crate::cpu::fpscr;

pub use access::other_place;
pub use block::{Source, Translator};

/// The bits of FPSCR that say what instructions mean: they are known when a block is
/// translated.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mode(u8);

pub const MODES: usize = 8;

impl Mode {
    const DOUBLE: u8 = 1;
    const PAIRS: u8 = 2;
    const TO_ZERO: u8 = 4;

    pub fn of(fpscr: u32) -> Self {
        let bit = |bit: u32, value: u8| if fpscr & bit != 0 { value } else { 0 };
        Self(
            bit(fpscr::DOUBLE, Self::DOUBLE)
                | bit(fpscr::PAIRS, Self::PAIRS)
                | bit(fpscr::TO_ZERO, Self::TO_ZERO),
        )
    }

    pub fn number(self) -> usize {
        usize::from(self.0)
    }

    fn has_pairs(self) -> bool {
        self.0 & Self::PAIRS != 0
    }

    fn is_double(self) -> bool {
        self.0 & Self::DOUBLE != 0
    }

    fn cuts(self) -> bool {
        self.0 & Self::TO_ZERO != 0
    }

    fn other_pairs(self) -> Self {
        Self(self.0 ^ Self::PAIRS)
    }
}

/// A block: its address with the upper bits, and what its instructions mean.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Key(u64);

impl Key {
    pub fn new(pc: u32, mode: Mode) -> Self {
        Self(u64::from(pc) | u64::from(mode.0) << 32)
    }

    pub fn pc(self) -> u32 {
        self.0 as u32
    }

    pub fn mode(self) -> Mode {
        Mode((self.0 >> 32) as u8)
    }
}

/// Entries of the table for each mode.
pub const ENTRIES: usize = 1 << 14;

/// The entry of the table for a block.
pub fn entry(key: Key) -> usize {
    key.mode().number() * ENTRIES + key.pc() as usize / 2 % ENTRIES
}
/// The bits of an address that choose the entry: 8 bytes for each 2.
pub const ENTRY_BITS: u32 = (ENTRIES as u32 - 1) * 2;
/// An entry: a block's address, and where its code is. No block has an odd one. A program may
/// jump there all the same: what is at place 0 leaves.
pub type Entry = [u32; 2];
pub const NO_ENTRY: Entry = [1, 0];
/// The bytes of the table for one mode.
pub const PART: usize = ENTRIES * size_of::<Entry>();

/// Why translated code came back. What a call of `execute` gives says the same, or 0.
pub const LOOK: u32 = 1;
/// The program is where nobody may look at events.
pub const GO_ON: u32 = 2;
/// The next instruction is one for the interpreter.
pub const INTERPRET: u32 = 3;

/// What `execute` has to know besides the address: the instruction, the time of the block
/// up to its end, and whether it is in the slot of the jump at the address.
pub fn order(op: crate::op::Op, spent: u32, in_slot: bool) -> u64 {
    (op.0 & 0x0FFF_FFFF) | u64::from(spent) << 32 | u64::from(in_slot) << 63
}
