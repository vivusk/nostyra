//! Floating-point and paired-single instructions, with their loads and stores.
//!
//! Where several operands are no numbers, or none is but the result, each kind of machine
//! has its own rule for what comes out. The interpreter follows one rule everywhere, and
//! so it runs every calculation again that gives no number.
//!
//! WebAssembly has no multiplication and addition with one rounding. The product of two
//! singles needs no rounding as a double; with other factors the interpreter does it.

use std::mem::offset_of;

use super::asm::{op, simd, Access, Hint, Kind, Local};
use super::translate::Translator;
use crate::cpu::Cpu;
use crate::interp::Op;

/// How numbers of registers are told to `lend`.
const FLOAT: usize = 64;

/// A format of quantized numbers, as its register has it.
#[derive(Clone, Copy)]
struct Format {
    kind: u32,
    /// Two to the power of this is what numbers are multiplied by on this way.
    exponent: i32,
    one: bool,
}

impl Format {
    /// Kinds below 4 are plain singles.
    fn plain(self) -> bool {
        self.kind < 4
    }

    fn signed(self) -> bool {
        self.kind >= 6
    }

    /// Bytes of a number, as a power of 2.
    fn each(self) -> usize {
        match self.kind {
            4 | 6 => 0,
            5 | 7 => 1,
            _ => 2,
        }
    }

    /// Bytes of all numbers, likewise.
    fn size(self) -> usize {
        self.each() + usize::from(!self.one)
    }

    fn scale(self) -> f32 {
        f32::from_bits(((127 + self.exponent) as u32) << 23)
    }
}

