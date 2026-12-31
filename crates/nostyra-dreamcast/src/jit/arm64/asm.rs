//! Writes the instructions of blocks; see the shared writer. This file has what only this
//! core needs: looks at addresses, ways out of a block, and numbers.

use std::mem::offset_of;
use std::ops::{Deref, DerefMut};

use nostyra_jit_kit::arm64;

use super::stubs::Stubs;
use crate::code::PIECE;
use crate::cpu::Cpu;
use crate::jit::translate::names::{
    fr, Cond, Hole, Reg, AT, BASE, CODE, CPU, MARKS, TABLE, V0, VALUE, ZR,
};
use crate::jit::translate::ENTRY_BITS;
use crate::memory::RAM;
use crate::op::kind as k;

pub struct Asm(arm64::Asm);

impl Deref for Asm {
    type Target = arm64::Asm;

    fn deref(&self) -> &arm64::Asm {
        &self.0
    }
}

impl DerefMut for Asm {
    fn deref_mut(&mut self) -> &mut arm64::Asm {
        &mut self.0
    }
}

impl Asm {
    pub fn new(base: usize) -> Self {
        Self(arm64::Asm::new(base))
    }

    pub fn into_code(self) -> Vec<u32> {
        self.0.code
    }

    // ---- main memory ----

    /// The place in main memory of an address by its usual name goes into register 0. The
    /// branch is taken for all others, and if a bit of `mask` is set.
    pub fn reach(&mut self, address: Reg, mask: u32) -> Hole {
        self.eor(0, address, BASE);
        self.test_run(0, !(RAM as u32 - 1) | mask);
        self.b_if(Cond::Ne)
    }

    /// Whether there is code around the place in register 0. Uses register 1.
    pub fn if_marked(&mut self) -> Hole {
        self.lsr_const(1, 0, PIECE.trailing_zeros());
        self.ldrb_at(1, MARKS, 1);
        self.cbnz(1)
    }

    /// Two registers for numbers at once. Register 1 is used.
    pub fn ldr_pair_at(&mut self, t: Reg, u: Reg, n: Reg, m: Reg) {
        self.add_x(1, n, m);
        self.ldp_s(t, u, 1, 0);
    }

    pub fn str_pair_at(&mut self, t: Reg, u: Reg, n: Reg, m: Reg) {
        self.add_x(1, n, m);
        self.stp_s(t, u, 1, 0);
    }

    // ---- ways out ----

    /// Goes to the block at `AT`, if the table has it. Else it goes on behind this.
    pub fn find_block(&mut self) {
        self.and_const(0, AT, ENTRY_BITS, 1);
        // Two bytes of code for each entry of eight.
        self.add_x_shifted(1, TABLE, 0, 2);
        self.ldp(1, 0, 1, 0);
        self.cmp(1, AT);
        let other = self.b_if(Cond::Ne);
        self.add_x(0, CODE, 0);
        self.br(0);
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

    // ---- numbers of 32 bits ----

    /// Whether a result of zero may be a wrong one: if the processor does not cut, some of
    /// those that are nearly denormals are none.
    pub fn may_lose(&self, kind: u8, cuts: bool) -> bool {
        !cuts && matches!(kind, k::Fmul | k::Fdiv | k::Fmac)
    }

    pub fn if_zero(&mut self, n: Reg) -> Hole {
        self.put(0x1E20_2008 | n << 5);
        self.b_if(Cond::Eq)
    }

    /// Whether this is not a number.
    pub fn if_rare(&mut self, n: Reg) -> Hole {
        self.fcmp_s(0, n, n);
        // "Unordered" has no name among the conditions.
        self.put(0x5400_0000 | 6);
        Hole(self.here() - 1)
    }

    /// FTRV for vector `n`. The branch is taken, and nothing has changed, if the result is not
    /// one of numbers. This and the next one round to the nearest number, whatever the mode is.
    pub fn transform(&mut self, stubs: &Stubs, n: usize) -> Hole {
        self.call(stubs.transforms[n]);
        self.cbz(1)
    }

    /// FIPR, with the result in `V0`. The branch is the same.
    pub fn inner_product(&mut self, n: usize, m: usize) -> Hole {
        const NOTHING: Reg = 7;
        self.minus_zeros(NOTHING);
        for (to, from) in [(8, n), (9, m)] {
            self.fmov_s(to, fr(from * 4));
            for i in 1..4 {
                self.ins_s(to, i as u32, fr(from * 4 + i));
            }
            self.fadd(to, to, NOTHING);
        }
        self.write_rounding(ZR);
        self.fmul(8, 8, 9);
        self.faddp(8, 8, 8);
        self.faddp_s(8, 8);
        self.ldr(VALUE, CPU, offset_of!(Cpu, rounding));
        self.write_rounding(VALUE);
        self.fadd_s(V0, 8, NOTHING);
        self.if_rare(V0)
    }

    /// FRCHG, but for FPSCR.
    pub fn swap_banks(&mut self, stubs: &Stubs) {
        self.call(stubs.swap_banks);
    }

    pub fn fmadd_s(&mut self, d: Reg, n: Reg, m: Reg, a: Reg) {
        self.put(0x1F00_0000 | m << 16 | a << 10 | n << 5 | d);
    }

    /// Numbers to integers in `d`, and integers to numbers.
    pub fn fcvtzs_w(&mut self, d: Reg, n: Reg) {
        self.put(0x1E38_0000 | n << 5 | d);
    }

    pub fn scvtf_w(&mut self, d: Reg, n: Reg) {
        self.put(0x1E22_0000 | n << 5 | d);
    }

    pub fn set_s(&mut self, d: Reg, bits: u32) {
        if bits == 0 {
            return self.fmov_s_w(d, ZR);
        }
        self.set(1, bits);
        self.fmov_s_w(d, 1);
    }

    pub fn fcset_eq(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fcmp(n, m);
        self.cset(d, Cond::Eq);
    }

    pub fn fcset_gt(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fcmp(n, m);
        self.cset(d, Cond::Gt);
    }
}

const _: () = assert!(V0 == 0);
