//! What calculates with numbers of 32 bits, and moves them.

use nostyra_jit_kit::x64::packed::{EQUAL, NOT_LESS};
use nostyra_jit_kit::x64::writer::{Alu, Hard, Place, Test, RAX, RBP, RDX};

use super::asm::Asm;
use super::registers::{number_at, x, FIRST_FAR};
use super::stubs::{Stubs, ABSOLUTE, MINUS_ZEROS, ROUNDING_TO_NEAREST, TOO_LARGE};
use crate::cpu::Cpu;
use crate::jit::translate::names::{fr, Hole, Reg, V0};
use crate::op::kind as k;
use std::mem::offset_of;

/// For values on their way. Registers 2 and 3 are only for `inner_product` and the stubs.
const SPARE: Hard = 1;
const ROUNDING: Place = Place::At(RBP, offset_of!(Cpu, rounding) as i32);

macro_rules! calculations {
    ($($name:ident $as:ident)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, m: Reg) {
            let (to, first) = (self.x_goal(d), self.x_hard(n));
            self.out.$as(to, first, x(m));
            self.x_finish(d, to);
        })*
    };
}

impl Asm {
    // ---- names ----

    /// The number in a register: its own, or the spare one.
    fn x_hard(&mut self, n: Reg) -> Hard {
        match x(n) {
            Place::Reg(hard) => hard,
            place => {
                self.out.movss_load(SPARE, place);
                SPARE
            }
        }
    }

    fn x_goal(&self, d: Reg) -> Hard {
        match x(d) {
            Place::Reg(hard) => hard,
            _ => SPARE,
        }
    }

    fn x_finish(&mut self, d: Reg, from: Hard) {
        match x(d) {
            Place::Reg(to) if to == from => {}
            Place::Reg(to) => self.out.movaps(to, from),
            to => self.out.movss_store(to, from),
        }
    }

    // ---- moves ----

    pub fn fmov_s(&mut self, d: Reg, n: Reg) {
        match (x(d), x(n)) {
            (Place::Reg(to), Place::Reg(from)) => self.out.movaps(to, from),
            (Place::Reg(to), from) => self.out.movss_load(to, from),
            _ => {
                let from = self.x_hard(n);
                self.x_finish(d, from);
            }
        }
    }

    pub fn fmov_w_s(&mut self, d: Reg, n: Reg) {
        let to = self.goal(d);
        match x(n) {
            Place::Reg(from) => self.out.lowest(false, to, from),
            from => self.out.mov(to, from),
        }
        self.finish(d, to);
    }

    pub fn set_s(&mut self, d: Reg, bits: u32) {
        let to = self.x_goal(d);
        if bits == 0 {
            self.out.xorps(to, to, to);
        } else {
            self.out.set(RDX, bits);
            self.out.movd(to, RDX);
        }
        self.x_finish(d, to);
    }

    pub fn ldr_s(&mut self, t: Reg, n: Reg, at: usize) {
        let (from, to) = (self.near(n, at), self.x_goal(t));
        self.out.movss_load(to, from);
        self.x_finish(t, to);
    }

    pub fn str_s(&mut self, t: Reg, n: Reg, at: usize) {
        let (to, from) = (self.near(n, at), self.x_hard(t));
        self.out.movss_store(to, from);
    }