impl Translator<'_> {
    pub(super) fn floating(&mut self, code: u32) {
        let op = &Op(code);
        match code >> 26 {
            4 => self.paired(op),
            31 => {
                let kind = code >> 1 & 0x3FF;
                if kind == 983 {
                    return self.interpret(code);
                }
                self.indexed(op);
                self.access_float(op, (32 + (kind >> 5)) & !1, kind & 32 != 0, true);
            }
            48..=55 => {
                self.displaced(op, op.simm());
                self.access_float(op, code >> 26 & !1, code >> 26 & 1 != 0, false);
            }
            56 | 57 | 60 | 61 => {
                let offset = ((code << 20) as i32 >> 20) as u32;
                self.displaced(op, offset);
                let format = (code >> 12 & 7) as usize;
                let (write, update) = (code >> 26 >= 60, code >> 26 & 1 != 0);
                self.quantized(op, write, code & 0x8000 != 0, format);
                self.update(op, update);
            }
            59 => self.scalar(op, true),
            63 => self.scalar(op, false),
            _ => self.interpret_branch(code, false),
        }
    }

    /// A load or store of one number at the address in `at`.
    fn access_float(&mut self, op: &Op, kind: u32, update: bool, indexed: bool) {
        let place = self.spare.place;
        match kind {
            48 | 50 => {
                self.find(if kind == 48 { 2 } else { 3 }, false, true);
                self.asm.if_(Hint::Often, Some(Kind::V128));
                self.asm.get(place);
                if kind == 48 {
                    self.asm.access(Access::Splat32, self.base, false);
                    self.turn_lanes(4);
                } else {
                    self.asm.access(Access::Splat64, self.base, false);
                    self.turn_lanes(8);
                }
                self.asm.else_();
                if kind == 48 {
                    self.read_slowly(2);
                    self.asm.op(op::I32_WRAP);
                    self.asm.simd(simd::I32X4_SPLAT);
                } else {
                    self.read_slowly(3);
                    self.asm.simd(simd::I64X2_SPLAT);
                }
                self.asm.end();
                if kind == 48 {
                    self.asm.simd(simd::F64X2_PROMOTE);
                    self.write_pair(op.d(), true);
                } else {
                    self.keep_second(op.d());
                }
            }
            52 => {
                let (s, pair) = (self.hold_float(op.d()), self.spare.pair);
                self.asm.get(s);
                self.asm.simd(simd::F32X4_DEMOTE);
                self.asm.set(pair);
                let sure = self.single(op.d());
                if !sure {
                    // Any other number loses bits without rounding.
                    self.asm.get(s);
                    self.asm.lane(simd::F64X2_EXTRACT, 0);
                    self.asm.get(pair);
                    self.asm.simd(simd::F64X2_PROMOTE);
                    self.asm.lane(simd::F64X2_EXTRACT, 0);
                    self.asm.op(op::F64_NE);
                    self.asm.if_(Hint::Seldom, None);
                    let gives = self.addresses(op, indexed, Some(op.d()));
                    self.lend(op.0, &gives, &[]);
                    self.asm.else_();
                }
                self.store_first(pair, 2);
                if !sure {
                    self.asm.end();
                }
            }
            _ => {
                let s = self.hold_float(op.d());
                self.store_first(s, 3);
            }
        }
        self.update(op, update);
    }

    /// Stores the first number in `from`, of `1 << size` bytes.
    fn store_first(&mut self, from: Local, size: usize) {
        self.find(size, true, true);
        self.asm.if_(Hint::Often, None);
        self.asm.get(self.spare.place);
        self.asm.get(from);
        self.turn_lanes(1 << size);
        self.store_lane(size);
        self.asm.else_();
        self.write_slowly(size, |t| {
            t.asm.get(from);
            t.first_long(size);
        });
        self.asm.end();
    }

    /// The registers with the address, and one more of a pair.
    fn addresses(&self, op: &Op, indexed: bool, pair: Option<usize>) -> Vec<usize> {
        let mut all: Vec<usize> = pair.map(|number| number + FLOAT).into_iter().collect();
        if op.a() != 0 {
            all.push(op.a());
        }
        if indexed {
            all.push(op.b());
        }
        all
    }

    /// Register `d` gets the first number of the pair on the stack, and keeps its second.
    fn keep_second(&mut self, d: usize) {
        self.read_pair(d);
        self.asm.shuffle(std::array::from_fn(
            |i| if i < 8 { i } else { i + 16 } as u8,
        ));
        self.write_pair(d, false);
    }

    fn compare_pairs(&mut self, op: &Op, lane: u8) {
        for number in [op.a(), op.b()] {
            self.read_pair(number);
            self.asm.lane(simd::F64X2_EXTRACT, lane);
        }
        self.compare_doubles(op.d() >> 2);
    }

    /// Puts on the stack whether a factor may be no single, unless that is known.
    fn factors(&mut self, numbers: [usize; 2], scalar: bool) -> bool {
        let mut any = false;
        for number in numbers {
            if self.single(number) || any && numbers[0] == numbers[1] {
                continue;
            }
            for changed in [false, true] {
                self.read_pair(number);
                if changed {
                    self.asm.simd(simd::F32X4_DEMOTE);
                    self.asm.simd(simd::F64X2_PROMOTE);
                }
                if scalar {
                    self.asm.lane(simd::F64X2_EXTRACT, 0);
                }
            }
            if scalar {
                self.asm.op(op::F64_NE);
            } else {
                self.asm.simd(simd::F64X2_NE);
            }
            if any {
                if scalar {
                    self.asm.op(op::I32_OR);
                } else {
                    self.asm.simd(simd::OR);
                }
            }
            any = true;
        }
        if any && !scalar {
            self.asm.simd(simd::ANY_TRUE);
        }
        any
    }

    /// The operands a, b and c that a calculation has, for `lend`.
    fn operands_of(&mut self, op: &Op, has: [bool; 3]) -> Vec<usize> {
        let mut used = Vec::new();
        for (number, _) in [op.a(), op.b(), op.c()]
            .into_iter()
            .zip(has)
            .filter(|(_, has)| *has)
        {
            self.hold_float(number);
            used.push(number + FLOAT);
        }
        used
    }

    /// Opcodes 59 (`single`) and 63.
    fn scalar(&mut self, op: &Op, single: bool) {
        if op.rc() {
            return self.interpret(op.0);
        }
        let short = op.0 >> 1 & 31;
        match short {
            18 | 20 | 21 | 25 | 28..=31 => {}
            24 if single => {}
            23 | 26 if !single => {}
            _ if single => return self.interpret_branch(op.0, false),
            _ => return self.scalar_long(op),
        }
        let has = [
            !matches!(short, 24 | 26),
            short != 25,
            matches!(short, 23 | 25 | 28..=31),
        ];
        let mut used = self.operands_of(op, has);
        if short == 23 {
            self.read_pair(op.c());
            self.read_pair(op.b());
            self.read_first(op.a());
            self.asm.f64(0.0);
            self.asm.op(op::F64_GE);
            self.asm.op(op::SELECT);
            return self.keep_second(op.d());
        }
        if !single {
            self.hold_float(op.d());
            used.push(op.d() + FLOAT);
        }
        let double = self.spare.double;
        let inexact = short >= 28 && self.factors([op.a(), op.c()], true);
        match short {
            24 => {
                self.asm.f64(1.0);
                self.read_first(op.b());
                self.asm.op(op::F64_DIV);
            }
            26 => {
                self.asm.f64(1.0);
                self.read_first(op.b());
                self.asm.op(op::F64_SQRT);
                self.asm.op(op::F64_DIV);
            }
            25 | 28.. => {
                self.read_first(op.a());
                self.read_first(op.c());
                self.asm.op(op::F64_MUL);
                if short != 25 {
                    self.read_first(op.b());
                    self.asm.op(if short & 1 == 0 {
                        op::F64_SUB
                    } else {
                        op::F64_ADD
                    });
                }
            }
            _ => {
                self.read_first(op.a());
                self.read_first(op.b());
                self.asm.op(match short {
                    18 => op::F64_DIV,
                    20 => op::F64_SUB,
                    _ => op::F64_ADD,
                });
            }
        }
        self.asm.tee(double);
        self.asm.get(double);
        self.asm.op(op::F64_NE);
        if inexact {
            self.asm.op(op::I32_OR);
        }
        self.asm.if_(Hint::Seldom, None);
        self.lend(op.0, &used, &[op.d() + FLOAT]);
        self.asm.else_();
        if !single {
            self.read_pair(op.d());
        }
        self.asm.get(double);
        if short >= 30 {
            self.asm.op(op::F64_NEG);
        }
        if single {
            self.asm.ops(&[op::F32_DEMOTE, op::F64_PROMOTE]);
            self.asm.simd(simd::F64X2_SPLAT);
        } else {
            self.asm.lane(simd::F64X2_REPLACE, 0);
        }
        self.write_pair(op.d(), single);
        self.asm.end();
    }

    fn scalar_long(&mut self, op: &Op) {
        let long = op.0 >> 1 & 0x3FF;
        match long {
            0 | 32 => self.compare_pairs(op, 0),
            12 => {
                self.read_first(op.b());
                self.asm.ops(&[op::F32_DEMOTE, op::F64_PROMOTE]);
                self.asm.simd(simd::F64X2_SPLAT);
                self.write_pair(op.d(), true);
            }
            15 => {
                // What is no number gives the lowest integer.
                let double = self.spare.double;
                self.read_pair(op.d());
                self.asm.i32(1 << 31);
                self.read_first(op.b());
                self.asm.tee(double);
                self.asm.trunc();
                self.asm.get(double);
                self.asm.get(double);
                self.asm.op(op::F64_NE);
                self.asm.op(op::SELECT);
                self.asm.op(op::I64_EXTEND_U);
                self.asm.i64(0xFFF8 << 48);
                self.asm.ops(&[op::I64_OR, op::F64_OF_I64]);
                self.asm.lane(simd::F64X2_REPLACE, 0);
                self.write_pair(op.d(), false);
            }
            40 | 72 | 136 | 264 => {
                self.read_pair(op.b());
                self.signs(long);
                self.keep_second(op.d());
            }
            _ => self.interpret_branch(op.0, false),
        }
    }

    /// Moves that only touch the sign.
    fn signs(&mut self, kind: u32) {
        if matches!(kind, 136 | 264) {
            self.asm.simd(simd::F64X2_ABS);
        }
        if matches!(kind, 40 | 136) {
            self.asm.simd(simd::F64X2_NEG);
        }
    }

    fn paired(&mut self, op: &Op) {
        let (short, long) = (op.0 >> 1 & 31, op.0 >> 1 & 0x3FF);
        if short == 6 || short == 7 {
            self.indexed(op);
            let format = (op.0 >> 7 & 7) as usize;
            self.quantized(op, short == 7, op.0 & 0x400 != 0, format);
            return self.update(op, op.0 & 0x40 != 0);
        }
        if op.rc() || long == 1014 {
            return self.interpret(op.0);
        }
        match long {
            0 | 32 => return self.compare_pairs(op, 0),
            64 | 96 => return self.compare_pairs(op, 1),
            40 | 72 | 136 | 264 => {
                self.read_pair(op.b());
                self.signs(long);
                return self.write_pair(op.d(), self.single(op.b()));
            }
            528 | 560 | 592 | 624 => {
                // Which of a and b: neither second, b's, a's, both.
                let which = (long - 528) as usize / 32;
                let (a, b) = (which >> 1, which & 1);
                self.read_pair(op.a());
                self.read_pair(op.b());
                self.asm.shuffle(std::array::from_fn(|i| {
                    (if i < 8 { 8 * a + i } else { 8 + 8 * b + i }) as u8
                }));
                return self.write_pair(op.d(), self.single(op.a()) && self.single(op.b()));
            }
            _ => {}
        }
        match short {
            10 | 11 => self.sum(op, short == 10),
            12..=15 | 18 | 20 | 21 | 23..=26 | 28..=31 => self.both(op, short),
            _ => self.interpret_branch(op.0, false),
        }
    }

    /// The first of a plus the second of b, beside a number of c.
    fn sum(&mut self, op: &Op, first: bool) {
        let used = self.operands_of(op, [true; 3]);
        let double = self.spare.double;
        self.read_first(op.a());
        self.read_pair(op.b());
        self.asm.lane(simd::F64X2_EXTRACT, 1);
        self.asm.op(op::F64_ADD);
        self.asm.tee(double);
        self.asm.get(double);
        self.asm.op(op::F64_NE);
        self.asm.if_(Hint::Seldom, None);
        self.lend(op.0, &used, &[op.d() + FLOAT]);
        self.asm.else_();
        self.read_pair(op.c());
        self.asm.get(double);
        self.asm.ops(&[op::F32_DEMOTE, op::F64_PROMOTE]);
        self.asm
            .lane(simd::F64X2_REPLACE, if first { 0 } else { 1 });
        self.write_pair(op.d(), self.single(op.c()));
        self.asm.end();
    }

    /// The same calculation with both numbers.
    fn both(&mut self, op: &Op, short: u32) {
        let has = [
            !matches!(short, 24 | 26),
            !matches!(short, 12 | 13 | 25),
            !matches!(short, 18 | 20 | 21 | 24 | 26),
        ];
        let used = self.operands_of(op, has);
        if short == 23 {
            self.read_pair(op.c());
            self.read_pair(op.b());
            self.read_pair(op.a());
            self.asm.v128([0.0; 2]);
            self.asm.simd(simd::F64X2_GE);
            self.asm.simd(simd::BITSELECT);
            return self.write_pair(op.d(), self.single(op.b()) && self.single(op.c()));
        }
        let pair = self.spare.pair;
        let fused = matches!(short, 14 | 15 | 28..=31);
        let inexact = fused && self.factors([op.a(), op.c()], false);
        match short {
            24 | 26 => {
                self.asm.v128([1.0; 2]);
                self.read_pair(op.b());
                if short == 26 {
                    self.asm.simd(simd::F64X2_SQRT);
                }
                self.asm.simd(simd::F64X2_DIV);
            }
            18 | 20 | 21 => {
                self.read_pair(op.a());
                self.read_pair(op.b());
                self.asm.simd(match short {
                    18 => simd::F64X2_DIV,
                    20 => simd::F64X2_SUB,
                    _ => simd::F64X2_ADD,
                });
            }
            _ => {
                self.read_pair(op.a());
                self.read_pair(op.c());
                if matches!(short, 12..=15) {
                    // One number of c for both.
                    self.asm.lane(simd::F64X2_EXTRACT, (short & 1) as u8);
                    self.asm.simd(simd::F64X2_SPLAT);
                }
                self.asm.simd(simd::F64X2_MUL);
                if fused {
                    self.read_pair(op.b());
                    self.asm.simd(if matches!(short, 28 | 30) {
                        simd::F64X2_SUB
                    } else {
                        simd::F64X2_ADD
                    });
                }
            }
        }
        self.asm.tee(pair);
        self.asm.get(pair);
        self.asm.simd(simd::F64X2_NE);
        self.asm.simd(simd::ANY_TRUE);
        if inexact {
            self.asm.op(op::I32_OR);
        }
        self.asm.if_(Hint::Seldom, None);
        self.lend(op.0, &used, &[op.d() + FLOAT]);
        self.asm.else_();
        self.asm.get(pair);
        if matches!(short, 30 | 31) {
            self.asm.simd(simd::F64X2_NEG);
        }
        self.asm.simd(simd::F32X4_DEMOTE);
        self.asm.simd(simd::F64X2_PROMOTE);
        self.write_pair(op.d(), true);
        self.asm.end();
    }

    /// `psq_l`, `psq_st` and their kin at the address in `at`. Translated for the format
    /// that the register has now; with another the interpreter does it.
    fn quantized(&mut self, op: &Op, write: bool, one: bool, number: usize) {
        let register = self.console.cpu.gqr[number];
        let half = if write { register } else { register >> 16 };
        let exponent = ((half >> 8 & 0x3F) as i32) << 26 >> 26;
        let format = Format {
            kind: half & 7,
            exponent: if write { exponent } else { -exponent },
            one,
        };
        let (d, pair) = (op.d(), self.spare.pair);
        if write {
            self.hold_float(d);
        }
        self.find(format.size(), write, false);
        if self.formats_checked >> number & 1 == 0 {
            self.load_field(Access::I32Load, offset_of!(Cpu, gqr) + 4 * number);
            self.asm.with(register, op::I32_NE);
            self.asm.op(op::I32_OR);
            self.formats_checked |= 1 << number;
        }
        if write && format.plain() {
            self.read_pair(d);
            self.asm.simd(simd::F32X4_DEMOTE);
            self.asm.tee(pair);
            if self.single(d) {
                self.asm.op(op::DROP);
            } else {
                self.asm.simd(simd::F64X2_PROMOTE);
                self.read_pair(d);
                self.asm.simd(simd::F64X2_NE);
                self.asm.simd(simd::ANY_TRUE);
                self.asm.op(op::I32_OR);
            }
        }
        self.asm.if_(Hint::Seldom, None);
        let indexed = op.0 >> 26 == 4;
        let gives = self.addresses(op, indexed, write.then_some(d));
        let takes = [d + FLOAT];
        self.lend(op.0, &gives, if write { &[] } else { &takes });
        self.asm.else_();
        self.asm.get(self.spare.place);
        if write {
            self.quantize(d, format);
        } else {
            self.unquantize(format);
            self.write_pair(d, true);
        }
        self.asm.end();
    }

    /// Numbers at the place on the stack become a pair.
    fn unquantize(&mut self, format: Format) {
        let ram = self.base;
        match (format.each(), format.one) {
            (0, true) => {
                self.asm.access(Access::I32Load8, ram, false);
                self.asm.simd(simd::I32X4_SPLAT);
            }
            (0, false) => {
                self.asm.access(Access::I32Load16, ram, false);
                self.asm.simd(simd::I16X8_SPLAT);
            }
            (1, true) => {
                self.asm.access(Access::I32Load16, ram, false);
                self.asm.simd(simd::I16X8_SPLAT);
                self.turn_lanes(2);
            }
            (1, false) => {
                self.asm.access(Access::Splat32, ram, false);
                self.turn_lanes(2);
            }
            (_, true) => {
                self.asm.access(Access::Splat32, ram, false);
                self.turn_lanes(4);
            }
            (_, false) => {
                self.asm.access(Access::Splat64, ram, false);
                self.turn_lanes(4);
            }
        }
        if !format.plain() {
            if format.each() == 0 {
                self.asm.simd(if format.signed() {
                    simd::I16X8_EXTEND_S
                } else {
                    simd::I16X8_EXTEND_U
                });
            }
            self.asm.simd(if format.signed() {
                simd::I32X4_EXTEND_S
            } else {
                simd::I32X4_EXTEND_U
            });
            self.asm.simd(simd::F32X4_CONVERT_S);
            self.scale(format);
        }
        self.asm.simd(simd::F64X2_PROMOTE);
        if format.one {
            self.asm.f64(1.0);
            self.asm.lane(simd::F64X2_REPLACE, 1);
        }
    }

    fn scale(&mut self, format: Format) {
        if format.exponent != 0 {
            self.asm.f32x4(format.scale());
            self.asm.simd(simd::F32X4_MUL);
        }
    }

    /// The pair in `s` becomes numbers at the place on the stack. Plain singles are in the
    /// variable `pair` already.
    fn quantize(&mut self, s: usize, format: Format) {
        if format.plain() {
            self.asm.get(self.spare.pair);
            self.turn_lanes(4);
        } else {
            self.read_pair(s);
            self.asm.simd(simd::F32X4_DEMOTE);
            self.scale(format);
            // Numbers over the limits stop there in every step; what is no number is 0.
            self.asm.simd(simd::I32X4_TRUNC_S);
            let vector = self.spare.pair;
            self.asm.tee(vector);
            self.asm.get(vector);
            self.asm.simd(if format.kind == 5 {
                simd::I16X8_NARROW_U
            } else {
                simd::I16X8_NARROW_S
            });
            if format.each() == 0 {
                self.asm.tee(vector);
                self.asm.get(vector);
                self.asm.simd(if format.signed() {
                    simd::I8X16_NARROW_S
                } else {
                    simd::I8X16_NARROW_U
                });
            } else {
                self.turn_lanes(2);
            }
        }
        self.store_lane(format.size());
    }
}
