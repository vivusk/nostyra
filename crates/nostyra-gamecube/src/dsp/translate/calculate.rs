//! Calculations with the accumulators and the product. See `../calculate.rs`, which says
//! what each of them does.

use super::super::core::status;
use super::block::{
    Block, AC, AX_HIGH, AX_LOW, CARRY, MODES, OVERFLOW, PRODUCT, PRODUCT_M2, RESULT, RESULT_WIDE,
};
use crate::jit::wasm::asm::{op, Kind, Local};

const MIDDLE: u64 = 0xFFFF_0000;
const ALL_40: u64 = 0xFF_FFFF_FFFF;

impl Block<'_> {
    /// More than 40 bits are never kept.
    fn wrap40(&mut self) {
        for shift in [op::I64_SHL, op::I64_SHR_S] {
            self.asm.i64(24);
            self.asm.op(shift);
        }
    }

    pub(super) fn middle(&mut self, d: usize) {
        self.get(AC + d);
        self.asm.i64(16);
        self.asm.ops(&[op::I64_SHR_U, op::I32_WRAP]);
        self.asm.with(0xFFFF, op::I32_AND);
    }

    /// The accumulator with another middle.
    pub(super) fn with_middle(&mut self, d: usize, value: Local) {
        self.masked(AC + d, !MIDDLE);
        self.asm.get(value);
        self.asm.op(op::I64_EXTEND_U);
        self.asm.i64(16);
        self.asm.ops(&[op::I64_SHL, op::I64_OR]);
    }

    /// The middle becomes the number on the stack, with flags.
    pub(super) fn set_middle(&mut self, d: usize) {
        let word = self.spare.word;
        self.asm.set(word);
        self.with_middle(d, word);
        self.set(AC + d);
        self.asm.get(word);
        self.asm.ops(&[op::I32_EXTEND16, op::I64_EXTEND_S]);
        self.asm.i64(16);
        self.asm.op(op::I64_SHL);
        self.set(RESULT);
        self.get(AC + d);
        self.set(RESULT_WIDE);
        self.no_carry();
    }

    fn no_carry(&mut self) {
        for flag in [CARRY, OVERFLOW] {
            self.asm.i32(0);
            self.set(flag);
        }
    }

    /// Flags of the variable `value`.
    fn flags(&mut self, value: Local) {
        for register in [RESULT, RESULT_WIDE] {
            self.asm.get(value);
            self.set(register);
        }
        self.no_carry();
    }

    /// An accumulator gets the number on the stack, with flags.
    fn put(&mut self, d: usize) {
        let c = self.spare.c;
        self.asm.tee(c);
        self.set(AC + d);
        self.flags(c);
    }

    /// The variable `c` becomes the sum or the difference of `a` and `b`, with flags.
    fn combine(&mut self, minus: bool) {
        let (a, b, c) = (self.spare.a, self.spare.b, self.spare.c);
        self.asm.get(a);
        self.asm.get(b);
        self.asm.op(if minus { op::I64_SUB } else { op::I64_ADD });
        self.wrap40();
        self.asm.set(c);
        self.flags(c);
        self.asm.get(a);
        self.asm.get(c);
        self.asm.op(if minus { op::I64_GE_U } else { op::I64_GT_U });
        self.set(CARRY);
        self.asm.get(a);
        self.asm.get(if minus { b } else { c });
        self.asm.op(op::I64_XOR);
        self.asm.get(if minus { a } else { b });
        self.asm.get(c);
        self.asm.ops(&[op::I64_XOR, op::I64_AND]);
        self.asm.i64(0);
        self.asm.op(op::I64_LT_S);
        self.set(OVERFLOW);
        self.get(MODES);
        self.get(OVERFLOW);
        self.asm
            .with(status::OVERFLOWED.trailing_zeros(), op::I32_SHL);
        self.asm.op(op::I32_OR);
        self.set(MODES);
    }

    /// Adds the number on the stack to an accumulator, or takes it away. A comparison
    /// keeps only the flags.
    fn change(&mut self, d: usize, minus: bool, keeps: bool) {
        self.asm.set(self.spare.b);
        self.get(AC + d);
        self.asm.set(self.spare.a);
        self.combine(minus);
        if keeps {
            self.asm.get(self.spare.c);
            self.set(AC + d);
        }
    }

    pub(super) fn add_constant(&mut self, d: usize, value: i64, compares: bool) {
        self.asm.i64(value as u64);
        self.change(d, compares, !compares);
    }

    fn set_product(&mut self) {
        self.wrap40();
        self.set(PRODUCT);
        self.asm.i32(0);
        self.set(PRODUCT_M2);
    }

    pub(super) fn shift_by_constant(&mut self, d: usize, count: u64, left: bool, signed: bool) {
        self.get(AC + d);
        if left {
            self.asm.i64(count);
            self.asm.op(op::I64_SHL);
            self.wrap40();
        } else if signed {
            self.asm.i64(64 - count);
            self.asm.op(op::I64_SHR_S);
        } else {
            self.asm.i64(ALL_40);
            self.asm.op(op::I64_AND);
            self.asm.i64(64 - count);
            self.asm.op(op::I64_SHR_U);
            self.wrap40();
        }
        self.put(d);
    }

    /// Shifts by the number on the stack; see `Core::shift`. WebAssembly looks at the
    /// lower six bits of a count itself.
    fn shift_by(&mut self, d: usize, signed: bool) {
        let by = self.spare.word;
        self.asm.set(by);
        self.get(AC + d);
        if !signed {
            self.asm.i64(ALL_40);
            self.asm.op(op::I64_AND);
        }
        self.asm.i64(0);
        self.asm.get(by);
        self.asm.ops(&[op::I64_EXTEND_U, op::I64_SUB]);
        self.asm
            .op(if signed { op::I64_SHR_S } else { op::I64_SHR_U });
        self.get(AC + d);
        self.asm.get(by);
        self.asm.ops(&[op::I64_EXTEND_U, op::I64_SHL]);
        self.asm.get(by);
        self.asm.with(64, op::I32_AND);
        self.asm.op(op::SELECT);
        self.wrap40();
        self.put(d);
    }

    fn ax_half(&mut self, n: usize, high: bool) {
        self.get(if high { AX_HIGH } else { AX_LOW } + n);
        self.asm.ops(&[op::I32_EXTEND16, op::I64_EXTEND_S]);
    }

    /// A half, 16 bits higher.
    fn ax_raised(&mut self, n: usize, high: bool) {
        self.ax_half(n, high);
        self.asm.i64(16);
        self.asm.op(op::I64_SHL);
    }

    fn doubled(&mut self) {
        self.by_mode(
            status::PLAIN,
            Kind::I64,
            |block| block.asm.i64(0),
            |block| block.asm.i64(1),
        );
        self.asm.op(op::I64_SHL);
    }

    fn times_mixed(&mut self, first_high: bool, second_high: bool) {
        for (n, high) in [(0, first_high), (1, second_high)] {
            if high {
                self.ax_half(n, true);
            } else {
                self.by_mode(
                    status::UNSIGNED,
                    Kind::I64,
                    |block| {
                        block.get(AX_LOW + n);
                        block.asm.op(op::I64_EXTEND_U);
                    },
                    |block| block.ax_half(n, false),
                );
            }
        }
        self.asm.op(op::I64_MUL);
        self.doubled();
    }

    fn times_own(&mut self, n: usize) {
        self.ax_half(n, false);
        self.ax_half(n, true);
        self.asm.op(op::I64_MUL);
        self.doubled();
    }

    fn times_middle(&mut self, s: usize, t: usize) {
        self.middle(s);
        self.asm.ops(&[op::I32_EXTEND16, op::I64_EXTEND_S]);
        self.ax_half(t, true);
        self.asm.op(op::I64_MUL);
        self.doubled();
    }

    /// Codes that begin with 3.
    pub(super) fn logic(&mut self, code: u16) {
        let (d, s) = (usize::from(code >> 8 & 1), usize::from(code >> 9 & 1));
        let kind = code >> 10 & 3;
        let turned = code & 0x80 != 0;
        if turned && kind != 0 {
            if kind == 3 {
                self.middle(1 - d);
            } else {
                self.get(AX_HIGH + s);
            }
            return self.shift_by(d, if kind == 3 { s != 0 } else { kind == 2 });
        }
        self.middle(d);
        if turned && s != 0 {
            self.asm.with(0xFFFF, op::I32_XOR);
            return self.set_middle(d);
        }
        if turned || kind == 3 {
            self.middle(1 - d);
        } else {
            self.get(AX_HIGH + s);
        }
        self.asm.op(match kind {
            0 => op::I32_XOR,
            1 => op::I32_AND,
            2 => op::I32_OR,
            _ if s == 0 => op::I32_AND,
            _ => op::I32_OR,
        });
        self.set_middle(d);
    }

    fn operand(&mut self, code: u16) {
        let (d, s) = (usize::from(code >> 8 & 1), usize::from(code >> 9 & 1));
        match code >> 9 & 7 {
            0..=3 => self.ax_raised(s, code & 0x0400 != 0),
            4 | 5 => {
                self.ax_raised(s, true);
                self.get(AX_LOW + s);
                self.asm.ops(&[op::I64_EXTEND_U, op::I64_OR]);
            }
            6 => self.get(AC + 1 - d),
            _ => self.get(PRODUCT),
        }
    }

    /// Codes that begin with 4 to 15.
    pub(super) fn calculate(&mut self, code: u16) {
        let d = usize::from(code >> 8 & 1);
        match code >> 12 {
            4 | 5 => {
                self.operand(code);
                self.change(d, code >> 12 == 5, true);
            }
            6 => {
                self.operand(code);
                self.put(d);
            }
            7 => match code >> 9 & 7 {
                s @ (0 | 1) => {
                    self.get(AX_LOW + usize::from(s));
                    self.asm.op(op::I64_EXTEND_U);
                    self.change(d, false, true);
                }
                kind @ 2..=5 => {
                    self.asm.i64(if kind & 1 == 0 { 1 << 16 } else { 1 });
                    self.change(d, kind >= 4, true);
                }
                6 => {
                    self.asm.i64(0);
                    self.asm.set(self.spare.a);
                    self.get(AC + d);
                    self.asm.set(self.spare.b);
                    self.combine(true);
                    self.asm.get(self.spare.c);
                    self.set(AC + d);
                }
                _ => {
                    self.asm.i64(0);
                    self.get(PRODUCT);
                    self.asm.op(op::I64_SUB);
                    self.wrap40();
                    self.put(d);
                }
            },
            8 => self.modes_and_tests(code),
            15 => self.sums_of_products(code, d),
            14 => {
                let s = usize::from(code >> 9 & 1);
                self.get(PRODUCT);
                if code & 0x0800 != 0 {
                    self.times_middle(s, d);
                } else {
                    self.times_mixed(s != 0, d != 0);
                }
                self.asm.op(if code & 0x0400 != 0 {
                    op::I64_SUB
                } else {
                    op::I64_ADD
                });
                self.set_product();
            }
            _ => self.products(code, d),
        }
    }

    fn products(&mut self, code: u16, d: usize) {
        let (s, t) = (usize::from(code >> 12 & 1), usize::from(code >> 11 & 1));
        let kind = code >> 8 & 7;
        if kind == 1 {
            match code >> 13 {
                4 => {
                    self.get(AC + t);
                    self.asm.i64(16);
                    self.asm.op(op::I64_SHR_S);
                    self.put(t);
                }
                5 if s == 0 => {
                    self.asm.i64(0);
                    self.get(AC + t);
                    self.asm.op(op::I64_SUB);
                    self.get(AC + t);
                    self.get(AC + t);
                    self.asm.i64(0);
                    self.asm.ops(&[op::I64_LT_S, op::SELECT]);
                    self.wrap40();
                    self.put(t);
                }
                5 => {
                    self.get(AC + t);
                    self.asm.set(self.spare.c);
                    self.flags(self.spare.c);
                }
                _ => {
                    self.ax_raised(s, true);
                    self.change(t, true, false);
                }
            }
            return;
        }
        match code >> 13 {
            4 => self.times_own(t),
            5 => self.times_mixed(s != 0, t != 0),
            _ => self.times_middle(s, t),
        }
        // The new product waits on the stack.
        match kind {
            0 => {}
            2 | 3 => {
                self.masked(PRODUCT, !0xFFFF);
                self.put(d);
            }
            4 | 5 => {
                self.get(PRODUCT);
                self.change(d, false, true);
            }
            _ => {
                self.get(PRODUCT);
                self.put(d);
            }
        }
        self.set_product();
    }

    fn modes_and_tests(&mut self, code: u16) {
        match code >> 8 & 15 {
            kind @ (1 | 9) => {
                self.asm.i64(0);
                self.put(usize::from(kind == 9));
            }
            2 => {
                self.get(AC + 1);
                self.change(0, true, false);
            }
            3 => {
                self.ax_half(0, true);
                self.ax_half(0, true);
                self.asm.op(op::I64_MUL);
                self.doubled();
                self.set_product();
            }
            4 => {
                self.asm.i64(0);
                self.set(PRODUCT);
                self.asm.i32(0x10);
                self.set(PRODUCT_M2);
            }
            kind @ 5..=7 => {
                if kind == 5 {
                    self.get(PRODUCT);
                } else {
                    self.ax_raised(usize::from(kind & 1), true);
                }
                self.asm.set(self.spare.c);
                self.flags(self.spare.c);
            }
            kind @ 10..=15 => {
                let bits = [status::PLAIN, status::UNSIGNED, status::WIDE];
                self.set_mode(bits[usize::from(kind / 2 - 5)], kind & 1 != 0);
            }
            _ => {}
        }
    }

    fn sums_of_products(&mut self, code: u16, d: usize) {
        match code >> 9 & 7 {
            0 => self.shift_by_constant(d, 16, true, false),
            kind @ (1 | 3) => {
                self.get(PRODUCT);
                self.times_own(d);
                self.asm
                    .op(if kind == 3 { op::I64_SUB } else { op::I64_ADD });
                self.set_product();
            }
            2 => {
                self.masked(AC + d, ALL_40);
                self.asm.i64(16);
                self.asm.op(op::I64_SHR_U);
                self.put(d);
            }
            s @ (4 | 5) => {
                self.masked(PRODUCT, !0xFFFF);
                self.asm.set(self.spare.a);
                self.ax_raised(usize::from(s & 1), true);
                self.asm.set(self.spare.b);
                self.combine(false);
                self.asm.get(self.spare.c);
                self.set(AC + d);
            }
            6 => {
                self.get(AC + d);
                self.get(AC + d);
                self.asm.i64(16);
                self.asm.op(op::I64_SHR_U);
                self.asm.i64(1);
                self.asm.op(op::I64_AND);
                self.asm.i64(0x7FFF);
                self.asm.ops(&[op::I64_ADD, op::I64_ADD]);
                self.wrap40();
                self.asm.i64(!0xFFFF);
                self.asm.op(op::I64_AND);
                self.put(d);
            }
            _ => {
                self.masked(PRODUCT, !0xFFFF);
                self.put(d);
            }
        }
    }
}
