//! The upper instructions of the vector units, for programs of the units and for the main
//! processor's own use of the first one. See `vu::upper`.

use super::names::{Lanes::Words, Reg, ZR};
use super::vectors::{hold, Vectors, HIGHEST, V0, V1, V2, V3};
use crate::jit::machine::asm::Asm;
use crate::jit::machine::ORDERS_ZEROS;
use crate::vu::pair::Word;

/// How the registers of a unit are called in `Vectors`, and where Q and I are.
pub struct Names {
    pub vf: u8,
    pub acc: u8,
}

/// What a calculation gave: all four fields of it, before they went anywhere.
pub struct Result {
    pub reg: Reg,
    pub fields: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Add,
    Subtract,
    MultiplyAdd,
    MultiplySubtract,
    Larger,
    Smaller,
    Multiply,
    Outer,
    OuterSubtract,
    FromInteger,
    ToInteger,
    Absolute,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Second {
    Whole,
    One,
    Q,
    I,
}

/// What an upper instruction calculates; `None`: nothing.
pub fn kind(op: Word) -> Option<(Kind, Second)> {
    use Kind::*;
    let number = op.number();
    let second = match number {
        0..=27 | 64..=79 | 88..=91 => Second::One,
        28 | 32 | 33 | 36 | 37 | 92 | 96 | 97 | 100 | 101 => Second::Q,
        29..=31 | 34 | 35 | 38 | 39 | 94 | 98 | 99 | 102 | 103 => Second::I,
        _ => Second::Whole,
    };
    let kind = match number {
        0..=3 | 32 | 34 | 40 | 64..=67 | 96 | 98 | 104 => Add,
        4..=7 | 36 | 38 | 44 | 68..=71 | 100 | 102 | 108 => Subtract,
        8..=11 | 33 | 35 | 41 | 72..=75 | 97 | 99 | 105 => MultiplyAdd,
        12..=15 | 37 | 39 | 45 | 76..=79 | 101 | 103 | 109 => MultiplySubtract,
        16..=19 | 29 | 43 => Larger,
        20..=23 | 31 | 47 => Smaller,
        24..=28 | 30 | 42 | 88..=92 | 94 | 106 => Multiply,
        110 => Outer,
        46 => OuterSubtract,
        80..=83 => FromInteger,
        84..=87 => ToInteger,
        93 => Absolute,
        _ => return None,
    };
    Some((kind, second))
}

/// Which words of a register the fields mean, x being the lowest bit.
pub fn words(fields: u32) -> u8 {
    (0..4).fold(0, |all, i| all | (fields as u8 >> (3 - i) & 1) << i)
}

/// Reads a register of the unit; what register 0 holds is known.
fn known(asm: &mut Asm, regs: &mut Vectors, names: &Names, number: usize) -> u8 {
    let key = names.vf + number as u8;
    if number == 0 && regs.clean(key) == 0 {
        regs.read(asm, key);
        regs.set_clean(key, 15);
    }
    key
}

/// Does the calculation and writes its result. `scalar` gives a register with Q or I in
/// its lowest word, and whether that is surely a number in range.
pub fn calculate(
    asm: &mut Asm,
    regs: &mut Vectors,
    names: &Names,
    op: Word,
    scalar: &mut dyn FnMut(&mut Asm, Second) -> (Reg, bool),
) -> Option<Result> {
    use Kind::*;
    let (kind, second) = kind(op)?;
    let fields = op.fields();
    let wanted = words(fields);
    let number = op.number();
    // Where the result goes.
    let accumulator = number >= 64 && !matches!(number, 80..=87 | 93);
    let goal = if accumulator {
        Some(names.acc)
    } else {
        let to = if number < 64 { op.fd() } else { op.ft() };
        (to != 0).then_some(names.vf + to as u8)
    };
    let s = known(asm, regs, names, op.fs());
    let whole = fields == 15 && goal.is_some();
    let mut clean = 15;

    // The operands, before the register for the result is taken.
    let raw = matches!(kind, Larger | Smaller | Absolute | FromInteger);
    let outer = matches!(kind, Outer | OuterSubtract);
    let a = if raw {
        regs.read(asm, s)
    } else if outer {
        regs.operand(asm, s, 7, V0)
    } else {
        regs.operand(asm, s, wanted, V0)
    };
    let a_clean = regs.clean(s);
    let alone = matches!(kind, Absolute | FromInteger | ToInteger);
    // The second one: a register, the word of it that counts for all, whether in range.
    let (b, word, b_clean) = if alone {
        (a, None, 0)
    } else {
        match second {
            Second::Q | Second::I => {
                let (reg, is_clean) = scalar(asm, second);
                if is_clean || raw {
                    (reg, Some(0), if is_clean { 15 } else { 0 })
                } else {
                    hold(asm, V1, reg);
                    (V1, Some(0), 15)
                }
            }
            _ => {
                let t = known(asm, regs, names, op.ft());
                let word = (second == Second::One).then_some(op.one() as u32);
                let needed = match (word, outer) {
                    (Some(word), _) => 1 << word,
                    (_, true) => 7,
                    _ => wanted,
                };
                let is_clean = if regs.clean(t) & needed == needed {
                    15
                } else {
                    0
                };
                let reg = if raw {
                    regs.read(asm, t)
                } else {
                    regs.operand(asm, t, needed, V1)
                };
                (reg, word, is_clean)
            }
        }
    };
    let acc = if matches!(kind, MultiplyAdd | MultiplySubtract | OuterSubtract) {
        regs.operand(asm, names.acc, wanted, V3)
    } else {
        ZR
    };
    let to = match goal {
        Some(key) if whole => regs.write(asm, key, 0),
        _ => V0,
    };
    // One word for all four, where an instruction cannot say so.
    let spread = |asm: &mut Asm, b: Reg| match word {
        Some(word) => {
            asm.dup(V1, b, word);
            V1
        }
        None => b,
    };
    let product = |asm: &mut Asm, to: Reg| match word {
        Some(word) => asm.fmul_one(to, a, b, word),
        None => asm.fmul(to, a, b),
    };
    match kind {
        Add => {
            let b = spread(asm, b);
            asm.fadd(to, a, b);
        }
        Subtract => {
            let b = spread(asm, b);
            asm.fsub(to, a, b);
        }
        Multiply => product(asm, to),
        MultiplyAdd => {
            product(asm, V2);
            asm.fadd(to, acc, V2);
        }
        MultiplySubtract => {
            product(asm, V2);
            asm.fsub(to, acc, V2);
        }
        Larger | Smaller => {
            let b = spread(asm, b);
            let both = ORDERS_ZEROS && a_clean & wanted == wanted && b_clean == 15;
            if both {
                if kind == Larger {
                    asm.fmax(to, a, b);
                } else {
                    asm.fmin(to, a, b);
                }
            } else {
                clean = 0;
                by_bits(asm, kind == Larger, a, b);
                asm.mov_q(to, V2);
            }
        }
        Outer | OuterSubtract => {
            // y, z, x of the one and z, x, y of the other.
            asm.ext(V2, a, a, 4);
            asm.ins(V2, 2, a, 0);
            let (x, y) = (0, 1);
            if b == V1 {
                // Turned in place by way of the register that is free now.
                asm.ext(V0, b, b, 8);
                asm.ins(V0, 1, b, x);
                asm.ins(V0, 2, b, y);
                asm.fmul(V2, V2, V0);
            } else {
                asm.ext(V1, b, b, 8);
                asm.ins(V1, 1, b, x);
                asm.ins(V1, 2, b, y);
                asm.fmul(V2, V2, V1);
            }
            asm.ins_w(V2, 3, ZR);
            if kind == Outer {
                asm.mov_q(to, V2);
            } else {
                asm.fsub(to, acc, V2);
            }
        }
        FromInteger => match shift(op) {
            0 => asm.scvtf(to, a),
            by => asm.scvtf_by(to, a, by),
        },
        ToInteger => {
            clean = 0;
            match shift(op) {
                0 => asm.fcvtzs(to, a),
                by => asm.fcvtzs_by(to, a, by),
            }
        }
        Absolute => {
            clean = a_clean;
            asm.fabs(to, a);
        }
    }
    if let Some(key) = goal {
        if whole {
            regs.set_clean(key, clean);
        } else {
            merge(asm, regs, key, to, wanted, clean);
        }
    }
    Some(Result { reg: to, fields })
}

fn shift(op: Word) -> u32 {
    [0, 4, 12, 15][op.one()]
}

/// The larger or smaller ones by bits alone, into V2; V0 and V3 are used on the way.
/// Among two negative numbers the order of the bits is the wrong way round.
fn by_bits(asm: &mut Asm, larger: bool, a: Reg, b: Reg) {
    asm.and_q(V2, a, b);
    asm.sshr(Words, V2, V2, 31);
    asm.smax(Words, V3, a, b);
    asm.smin(Words, V0, a, b);
    if larger {
        asm.bsl(V2, V0, V3);
    } else {
        asm.bsl(V2, V3, V0);
    }
}

/// The same for two single numbers.
pub fn single_by_bits(asm: &mut Asm, larger: bool, a: Reg, b: Reg) -> Reg {
    by_bits(asm, larger, a, b);
    V2
}

/// Puts some words of `from` into the register `key`. `from` stays.
pub fn merge(asm: &mut Asm, regs: &mut Vectors, key: u8, from: Reg, wanted: u8, clean: u8) {
    if wanted == 0 {
        return;
    }
    if wanted == 15 {
        let to = regs.write(asm, key, clean);
        return asm.mov_q(to, from);
    }
    let to = regs.change(asm, key);
    let known = regs.clean(key) & !wanted | clean & wanted;
    match wanted {
        0b0011 => asm.ins_d(to, 0, from, 0),
        0b1100 => asm.ins_d(to, 1, from, 1),
        _ => {
            for word in (0..4).filter(|word| wanted >> word & 1 != 0) {
                asm.ins(to, word, from, word);
            }
        }
    }
    regs.set_clean(key, known);
}

/// A copy of a result, in V1 at most, in which the words that were not calculated are a
/// positive number, so that they set no flag.
pub fn only_calculated(asm: &mut Asm, result: &Result) -> Reg {
    let wanted = words(result.fields);
    match wanted.count_ones() {
        4 => return result.reg,
        0 => asm.mov_q(V1, HIGHEST),
        1 | 2 => {
            asm.mov_q(V1, HIGHEST);
            for word in (0..4).filter(|word| wanted >> word & 1 != 0) {
                asm.ins(V1, word, result.reg, word);
            }
        }
        _ => {
            asm.mov_q(V1, result.reg);
            let other = (!wanted).trailing_zeros();
            asm.ins(V1, other, HIGHEST, other);
        }
    }
    V1
}
