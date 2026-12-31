//! The instructions that calculate with integers and compare them; see `asm`.

use super::asm::{Asm, Real, SPARE};
use super::writer::{Alu, Place, Shift, Test, RAX, RDX};
use crate::names::{Cond, Reg, ZR};

macro_rules! calculations {
    ($($name:ident $what:ident $wide:literal)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, m: Reg) {
            self.calculate(Alu::$what, $wide, d, n, m);
        })*
    };
}
macro_rules! shifts {
    ($($name:ident $constant:ident $how:ident $wide:literal)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, m: Reg) {
            if n == ZR || m == ZR {
                return self.$constant(d, n, 0);
            }
            let to = self.goal(d);
            let by = self.hard(m);
            let from = self.place(n);
            self.out.shift_by(Shift::$how, $wide, to, from, by);
            self.finish(d, to);
        }
        pub fn $constant(&mut self, d: Reg, n: Reg, by: u32) {
            let to = self.goal(d);
            self.bring($wide, to, n);
            if by != 0 {
                self.out.shift_const(Shift::$how, $wide, to, by);
            }
            self.finish(d, to);
        })*
    };
}

impl Asm {
    // ---- calculations ----

    fn calculate(&mut self, what: Alu, wide: bool, d: Reg, n: Reg, m: Reg) {
        let swap = what != Alu::Sub && (d == m || n == ZR);
        let (n, m) = if swap { (m, n) } else { (n, m) };
        if m == ZR {
            return match (what, wide) {
                (Alu::And, _) => self.set(d, 0),
                (_, false) => self.mov(d, n),
                _ => self.mov_x(d, n),
            };
        }
        let with = if wide && matches!(self.real(m), Real::Word(..)) {
            // Behind the word is something else.
            debug_assert!(self.goal(d) != SPARE);
            self.fetch(true, SPARE, m);
            SPARE.into()
        } else {
            self.place(m)
        };
        let to = match self.goal(d) {
            to if with == Place::Reg(to) && d != n => SPARE,
            to => to,
        };
        self.bring(wide, to, n);
        self.out.alu(what, wide, to, with);
        self.finish(d, to);
    }

    calculations! {
        add Add false sub Sub false and And false orr Or false eor Xor false
        add_x Add true sub_x Sub true and_x And true orr_x Or true eor_x Xor true
    }
    shifts! {
        lsl lsl_const Left false lsr lsr_const Right false asr asr_const RightSigned false
        lsl_x lsl_x_const Left true lsr_x lsr_x_const Right true
        asr_x asr_x_const RightSigned true
    }

    /// `d = !m`: only with zero as the first operand.
    fn not(&mut self, wide: bool, d: Reg, n: Reg, m: Reg) {
        debug_assert!(n == ZR);
        let to = self.goal(d);
        self.bring(wide, to, m);
        self.out.not(wide, to);
        self.finish(d, to);
    }

    pub fn orn(&mut self, d: Reg, n: Reg, m: Reg) {
        self.not(false, d, n, m);
    }

    pub fn orn_x(&mut self, d: Reg, n: Reg, m: Reg) {
        self.not(true, d, n, m);
    }

    fn with_const(&mut self, what: Alu, wide: bool, d: Reg, n: Reg, value: i32) {
        let to = self.goal(d);
        if value == 0 {
            self.fetch(wide, to, n);
        } else {
            self.bring(wide, to, n);
            self.out.alu_const(what, wide, to, value);
        }
        self.finish(d, to);
    }

    pub fn add_const(&mut self, d: Reg, n: Reg, value: u32, _: Reg) {
        match (self.real(d), self.real(n)) {
            (Real::Hard(to), Real::Hard(from)) if value != 0 => {
                self.out.lea(false, to, Place::At(from, value as i32));
            }
            _ => self.with_const(Alu::Add, false, d, n, value as i32),
        }
    }

    pub fn add_x_const(&mut self, d: Reg, n: Reg, value: i64, _: Reg) {
        self.with_const(Alu::Add, true, d, n, value as i32);
    }

    pub fn and_const(&mut self, d: Reg, n: Reg, value: u32, _: Reg) {
        match value {
            0 => self.set(d, 0),
            0xFFFF if n != ZR => self.uxth(d, n),
            _ => self.with_const(Alu::And, false, d, n, value as i32),
        }
    }

    pub fn orr_x_const(&mut self, d: Reg, n: Reg, value: u64, _: Reg) {
        self.with_const(Alu::Or, true, d, n, value as i32);
    }

    pub fn eor_x_const(&mut self, d: Reg, n: Reg, value: u64, _: Reg) {
        self.with_const(Alu::Xor, true, d, n, value as i32);
    }