    pub fn ldr_s_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let (from, to) = (self.sum(n, m), self.x_goal(t));
        self.out.movss_load(to, from);
        self.x_finish(t, to);
    }

    pub fn str_s_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let (to, from) = (self.sum(n, m), self.x_hard(t));
        self.out.movss_store(to, from);
    }

    /// Two registers for numbers at once.
    pub fn ldr_pair_at(&mut self, t: Reg, u: Reg, n: Reg, m: Reg) {
        self.ldr_s_at(t, n, m);
        let to = self.x_goal(u);
        if let Place::Sum(base, index, at) = self.sum(n, m) {
            self.out.movss_load(to, Place::Sum(base, index, at + 4));
        }
        self.x_finish(u, to);
    }

    pub fn str_pair_at(&mut self, t: Reg, u: Reg, n: Reg, m: Reg) {
        self.str_s_at(t, n, m);
        let from = self.x_hard(u);
        if let Place::Sum(base, index, at) = self.sum(n, m) {
            self.out.movss_store(Place::Sum(base, index, at + 4), from);
        }
    }

    // ---- calculations ----

    calculations! { fadd_s addss fsub_s subss fmul_s mulss fdiv_s divss }

    pub fn fsqrt_s(&mut self, d: Reg, n: Reg) {
        let (to, from) = (self.x_goal(d), self.x_hard(n));
        self.out.sqrtss(to, from, from);
        self.x_finish(d, to);
    }

    /// `d = n * m + a`, into a register that is none of these.
    pub fn fmadd_s(&mut self, d: Reg, n: Reg, m: Reg, a: Reg) {
        self.fmov_s(d, a);
        let (to, first) = (self.x_goal(d), self.x_hard(n));
        self.out.fmadd231ss(to, first, x(m));
    }

    pub fn fabs_s(&mut self, d: Reg, n: Reg) {
        let (to, from) = (self.x_goal(d), self.x_hard(n));
        self.out.andps(to, from, ABSOLUTE);
        self.x_finish(d, to);
    }

    pub fn fneg_s(&mut self, d: Reg, n: Reg) {
        let (to, from) = (self.x_goal(d), self.x_hard(n));
        self.out.xorps(to, from, MINUS_ZEROS);
        self.x_finish(d, to);
    }

    /// Numbers to integers in `d`: the largest one for all that are larger.
    pub fn fcvtzs_w(&mut self, d: Reg, n: Reg) {
        let from = self.x_hard(n);
        let to = self.goal(d);
        self.out.cvttss2si(to, from);
        // The processor gives the lowest one for them.
        self.out.cmpss(SPARE, from, TOO_LARGE, NOT_LESS);
        self.out.lowest(false, RAX, SPARE);
        self.out.alu(Alu::Xor, false, to, RAX);
        self.finish(d, to);
    }

    pub fn scvtf_w(&mut self, d: Reg, n: Reg) {
        let (to, from) = (self.x_goal(d), self.hard(n));
        self.out.cvtsi2ss(to, to, from);
        self.x_finish(d, to);
    }

    /// Whether a result of zero may be a wrong one: if the processor does not cut, some of
    /// those that are nearly denormals are none.
    pub fn may_lose(&self, kind: u8, cuts: bool) -> bool {
        !cuts && matches!(kind, k::Fmul | k::Fdiv | k::Fmac)
    }

    // ---- comparisons ----

    /// Whether this is not a number.
    pub fn if_rare(&mut self, n: Reg) -> Hole {
        let n = self.x_hard(n);
        self.out.ucomiss(n, n);
        Hole(self.out.jump_if(Test::Unordered))
    }

    pub fn if_zero(&mut self, n: Reg) -> Hole {
        debug_assert!(x(n) != Place::Reg(SPARE));
        self.out.xorps(SPARE, SPARE, SPARE);
        self.out.ucomiss(SPARE, x(n));
        Hole(self.out.jump_if(Test::Equal))
    }

    pub fn fcset_eq(&mut self, d: Reg, n: Reg, m: Reg) {
        let first = self.x_hard(n);
        self.out.cmpss(SPARE, first, x(m), EQUAL);
        let to = self.goal(d);
        self.out.lowest(false, to, SPARE);
        self.out.alu_const(Alu::And, false, to, 1);
        self.finish(d, to);
    }

    pub fn fcset_gt(&mut self, d: Reg, n: Reg, m: Reg) {
        let first = self.x_hard(n);
        self.out.ucomiss(first, x(m));
        let to = self.goal(d);
        self.out.set_if(Test::Above, to);
        self.finish(d, to);
    }

    // ---- vectors ----

    /// Puts vector `n` of the program together; `spare` is used.
    fn gather(&mut self, to: Hard, n: usize, spare: Hard) {
        if n * 4 >= FIRST_FAR {
            return self.out.movups(to, number_at(n * 4));
        }
        let [a, b, c, d] = std::array::from_fn(|i| fr(n * 4 + i) - fr(0) + 4);
        self.out.punpckldq(to, a, b);
        self.out.punpckldq(spare, c, d);
        self.out.movlhps(to, to, spare);
    }

    fn scatter(&mut self, n: usize, from: Hard) {
        if n * 4 >= FIRST_FAR {
            return self.out.movups_store(number_at(n * 4), from);
        }
        for i in 0..4 {
            let to = fr(n * 4 + i) - fr(0) + 4;
            self.out.permilps(to, from, i as u32 * 0x55);
        }
    }

    /// FTRV for vector `n`. The branch is taken, and nothing has changed, if the result is not
    /// one of numbers. This and the next one round to the nearest number, whatever the mode is.
    pub fn transform(&mut self, stubs: &Stubs, n: usize) -> Hole {
        self.call(stubs.transforms[n]);
        self.cbnz(1)
    }

    /// The shared code for it: see `fpu::transform`. Products and sums are rounded one by
    /// one, and denormals count until the end. Register 1 is 0 if all are numbers.
    pub fn transform_apart(&mut self, n: usize) {
        self.gather(1, n, 2);
        self.out.addps(1, 1, MINUS_ZEROS);
        self.out.load_rounding(ROUNDING_TO_NEAREST);
        self.out.xorps(0, 0, 0);
        for i in 0..4 {
            self.out.permilps(3, 1, i as u32 * 0x55);
            self.out.mulps(3, 3, number_at(16 + i * 4));
            self.out.addps(0, 0, 3);
        }
        self.out.load_rounding(ROUNDING);
        self.out.addps(0, 0, MINUS_ZEROS);
        self.out.cmpps(1, 0, 0, EQUAL);
        self.out.movmskps(RDX, 1);
        self.out.alu_const(Alu::Sub, false, RDX, 15);
        let other = self.out.jump_if(Test::NotEqual);
        self.scatter(n, 0);
        self.out.land(other);
        self.out.ret();
    }

    /// FIPR, with the result in `V0`. The branch is the same.
    pub fn inner_product(&mut self, n: usize, m: usize) -> Hole {
        for (to, from) in [(0, n), (1, m)] {
            self.gather(to, from, 2);
            self.out.addps(to, to, MINUS_ZEROS);
        }
        self.out.load_rounding(ROUNDING_TO_NEAREST);
        self.out.mulps(0, 0, 1);
        self.out.movshdup(1, 0);
        self.out.addps(0, 0, 1);
        self.out.movhlps(1, 0, 0);
        self.out.addss(0, 0, 1);
        self.out.load_rounding(ROUNDING);
        self.out.addss(0, 0, MINUS_ZEROS);
        self.if_rare(V0)
    }

    /// FRCHG, but for FPSCR.
    pub fn swap_banks(&mut self, stubs: &Stubs) {
        self.call(stubs.swap_banks);
    }

    pub fn swap_banks_apart(&mut self) {
        for n in 0..4 {
            self.gather(0, n, 2);
            self.out.movups(1, number_at(16 + n * 4));
            self.out.movups_store(number_at(16 + n * 4), 0);
            self.scatter(n, 1);
        }
        self.out.ret();
    }

    /// The program's registers that are in the processor's go to memory, or come from there.
    pub fn save_numbers(&mut self) {
        for i in 0..FIRST_FAR {
            self.out.movss_store(number_at(i), i as Hard + 4);
        }
    }

    pub fn load_numbers(&mut self) {
        for i in 0..FIRST_FAR {
            self.out.movss_load(i as Hard + 4, number_at(i));
        }
        self.out.load_rounding(ROUNDING);
    }
}
