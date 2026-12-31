//! Writes the instructions of blocks; see the shared writer. This file has looks at addresses
//! and ways out of a block, `numbers` has what calculates with numbers.

use std::ops::{Deref, DerefMut};

use nostyra_jit_kit::x64;
use nostyra_jit_kit::x64::writer::Place::{At, Sum, Words};
use nostyra_jit_kit::x64::writer::{Alu, Shift, RAX, RCX, RDX, RSP};

use super::registers::{CODE_AT, MARKS, NAMES, TABLE_AT};
use super::stubs::Stubs;
use crate::code::PIECE;
use crate::jit::translate::names::{Cond, Hole, Reg, AT};
use crate::jit::translate::ENTRY_BITS;
use crate::memory::RAM;

pub struct Asm(x64::Asm);

impl Deref for Asm {
    type Target = x64::Asm;

    fn deref(&self) -> &x64::Asm {
        &self.0
    }
}

impl DerefMut for Asm {
    fn deref_mut(&mut self) -> &mut x64::Asm {
        &mut self.0
    }
}

impl Asm {
    pub fn new(base: usize) -> Self {
        Self(x64::Asm::new(base, &NAMES))
    }

    pub fn into_code(self) -> Vec<u8> {
        self.0.out.code
    }

    // ---- main memory ----

    /// The place in main memory of an address by its usual name goes into register 0. The
    /// branch is taken for all others, and if a bit of `mask` is set.
    pub fn reach(&mut self, address: Reg, mask: u32) -> Hole {
        const USUAL: u32 = 0x8C00_0000;
        self.fetch(false, RAX, address);
        self.out.alu_const(Alu::Xor, false, RAX, USUAL as i32);
        self.test_run(0, !(RAM as u32 - 1) | mask);
        self.b_if(Cond::Ne)
    }

    /// Whether there is code around the place in register 0. Uses register 1.
    pub fn if_marked(&mut self) -> Hole {
        self.out.mov(RDX, RAX);
        let by = PIECE.trailing_zeros();
        self.out.shift_const(Shift::Right, false, RDX, by);
        self.out.compare_byte(Sum(MARKS, RDX, 0), 0);
        self.b_if(Cond::Ne)
    }

    // ---- ways out ----

    /// Goes to the block at `AT`, if the table has it. Else it goes on behind this.
    pub fn find_block(&mut self) {
        self.and_const(0, AT, ENTRY_BITS, 1);
        self.out.mov_x(RDX, At(RSP, TABLE_AT));
        // Two bytes of code for each entry of eight.
        self.out.lea(true, RDX, Words(RDX, RAX));
        self.out.alu(Alu::Cmp, false, RCX, At(RDX, 0));
        let other = self.b_if(Cond::Ne);
        self.out.mov(RAX, At(RDX, 4));
        self.out.alu(Alu::Add, true, RAX, At(RSP, CODE_AT));
        self.out.jump_reg(RAX);
        self.fill_here(other);
    }

    /// Leaves with the program counter in `AT`.
    pub fn leave(&mut self, stubs: &Stubs, reason: u32) {
        self.set(0, reason);
        self.jump(stubs.leave);
    }

    pub fn execute(&mut self, stubs: &Stubs) {
        self.call(stubs.execute);
    }

    /// The table of another mode.
    pub fn move_table(&mut self, table: Reg, by: i64) {
        self.add_x_const(table, table, by, 0);
    }
}