    pub fn orr_run(&mut self, d: Reg, n: Reg, value: u32) {
        self.with_const(Alu::Or, false, d, n, value as i32);
    }

    /// `d = n | m << by` on 64 bits.
    pub fn orr_x_shifted(&mut self, d: Reg, n: Reg, m: Reg, by: u32) {
        self.fetch(true, SPARE, m);
        self.out.shift_const(Shift::Left, true, SPARE, by);
        if n != ZR {
            let with = self.place(n);
            self.out.alu(Alu::Or, true, SPARE, with);
        }
        self.finish(d, SPARE);
    }

    pub fn ubfx(&mut self, d: Reg, n: Reg, from: u32, width: u32) {
        self.lsr_const(d, n, from);
        self.and_const(d, d, (1 << width) - 1, ZR);
    }

    pub fn ubfiz(&mut self, d: Reg, n: Reg, to: u32, width: u32) {
        self.lsl_const(d, n, to);
        self.and_const(d, d, ((1 << width) - 1) << to, ZR);
    }

    /// The lowest `width` bits of `n` go into `d` at bit `to`.
    pub fn bfi(&mut self, d: Reg, n: Reg, to: u32, width: u32) {
        let mask = (1u32 << width) - 1;
        self.and_const(d, d, !(mask << to), ZR);
        self.fetch(false, SPARE, n);
        self.out.alu_const(Alu::And, false, SPARE, mask as i32);
        self.out.shift_const(Shift::Left, false, SPARE, to);
        let into = self.place(d);
        self.out.alu_store(Alu::Or, false, into, SPARE);
    }

    /// Leading bits like the highest one, without that.
    pub fn cls(&mut self, d: Reg, n: Reg) {
        if n == ZR {
            return self.set(d, 31);
        }
        self.fetch(false, SPARE, n);
        self.out.shift_const(Shift::RightSigned, false, SPARE, 31);
        let with = self.place(n);
        self.out.alu(Alu::Xor, false, SPARE, with);
        self.out.leading_zeros(SPARE, SPARE);
        self.out.alu_const(Alu::Sub, false, SPARE, 1);
        self.finish(d, SPARE);
    }

    /// Products of 32 bits by 32; `d` is neither of them.
    fn long_product(&mut self, signed: bool, d: Reg, n: Reg, m: Reg) {
        let to = self.goal(d);
        for (into, from) in [(to, n), (SPARE, m)] {
            if from == ZR {
                self.out.set(into, 0);
            } else {
                let from = self.place(from);
                self.out.load(2, signed, into, from);
            }
        }
        self.out.mul(true, to, SPARE.into());
        self.finish(d, to);
    }

    pub fn smull(&mut self, d: Reg, n: Reg, m: Reg) {
        self.long_product(true, d, n, m);
    }

    pub fn umull(&mut self, d: Reg, n: Reg, m: Reg) {
        self.long_product(false, d, n, m);
    }

    pub fn mul(&mut self, d: Reg, n: Reg, m: Reg) {
        self.fetch(false, SPARE, n);
        let by = self.place(m);
        self.out.mul(false, SPARE, by);
        self.finish(d, SPARE);
    }

    /// Turns 32 bits to the right.
    pub fn ror_const(&mut self, d: Reg, n: Reg, by: u32) {
        let to = self.goal(d);
        self.bring(false, to, n);
        self.out.shift_const(Shift::TurnRight, false, to, by);
        self.finish(d, to);
    }

    /// `d = a - n * m`.
    pub fn msub(&mut self, d: Reg, n: Reg, m: Reg, a: Reg) {
        if m == ZR {
            return self.mov(d, a);
        }
        self.fetch(false, SPARE, n);
        let by = self.place(m);
        self.out.mul(false, SPARE, by);
        let to = self.goal(d);
        self.fetch(false, to, a);
        self.out.alu(Alu::Sub, false, to, SPARE);
    }

    /// Into register 0; 1 is lost. By zero it is 0; the one quotient that is too large
    /// stays what it was, where the processor's own instruction would stop the program.
    fn quotient(&mut self, signed: bool, d: Reg, n: Reg, m: Reg) {
        debug_assert!(d == 0);
        self.fetch(false, SPARE, m);
        self.fetch(false, RAX, n);
        self.out.test(false, SPARE);
        let zero = self.out.jump_if(Test::Equal);
        let mut done = Vec::new();
        if signed {
            self.out.alu_const(Alu::Cmp, false, SPARE, -1);
            let usual = self.out.jump_if(Test::NotEqual);
            self.out.neg(RAX);
            done.push(self.out.jump_somewhere());
            self.out.land(usual);
            self.out.sign_into_rdx();
        } else {
            self.out.set(RDX, 0);
        }
        self.out.div(signed, SPARE);
        done.push(self.out.jump_somewhere());
        self.out.land(zero);
        self.out.set(RAX, 0);
        for hole in done {
            self.out.land(hole);
        }
    }

