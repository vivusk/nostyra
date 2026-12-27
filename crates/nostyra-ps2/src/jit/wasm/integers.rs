//! The instructions that calculate with integers and compare them; see `asm`.

use super::asm::{Asm, Compared};
use super::code::Kind;
use crate::jit::translate::names::{Cond, Reg, ZR};

macro_rules! calculations {
    ($($name:ident $code:literal $get:ident $put:ident)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, m: Reg) {
            self.$get(n);
            self.$get(m);
            self.out.op($code);
            self.$put(d);
        })*
    };
}
macro_rules! constants {
    ($($name:ident $code:literal $constant:ident $get:ident $put:ident)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, by: u32) {
            self.$get(n);
            self.out.$constant(by.into());
            self.out.op($code);
            self.$put(d);
        })*
    };
}

impl Asm {
    // Shifts take the lowest 5 or 6 bits of their count, as they should.
    calculations! {
        add 0x6A get32 put32 sub 0x6B get32 put32
        and 0x71 get32 put32 orr 0x72 get32 put32 eor 0x73 get32 put32
        lsl 0x74 get32 put32 asr 0x75 get32 put32 lsr 0x76 get32 put32
        add_x 0x7C get put sub_x 0x7D get put
        and_x 0x83 get put orr_x 0x84 get put eor_x 0x85 get put
        lsl_x 0x86 get put asr_x 0x87 get put lsr_x 0x88 get put
    }
    constants! {
        lsl_const 0x74 i32 get32 put32 asr_const 0x75 i32 get32 put32
        lsr_const 0x76 i32 get32 put32 orr_run 0x72 i32 get32 put32
        lsl_x_const 0x86 i64 get put asr_x_const 0x87 i64 get put
        lsr_x_const 0x88 i64 get put
    }

    /// `d = !m`: only with zero as the first operand.
    pub fn orn(&mut self, d: Reg, n: Reg, m: Reg) {
        debug_assert!(n == ZR);
        self.get32(m);
        self.out.i32(u32::MAX);
        self.out.op(0x73);
        self.put32(d);
    }

    pub fn orn_x(&mut self, d: Reg, n: Reg, m: Reg) {
        debug_assert!(n == ZR);
        self.eor_x_const(d, m, u64::MAX, ZR);
    }

    pub fn add_const(&mut self, d: Reg, n: Reg, value: u32, _: Reg) {
        self.get32(n);
        if value != 0 {
            self.out.i32(value);
            self.out.op(0x6A);
        }
        self.put32(d);
    }

    fn with_const(&mut self, code: u8, d: Reg, n: Reg, value: u64) {
        self.get(n);
        self.out.i64(value);
        self.out.op(code);
        self.put(d);
    }

    pub fn add_x_const(&mut self, d: Reg, n: Reg, value: i64, _: Reg) {
        self.with_const(0x7C, d, n, value as u64);
    }

    /// The upper half becomes zero.
    pub fn and_const(&mut self, d: Reg, n: Reg, value: u32, _: Reg) {
        self.with_const(0x83, d, n, value.into());
    }

    pub fn orr_x_const(&mut self, d: Reg, n: Reg, value: u64, _: Reg) {
        self.with_const(0x84, d, n, value);
    }

    pub fn eor_x_const(&mut self, d: Reg, n: Reg, value: u64, _: Reg) {
        self.with_const(0x85, d, n, value);
    }

    /// `d = n | m << by` on 64 bits.
    pub fn orr_x_shifted(&mut self, d: Reg, n: Reg, m: Reg, by: u32) {
        self.get(m);
        self.out.i64(by.into());
        self.out.op(0x86);
        self.get(n);
        self.out.op(0x84);
        self.put(d);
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
        self.get32(d);
        self.out.i32(!(mask << to));
        self.out.op(0x71);
        self.get32(n);
        self.out.i32(mask);
        self.out.op(0x71);
        self.out.i32(to);
        self.out.op(0x74);
        self.out.op(0x72);
        self.put32(d);
    }

    /// Leading bits like the highest one, without that.
    pub fn cls(&mut self, d: Reg, n: Reg) {
        self.get32(n);
        self.get32(n);
        self.out.i32(31);
        self.out.op(0x75);
        self.out.op(0x73);
        self.out.op(0x67);
        self.out.i32(1);
        self.out.op(0x6B);
        self.put32(d);
    }

    /// Products of 32 bits by 32.
    fn long_product(&mut self, longer: u8, d: Reg, n: Reg, m: Reg) {
        for reg in [n, m] {
            self.get32(reg);
            self.out.op(longer);
        }
        self.out.op(0x7E);
        self.put(d);
    }

    pub fn smull(&mut self, d: Reg, n: Reg, m: Reg) {
        self.long_product(0xAC, d, n, m);
    }

