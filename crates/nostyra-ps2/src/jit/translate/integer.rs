//! Integer instructions, loads and stores.

use super::block::{Moved, Translator};
use super::integers::{FPR, HI, HI1, LO, LO1, SHIFT, VF};
use super::names::VALUE;
use super::names::{Cond, ZR};
use crate::ee::op::Op;

const SIGNED: Moved = Moved::Integer { signed: true };
const PLAIN: Moved = Moved::Integer { signed: false };

impl Translator<'_> {
    /// Translates an instruction that is no branch. `false`: that is left to the
    /// interpreter, and nothing was written.
    pub fn translate(&mut self, op: Op) -> bool {
        let (rs, rt) = (op.rs() as u8, op.rt() as u8);
        match op.kind() {
            0 => return self.special(op),
            1 => return self.set_shift(op),
            8 | 9 => self.add_constant(rt, rs, op.simm()),
            10 | 11 => self.less_than_constant(op),
            12..=14 => self.logic_constant(op),
            15 => {
                let value = i64::from((op.uimm() << 16) as i32) as u64;
                self.regs.set_constant(&mut self.asm, rt, value);
            }
            17 => return self.floating(op),
            18 => return self.vector_unit(op),
            24 | 25 => {
                if rt != 0 {
                    let s = self.regs.read(&mut self.asm, rs);
                    let d = self.regs.write(&mut self.asm, rt);
                    let value = i64::from(op.simm() as i32);
                    self.asm.add_x_const(d, s, value, VALUE);
                }
            }
            28 => return self.media(op),
            32 => self.load(op, 0, true),
            33 => self.load(op, 1, true),
            35 => self.load(op, 2, true),
            36 => self.load(op, 0, false),
            37 => self.load(op, 1, false),
            39 => self.load(op, 2, false),
            55 => self.load(op, 3, false),
            30 => self.access(op, 4, false, Moved::Quad, |this| match rt {
                0 => super::vectors::V1,
                _ => this.regs.write_quad(&mut this.asm, rt),
            }),
            31 => self.access(op, 4, true, Moved::Quad, |this| {
                this.regs.read_quad(&mut this.asm, rt)
            }),
            40 | 41 | 43 | 63 => {
                let size = match op.kind() {
                    40 => 0,
                    41 => 1,
                    43 => 2,
                    _ => 3,
                };
                self.access(op, size, true, PLAIN, |this| {
                    if size == 3 {
                        this.regs.read(&mut this.asm, rt)
                    } else {
                        this.regs.read32(&mut this.asm, rt)
                    }
                });
            }
            // cache, pref
            47 | 51 => {}
            49 => self.access(op, 2, false, Moved::Single, |this| {
                this.regs.vectors.write(&mut this.asm, FPR + rt, 0)
            }),
            57 => self.access(op, 2, true, Moved::Single, |this| {
                this.regs.vectors.read(&mut this.asm, FPR + rt)
            }),
            54 => self.access(op, 4, false, Moved::Quad, |this| match rt {
                0 => super::vectors::V1,
                _ => this.regs.vectors.write(&mut this.asm, VF + rt, 0),
            }),
            62 => self.access(op, 4, true, Moved::Quad, |this| {
                this.regs.vectors.read(&mut this.asm, VF + rt)
            }),
            _ => return false,
        }
        true
    }

    fn load(&mut self, op: Op, size: usize, signed: bool) {
        let rt = op.rt() as u8;
        let moved = if signed { SIGNED } else { PLAIN };
        self.access(op, size, false, moved, |this| {
            if rt == 0 {
                return VALUE;
            }
            // Bytes and halves without a sign are numbers of 32 bits with sign 0.
            if signed || size < 2 {
                this.regs.write_signed(&mut this.asm, rt)
            } else {
                this.regs.write(&mut this.asm, rt)
            }
        });
    }

    /// Copies a value from one register to another.
    pub fn copy(&mut self, to: u8, from: u8) {
        if to == 0 || to == from {
            return;
        }
        if let Some(value) = self.regs.constant(from) {
            if to < 32 {
                return self.regs.set_constant(&mut self.asm, to, value);
            }
        }
        if self.regs.signed(from) {
            let s = self.regs.read32(&mut self.asm, from);
            let d = self.regs.write32(&mut self.asm, to);
            self.asm.mov(d, s);
        } else {
            let s = self.regs.read(&mut self.asm, from);
            let d = self.regs.write(&mut self.asm, to);
            self.asm.mov_x(d, s);
        }
    }

    fn add_constant(&mut self, rt: u8, rs: u8, value: u32) {
        if rt == 0 {
            return;
        }
        if let Some(s) = self.regs.constant(rs) {
            let sum = (s as u32).wrapping_add(value) as i32 as i64 as u64;
            return self.regs.set_constant(&mut self.asm, rt, sum);
        }
        let s = self.regs.read32(&mut self.asm, rs);
        let d = self.regs.write32(&mut self.asm, rt);
        self.asm.add_const(d, s, value, VALUE);
    }

    fn less_than_constant(&mut self, op: Op) {
        let (rs, rt) = (op.rs() as u8, op.rt() as u8);
        if rt == 0 {
            return;
        }
        let value = i64::from(op.simm() as i32);
        let signed = op.kind() == 10;
        if let Some(s) = self.regs.constant(rs) {
            let holds = if signed {
                (s as i64) < value
            } else {
                s < value as u64
            };
            return self.regs.set_constant(&mut self.asm, rt, u64::from(holds));
        }
        if self.regs.signed(rs) && value >= 0 {
            let s = self.regs.read32(&mut self.asm, rs);
            self.asm.cmp_const(s, value as u32, VALUE);
        } else {
            let s = self.regs.read(&mut self.asm, rs);
            self.asm.cmp_x_const(s, value, VALUE);
        }
        let d = self.regs.write_signed(&mut self.asm, rt);
        self.asm.cset(d, if signed { Cond::Lt } else { Cond::Lo });
    }

    fn logic_constant(&mut self, op: Op) {
        let (rs, rt) = (op.rs() as u8, op.rt() as u8);
        let value = op.uimm();
        if rt == 0 {
            return;
        }
        if let Some(s) = self.regs.constant(rs) {
            let result = match op.kind() {
                12 => s & u64::from(value),
                13 => s | u64::from(value),
                _ => s ^ u64::from(value),
            };
            return self.regs.set_constant(&mut self.asm, rt, result);
        }
        if op.kind() == 12 {
            let s = self.regs.read32(&mut self.asm, rs);
            let d = self.regs.write_signed(&mut self.asm, rt);
            return self.asm.and_const(d, s, value, VALUE);
        }
        if value == 0 {
            return self.copy(rt, rs);
        }
        let signed = self.regs.signed(rs);
        let s = self.regs.read(&mut self.asm, rs);
        let d = if signed {
            self.regs.write_signed(&mut self.asm, rt)
        } else {
            self.regs.write(&mut self.asm, rt)
        };
        if op.kind() == 13 {
            self.asm.orr_x_const(d, s, u64::from(value), VALUE);
        } else {
            self.asm.eor_x_const(d, s, u64::from(value), VALUE);
        }
    }

    fn special(&mut self, op: Op) -> bool {
        let (rs, rt, rd) = (op.rs() as u8, op.rt() as u8, op.rd() as u8);
        match op.function() {
            // sync, and traps, which nothing here takes
            15 | 48..=52 | 54 => return true,
            16 => self.copy(rd, HI),
            17 => self.copy(HI, rs),
            18 => self.copy(rd, LO),
            19 => self.copy(LO, rs),
            24..=27 => self.multiply(op, HI, LO),
            40 if rd == 0 => {}
            40 => {
                let s = self.regs.read32(&mut self.asm, SHIFT);
                let d = self.regs.write_signed(&mut self.asm, rd);
                self.asm.mov(d, s);
            }
            41 => {
                let s = self.regs.read32(&mut self.asm, rs);
                let d = self.regs.write32(&mut self.asm, SHIFT);
                self.asm.and_const(d, s, 15, VALUE);
                self.shift = self.regs.constant(rs).map(|value| value as u32 & 15);
            }
            0..=11 | 20..=23 | 32..=47 | 56..=63 => {
                if rd != 0 {
                    return self.arithmetic(op, rs, rt, rd);
                }
            }
            _ => return false,
        }
        true
    }

    fn arithmetic(&mut self, op: Op, rs: u8, rt: u8, rd: u8) -> bool {
        let sa = op.sa();
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        match op.function() {
            // The usual ways to copy a register.
            33 | 45 | 37 if rt == 0 && (op.function() != 33 || regs.signed(rs)) => {
                self.copy(rd, rs);
            }
            45 | 37 if rs == 0 => self.copy(rd, rt),
            0 | 2 | 3 => {
                let t = regs.read32(asm, rt);
                let d = regs.write32(asm, rd);
                match op.function() {
                    _ if sa == 0 => asm.mov(d, t),
                    0 => asm.lsl_const(d, t, sa),
                    2 => asm.lsr_const(d, t, sa),
                    _ => asm.asr_const(d, t, sa),
                }
            }
            4 | 6 | 7 => {
                let (s, t) = (regs.read32(asm, rs), regs.read32(asm, rt));
                let d = regs.write32(asm, rd);
                match op.function() {
                    4 => asm.lsl(d, t, s),
                    6 => asm.lsr(d, t, s),
                    _ => asm.asr(d, t, s),
                }
            }
            10 | 11 => {
                let (s, t) = (regs.read(asm, rs), regs.read(asm, rt));
                let old = regs.read(asm, rd);
                asm.cmp_x_zero(t);
                let d = regs.write(asm, rd);
                let cond = if op.function() == 10 {
                    Cond::Eq
                } else {
                    Cond::Ne
                };
                asm.csel_x(d, s, old, cond);
            }
            20 | 22 | 23 => {
                let (s, t) = (regs.read32(asm, rs), regs.read(asm, rt));
                let d = regs.write(asm, rd);
                match op.function() {
                    20 => asm.lsl_x(d, t, s),
                    22 => asm.lsr_x(d, t, s),
                    _ => asm.asr_x(d, t, s),
                }
            }
            32..=35 => {
                let (s, t) = (regs.read32(asm, rs), regs.read32(asm, rt));
                let d = regs.write32(asm, rd);
                if op.function() < 34 {
                    asm.add(d, s, t);
                } else {
                    asm.sub(d, s, t);
                }
            }
            36..=39 => {
                let short = regs.signed(rs) && regs.signed(rt);
                if short {
                    let (s, t) = (regs.read32(asm, rs), regs.read32(asm, rt));
                    let d = regs.write32(asm, rd);
                    match op.function() {
                        36 => asm.and(d, s, t),
                        37 => asm.orr(d, s, t),
                        38 => asm.eor(d, s, t),
                        _ => {
                            asm.orr(d, s, t);
                            asm.orn(d, ZR, d);
                        }
                    }
                } else {
                    let (s, t) = (regs.read(asm, rs), regs.read(asm, rt));
                    let d = regs.write(asm, rd);
                    match op.function() {
                        36 => asm.and_x(d, s, t),
                        37 => asm.orr_x(d, s, t),
                        38 => asm.eor_x(d, s, t),
                        _ => {
                            asm.orr_x(d, s, t);
                            asm.orn_x(d, ZR, d);
                        }
                    }
                }
            }
            42 | 43 => {
                self.compare(rs, rt);
                let d = self.regs.write_signed(&mut self.asm, rd);
                let signed = op.function() == 42;
                self.asm.cset(d, if signed { Cond::Lt } else { Cond::Lo });
            }
            44..=47 => {
                let (s, t) = (regs.read(asm, rs), regs.read(asm, rt));
                let d = regs.write(asm, rd);
                if op.function() < 46 {
                    asm.add_x(d, s, t);
                } else {
                    asm.sub_x(d, s, t);
                }
            }
            56 | 58 | 59 | 60 | 62 | 63 => {
                let by = sa + if op.function() >= 60 { 32 } else { 0 };
                let t = regs.read(asm, rt);
                let arithmetic = op.function() & 3 == 3;
                let d = if arithmetic && by >= 32 {
                    regs.write_signed(asm, rd)
                } else {
                    regs.write(asm, rd)
                };
                match op.function() {
                    _ if by == 0 => asm.mov_x(d, t),
                    56 | 60 => asm.lsl_x_const(d, t, by),
                    58 | 62 => asm.lsr_x_const(d, t, by),
                    _ => asm.asr_x_const(d, t, by),
                }
            }
            _ => return false,
        }
        true
    }

    /// `mult`, `multu`, `div`, `divu` of the unit whose results go to `hi` and `lo`.
    pub fn multiply(&mut self, op: Op, hi: u8, lo: u8) {
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let s = regs.read32(asm, op.rs() as u8);
        let t = regs.read32(asm, op.rt() as u8);
        match op.function() {
            24 | 25 => {
                if op.function() == 24 {
                    asm.smull(VALUE, s, t);
                } else {
                    asm.umull(VALUE, s, t);
                }
                self.product(op, hi, lo);
            }
            function => {
                let signed = function == 26;
                if signed {
                    asm.sdiv(0, s, t);
                } else {
                    asm.udiv(0, s, t);
                }
                // The rest; without a divisor that is the dividend, as it should be.
                asm.msub(1, 0, t, s);
                let fine = asm.cbnz(t);
                if signed {
                    // 1 for a negative dividend, or else -1.
                    asm.asr_const(0, s, 31);
                    asm.lsl_const(0, 0, 1);
                    asm.set(VALUE, u32::MAX);
                    asm.sub(0, VALUE, 0);
                } else {
                    asm.set(0, u32::MAX);
                }
                asm.fill_here(fine);
                let l = regs.write32(asm, lo);
                asm.mov(l, 0);
                let h = regs.write32(asm, hi);
                asm.mov(h, 1);
            }
        }
    }

    /// Puts the 64 bits in `VALUE` into `hi` and `lo`, and the lower ones into `rd`.
    fn product(&mut self, op: Op, hi: u8, lo: u8) {
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let l = regs.write32(asm, lo);
        asm.mov(l, VALUE);
        let h = regs.write_signed(asm, hi);
        asm.asr_x_const(h, VALUE, 32);
        if op.rd() != 0 {
            let d = regs.write32(asm, op.rd() as u8);
            asm.mov(d, VALUE);
        }
    }

    /// `madd`, `maddu` and the same for the second unit.
    pub fn multiply_add(&mut self, op: Op) {
        let (hi, lo) = if op.function() >= 32 {
            (HI1, LO1)
        } else {
            (HI, LO)
        };
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let s = regs.read32(asm, op.rs() as u8);
        let t = regs.read32(asm, op.rt() as u8);
        let l = regs.read32(asm, lo);
        asm.mov(0, l);
        let h = regs.read32(asm, hi);
        asm.orr_x_shifted(0, 0, h, 32);
        if op.function() & 1 == 0 {
            asm.smull(VALUE, s, t);
        } else {
            asm.umull(VALUE, s, t);
        }
        asm.add_x(VALUE, VALUE, 0);
        self.product(op, hi, lo);
    }

    /// `mtsab`, `mtsah`.
    fn set_shift(&mut self, op: Op) -> bool {
        let halves = match op.rt() {
            24 => false,
            25 => true,
            _ => return false,
        };
        let value = |s: u32| {
            if halves {
                (s ^ op.uimm()) << 1 & 14
            } else {
                (s ^ op.uimm()) & 15
            }
        };
        let rs = op.rs() as u8;
        if let Some(s) = self.regs.constant(rs) {
            let value = value(s as u32);
            let d = self.regs.write32(&mut self.asm, SHIFT);
            self.asm.set(d, value);
            self.shift = Some(value);
            return true;
        }
        self.shift = None;
        let s = self.regs.read32(&mut self.asm, rs);
        let d = self.regs.write32(&mut self.asm, SHIFT);
        self.asm.set(VALUE, op.uimm());
        self.asm.eor(d, s, VALUE);
        if halves {
            self.asm.ubfiz(d, d, 1, 3);
        } else {
            self.asm.and_const(d, d, 15, VALUE);
        }
        true
    }
}