    pub fn sdiv(&mut self, d: Reg, n: Reg, m: Reg) {
        self.quotient(true, d, n, m);
    }

    pub fn udiv(&mut self, d: Reg, n: Reg, m: Reg) {
        self.quotient(false, d, n, m);
    }

    // ---- comparisons ----

    fn compare(&mut self, wide: bool, n: Reg, m: Reg) {
        self.numbers = false;
        let first = self.hard(n);
        if m == ZR {
            self.out.test(wide, first);
        } else {
            let with = self.place(m);
            self.out.alu(Alu::Cmp, wide, first, with);
        }
    }

    pub fn cmp(&mut self, n: Reg, m: Reg) {
        self.compare(false, n, m);
    }

    pub fn cmp_x(&mut self, n: Reg, m: Reg) {
        self.compare(true, n, m);
    }

    pub fn cmp_x_zero(&mut self, n: Reg) {
        self.compare(true, n, ZR);
    }

    pub fn compare_const(&mut self, wide: bool, n: Reg, value: i32) {
        self.numbers = false;
        match self.real(n) {
            Real::Frame(_) | Real::Word(..) => {
                let place = self.place(n);
                self.out.alu_const(Alu::Cmp, wide, place, value);
            }
            _ if value == 0 => self.compare(wide, n, ZR),
            _ => {
                let first = self.hard(n);
                self.out.alu_const(Alu::Cmp, wide, first, value);
            }
        }
    }

    pub fn cmp_const(&mut self, n: Reg, value: u32, _: Reg) {
        self.compare_const(false, n, value as i32);
    }

    pub fn cmp_x_const(&mut self, n: Reg, value: i64, _: Reg) {
        self.compare_const(true, n, value as i32);
    }

    /// Subtracts from a register in place and compares it with zero.
    pub fn subs_const(&mut self, d: Reg, n: Reg, value: u32) {
        debug_assert!(d == n);
        self.numbers = false;
        let place = self.place(d);
        self.out.alu_const(Alu::Sub, false, place, value as i32);
    }

    /// `n & value` into the flags only.
    pub fn test_run(&mut self, n: Reg, value: u32) {
        self.numbers = false;
        let place = self.place(n);
        self.out.test_const(place, value);
    }

    pub fn test(&self, cond: Cond) -> Test {
        use Cond::*;
        match cond {
            Eq => Test::Equal,
            Ne => Test::NotEqual,
            Cs => Test::NotBelow,
            Lo => Test::Below,
            Hi => Test::Above,
            Ls => Test::NotAbove,
            // Comparisons of numbers leave the flags of those without a sign.
            Mi | Lt if self.numbers => Test::Below,
            Pl | Ge if self.numbers => Test::NotBelow,
            Gt if self.numbers => Test::Above,
            Le if self.numbers => Test::NotAbove,
            Mi => Test::Sign,
            Pl => Test::NoSign,
            Ge => Test::NotLess,
            Lt => Test::Less,
            Gt => Test::Greater,
            Le => Test::NotGreater,
        }
    }

    pub fn cset(&mut self, d: Reg, cond: Cond) {
        let to = self.goal(d);
        let test = self.test(cond);
        self.out.set_if(test, to);
        self.finish(d, to);
    }

    fn select(&mut self, wide: bool, d: Reg, n: Reg, m: Reg, cond: Cond) {
        if n == m {
            return self.mov_x(d, n);
        }
        // What is in `d` already, or can go there first, is the one to stay.
        let (stays, comes, cond) = if d == n || n == ZR && d != m {
            (n, m, cond.opposite())
        } else {
            (m, n, cond)
        };
        let test = self.test(cond);
        let to = match self.goal(d) {
            to if self.real(comes) == Real::Hard(to) => SPARE,
            to => to,
        };
        self.fetch(wide, to, stays);
        let from = if comes == ZR {
            debug_assert!(to != SPARE);
            self.out.set(SPARE, 0);
            SPARE.into()
        } else {
            self.place(comes)
        };
        self.out.mov_if(test, wide, to, from);
        self.finish(d, to);
    }

    pub fn csel(&mut self, d: Reg, n: Reg, m: Reg, cond: Cond) {
        self.select(false, d, n, m, cond);
    }

    pub fn csel_x(&mut self, d: Reg, n: Reg, m: Reg, cond: Cond) {
        self.select(true, d, n, m, cond);
    }
}