    pub fn umull(&mut self, d: Reg, n: Reg, m: Reg) {
        self.long_product(0xAD, d, n, m);
    }

    /// `d = a - n * m`.
    pub fn msub(&mut self, d: Reg, n: Reg, m: Reg, a: Reg) {
        self.get32(a);
        self.get32(n);
        self.get32(m);
        self.out.op(0x6C);
        self.out.op(0x6B);
        self.put32(d);
    }

    /// By zero it is 0; with 64 bits no other quotient is too large.
    fn quotient(&mut self, longer: u8, divide: u8, d: Reg, n: Reg, m: Reg) {
        self.get32(m);
        // if: gives 64 bits
        self.out.ops(&[0x04, 0x7E]);
        for reg in [n, m] {
            self.get32(reg);
            self.out.op(longer);
        }
        self.out.op(divide);
        self.out.op(0x05);
        self.out.i64(0);
        self.out.op(0x0B);
        self.out.op(0xA7);
        self.put32(d);
    }

    pub fn sdiv(&mut self, d: Reg, n: Reg, m: Reg) {
        self.quotient(0xAC, 0x7F, d, n, m);
    }

    pub fn udiv(&mut self, d: Reg, n: Reg, m: Reg) {
        self.quotient(0xAD, 0x80, d, n, m);
    }

    // ---- comparisons: the operands are kept until somebody asks ----

    /// Keeps the two values on the stack.
    pub(super) fn keep_compared(&mut self, kind: Kind) {
        let (first, second) = (self.spare(kind, 1), self.spare(kind, 2));
        self.out.set(second);
        self.out.set(first);
        self.compared = Some(Compared {
            kind,
            first,
            second,
        });
    }

    pub fn cmp(&mut self, n: Reg, m: Reg) {
        self.get32(n);
        self.get32(m);
        self.keep_compared(Kind::I32);
    }

    pub fn cmp_x(&mut self, n: Reg, m: Reg) {
        self.get(n);
        self.get(m);
        self.keep_compared(Kind::I64);
    }

    pub fn cmp_x_zero(&mut self, n: Reg) {
        self.cmp_x(n, ZR);
    }

    pub fn cmp_const(&mut self, n: Reg, value: u32, _: Reg) {
        self.get32(n);
        self.out.i32(value);
        self.keep_compared(Kind::I32);
    }

    pub fn cmp_x_const(&mut self, n: Reg, value: i64, _: Reg) {
        self.get(n);
        self.out.i64(value as u64);
        self.keep_compared(Kind::I64);
    }

    pub fn subs_const(&mut self, d: Reg, n: Reg, value: u32) {
        self.cmp_const(n, value, ZR);
        self.add_const(d, n, value.wrapping_neg(), ZR);
    }

    /// `n & value` into the flags only.
    pub fn test_run(&mut self, n: Reg, value: u32) {
        self.get32(n);
        self.out.i32(value);
        self.out.op(0x71);
        self.out.i32(0);
        self.keep_compared(Kind::I32);
    }

    /// 1 or 0 onto the stack.
    pub(super) fn condition(&mut self, cond: Cond) {
        use Cond::*;
        let Some(compared) = self.compared else {
            unreachable!("nothing was compared");
        };
        self.out.get(compared.first);
        self.out.get(compared.second);
        // Equal, not equal; without a sign less, not less, more, not more; with a sign
        // the same. Numbers have one kind only.
        let codes: [u8; 10] = match compared.kind {
            Kind::I64 => [0x51, 0x52, 0x54, 0x5A, 0x56, 0x58, 0x53, 0x59, 0x55, 0x57],
            Kind::F32 => [0x5B, 0x5C, 0x5D, 0x60, 0x5E, 0x5F, 0x5D, 0x60, 0x5E, 0x5F],
            _ => [0x46, 0x47, 0x49, 0x4F, 0x4B, 0x4D, 0x48, 0x4E, 0x4A, 0x4C],
        };
        self.out.op(match cond {
            Eq => codes[0],
            Ne => codes[1],
            Lo => codes[2],
            Cs => codes[3],
            Hi => codes[4],
            Ls => codes[5],
            // Only comparisons of numbers are followed by the first of these.
            Mi | Lt => codes[6],
            Pl | Ge => codes[7],
            Gt => codes[8],
            Le => codes[9],
        });
    }

    pub fn cset(&mut self, d: Reg, cond: Cond) {
        self.condition(cond);
        self.put32(d);
    }

    pub fn csel(&mut self, d: Reg, n: Reg, m: Reg, cond: Cond) {
        self.get32(n);
        self.get32(m);
        self.condition(cond);
        self.out.op(0x1B);
        self.put32(d);
    }

    pub fn csel_x(&mut self, d: Reg, n: Reg, m: Reg, cond: Cond) {
        self.get(n);
        self.get(m);
        self.condition(cond);
        self.out.op(0x1B);
        self.put(d);
    }
}
