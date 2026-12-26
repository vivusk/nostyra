//! From opcodes to [`Op`]s.

use crate::memory::{OPS, RAM, RAM_START};
use crate::op::{kind as k, Op, NOWHERE};

/// Whether the instruction sets a prefix for the next one of the vector unit.
pub fn is_prefix(opcode: u32) -> bool {
    opcode >> 26 == 0x37 && opcode >> 24 & 3 != 3
}

/// Whether the vector unit runs it, and so uses up a prefix.
pub fn is_vector(opcode: u32) -> bool {
    matches!(opcode >> 26, 0x18 | 0x19 | 0x1B | 0x34 | 0x3C) || (opcode >> 26 == 0x37)
}

/// A register that is written.
fn to(register: u32) -> u32 {
    if register == 0 {
        NOWHERE
    } else {
        register
    }
}

struct Fields(u32);

impl Fields {
    fn s(&self) -> u32 {
        self.0 >> 21 & 31
    }
    fn t(&self) -> u32 {
        self.0 >> 16 & 31
    }
    fn d(&self) -> u32 {
        self.0 >> 11 & 31
    }
    fn shift(&self) -> u32 {
        self.0 >> 6 & 31
    }
    fn signed(&self) -> i32 {
        i32::from(self.0 as i16)
    }
    fn unsigned(&self) -> i32 {
        (self.0 & 0xFFFF) as i32
    }
}

const NOP: Op = Op::new(k::Nop, 0, 0, 0, 0);

/// Decodes an instruction; `has_prefix` says that one of the vector unit is changed by the
/// instruction before it. Jumps are [`k::Slot`] here: [`jump`] knows better ones.
pub fn decode(opcode: u32, has_prefix: bool) -> Op {
    let raw = |kind| Op::wide(kind, 0, opcode);
    let f = Fields(opcode);
    let immediate = |kind, number| {
        if f.t() == 0 {
            NOP
        } else {
            Op::new(kind, f.t(), f.s(), 0, number)
        }
    };
    let load = |kind| immediate(kind, f.signed());
    let store = |kind| Op::new(kind, 0, f.s(), f.t(), f.signed());
    match opcode >> 26 {
        0x00 => special(opcode),
        0x01..=0x07 | 0x14..=0x17 => raw(k::Slot),
        0x08 | 0x09 if f.s() == 0 && f.t() != 0 => Op::wide(k::Const, f.t(), f.signed() as u32),
        0x08 | 0x09 if f.signed() == 0 => immediate(k::Move, 0),
        0x08 | 0x09 => immediate(k::Addiu, f.signed()),
        0x0A => immediate(k::Slti, f.signed()),
        0x0B => immediate(k::Sltiu, f.signed()),
        0x0C => immediate(k::Andi, f.unsigned()),
        0x0D if f.s() == 0 && f.t() != 0 => Op::wide(k::Const, f.t(), f.unsigned() as u32),
        0x0D => immediate(k::Ori, f.unsigned()),
        0x0E => immediate(k::Xori, f.unsigned()),
        0x0F if f.t() == 0 => NOP,
        0x0F => Op::wide(k::Const, f.t(), opcode << 16),
        0x11 => float(opcode),
        0x12 => match f.s() {
            3 if opcode & 0x80 == 0 && f.t() != 0 => {
                Op::vector(k::Mfv, [f.t(), opcode & 127, 0], 1, 0)
            }
            7 if opcode & 0x80 == 0 => Op::vector(k::Mtv, [opcode & 127, f.t(), 0], 1, 0),
            3 | 7 => raw(k::Vfpu),
            8..=11 => raw(k::Slot),
            _ => raw(k::Illegal),
        },
        0x18 | 0x19 | 0x1B | 0x34 | 0x37 | 0x3C => vector(opcode, has_prefix),
        0x1F => special3(opcode),
        0x20 => load(k::Lb),
        0x21 => load(k::Lh),
        0x22 => load(k::Lwl),
        0x23 => load(k::Lw),
        0x24 => load(k::Lbu),
        0x25 => load(k::Lhu),
        0x26 => load(k::Lwr),
        0x28 => store(k::Sb),
        0x29 => store(k::Sh),
        0x2A => store(k::Swl),
        0x2B => store(k::Sw),
        0x2E => store(k::Swr),
        0x2F => raw(k::Cache),
        0x30 => load(k::Ll),
        // Writes a register, too.
        0x38 => Op::new(k::Sc, to(f.t()), f.s(), f.t(), f.signed()),
        0x31 => Op::new(k::Lwc1, f.t(), f.s(), 0, f.signed()),
        0x39 => store(k::Swc1),
        0x32 | 0x3A => {
            let register = f.t() | (opcode & 3) << 5;
            let kind = if opcode >> 26 == 0x32 { k::LvS } else { k::SvS };
            Op::vector(kind, [register, f.s(), 0], 1, f.signed() & !3)
        }
        0x36 | 0x3E => {
            let register = f.t() | (opcode & 1) << 5;
            let kind = if opcode >> 26 == 0x36 { k::LvQ } else { k::SvQ };
            Op::vector(kind, [register, f.s(), 0], 4, f.signed() & !3)
        }
        // Parts of vectors, and the pipeline.
        0x35 | 0x3D => raw(k::Vfpu),
        0x3F => NOP,
        _ => raw(k::Illegal),
    }
}

fn special(opcode: u32) -> Op {
    let f = Fields(opcode);
    let (d, s, t) = (f.d(), f.s(), f.t());
    let function = opcode & 63;
    let raw = |kind| Op::wide(kind, 0, opcode);
    match function {
        0x08 | 0x09 => return raw(k::Slot),
        0x0C => return Op::wide(k::Syscall, 0, opcode >> 6 & 0xF_FFFF),
        0x0D => return raw(k::Illegal),
        0x0F => return NOP,
        0x11 => return Op::new(k::Move, 33, s, 0, 0),
        0x13 => return Op::new(k::Move, 34, s, 0, 0),
        0x18 => return Op::new(k::Mult, 0, s, t, 0),
        0x19 => return Op::new(k::Multu, 0, s, t, 0),
        0x1A => return Op::new(k::Div, 0, s, t, 0),
        0x1B => return Op::new(k::Divu, 0, s, t, 0),
        0x1C => return Op::new(k::Madd, 0, s, t, 0),
        0x1D => return Op::new(k::Maddu, 0, s, t, 0),
        0x2E => return Op::new(k::Msub, 0, s, t, 0),
        0x2F => return Op::new(k::Msubu, 0, s, t, 0),
        _ => {}
    }
    if d == 0 {
        return NOP;
    }
    let calculate = |kind| Op::new(kind, d, s, t, 0);
    let shift = |kind| Op::new(kind, d, t, 0, f.shift() as i32);
    let shift_by = |kind| Op::new(kind, d, t, s, 0);
    let copy = |from| {
        if from == 0 {
            Op::wide(k::Const, d, 0)
        } else {
            Op::new(k::Move, d, from, 0, 0)
        }
    };
    match function {
        0x00 if f.shift() == 0 => copy(t),
        0x00 => shift(k::Sll),
        0x02 if s & 1 != 0 => shift(k::Rotr),
        0x02 => shift(k::Srl),
        0x03 => shift(k::Sra),
        0x04 => shift_by(k::Sllv),
        0x06 if f.shift() & 1 != 0 => shift_by(k::Rotrv),
        0x06 => shift_by(k::Srlv),
        0x07 => shift_by(k::Srav),
        0x0A => calculate(k::Movz),
        0x0B => calculate(k::Movn),
        0x10 => Op::new(k::Move, d, 33, 0, 0),
        0x12 => Op::new(k::Move, d, 34, 0, 0),
        0x16 => calculate(k::Clz),
        0x17 => calculate(k::Clo),
        0x20 | 0x21 | 0x25 if t == 0 => copy(s),
        0x20 | 0x21 | 0x25 if s == 0 => copy(t),
        0x20 | 0x21 => calculate(k::Addu),
        0x22 | 0x23 => calculate(k::Subu),
        0x24 => calculate(k::And),
        0x25 => calculate(k::Or),
        0x26 => calculate(k::Xor),
        0x27 => calculate(k::Nor),
        0x2A => calculate(k::Slt),
        0x2B => calculate(k::Sltu),
        0x2C => calculate(k::Max),
        0x2D => calculate(k::Min),
        _ => raw(k::Illegal),
    }
}

fn special3(opcode: u32) -> Op {
    let f = Fields(opcode);
    let (d, s, t) = (f.d(), f.s(), f.t());
    let number = (f.shift() | f.d() << 5) as i32;
    match opcode & 63 {
        0x00 if t == 0 => NOP,
        0x00 => Op::new(k::Ext, t, s, 0, number),
        0x04 if t == 0 => NOP,
        0x04 => Op::new(k::Ins, t, s, 0, number),
        0x20 if d == 0 => NOP,
        0x20 => {
            let kind = match f.shift() {
                0x02 => k::Wsbh,
                0x03 => k::Wsbw,
                0x10 => k::Seb,
                0x14 => k::Bitrev,
                0x18 => k::Seh,
                _ => return Op::wide(k::Illegal, 0, opcode),
            };
            Op::new(kind, d, t, 0, 0)
        }
        _ => Op::wide(k::Illegal, 0, opcode),
    }
}

fn float(opcode: u32) -> Op {
    let f = Fields(opcode);
    // The fields have other names here: ft, fs, fd.
    let (t, s, d) = (f.t(), f.d(), f.shift());
    let illegal = Op::wide(k::Illegal, 0, opcode);
    let kind = match (f.s(), opcode & 63) {
        (0, _) => {
            return if t == 0 {
                NOP
            } else {
                Op::new(k::Mfc1, t, s, 0, 0)
            }
        }
        (2, _) => {
            return if t == 0 {
                NOP
            } else {
                Op::new(k::Cfc1, t, s, 0, 0)
            }
        }
        (4, _) => return Op::new(k::Mtc1, s, t, 0, 0),
        (6, _) => return Op::new(k::Ctc1, s, t, 0, 0),
        (8, _) => return Op::wide(k::Slot, 0, opcode),
        (16, 0x00) => k::FaddS,
        (16, 0x01) => k::FsubS,
        (16, 0x02) => k::FmulS,
        (16, 0x03) => k::FdivS,
        (16, 0x04) => k::FsqrtS,
        (16, 0x05) => k::FabsS,
        (16, 0x06) => k::FmovS,
        (16, 0x07) => k::FnegS,
        (16, 0x0C) => k::RoundW,
        (16, 0x0D) => k::TruncW,
        (16, 0x0E) => k::CeilW,
        (16, 0x0F) => k::FloorW,
        (16, 0x24) => k::CvtW,
        (16, 0x30..) => return Op::new(k::Fcmp, 0, s, t, (opcode & 15) as i32),
        (20, 0x20) => k::CvtS,
        _ => return illegal,
    };
    Op::new(kind, d, s, t, 0)
}

/// The most common instructions of the vector unit have kinds of their own; all others, and
/// those with a prefix, are taken apart when they run.
fn vector(opcode: u32, has_prefix: bool) -> Op {
    let raw = Op::wide(k::Vfpu, 0, opcode);
    let registers = [opcode & 127, opcode >> 8 & 127, opcode >> 16 & 127];
    let size = (opcode >> 7 & 1) + (opcode >> 15 & 1) * 2 + 1;
    if has_prefix {
        return raw;
    }
    let kind = match (opcode >> 26, opcode >> 23 & 7) {
        (0x18, 0) => k::Vadd,
        (0x18, 1) => k::Vsub,
        (0x19, 0) => k::Vmul,
        (0x19, 1) if size > 1 => k::Vdot,
        (0x19, 2) if size > 1 => k::Vscl,
        (0x34, 0) => match opcode >> 16 & 127 {
            0 => return Op::vector(k::Vmov, [registers[0], registers[1], 0], size, 0),
            6 => return Op::vector(k::Vzero, [registers[0], 0, 0], size, 0),
            _ => return raw,
        },
        (0x3C, 0) if size == 4 => k::Vmmul4,
        (0x3C, 3) if size == 4 => k::Vtfm4,
        (0x3C, 3) if size == 3 => k::Vhtfm4,
        (0x3C, 2) if size == 3 => k::Vtfm3,
        _ => return raw,
    };
    Op::vector(kind, registers, size, 0)
}

/// What a jump needs to know of the instruction behind it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Behind {
    /// It does nothing.
    Nothing,
    /// It may run before the jump.
    First,
    /// The jump has to run it by itself.
    Slot,
}

/// A jump at place `at`, if there is a better kind for it than [`k::Slot`].
pub fn jump(opcode: u32, behind: u32, at: usize) -> Option<(Op, Behind)> {
    let f = Fields(opcode);
    let (s, t) = (f.s(), f.t());
    let distance = f.signed();
    let branch = |kind, s, t| Op::new(kind, 0, s, t, distance);
    let (op, reads) = match opcode >> 26 {
        0 if opcode & 63 == 8 => (Op::new(k::Jr, 0, s, 0, 0), [s, 0]),
        0 if opcode & 63 == 9 && f.d() != 0 => (Op::new(k::Jalr, f.d(), s, 0, 0), [s, f.d()]),
        1 if t == 0 => (branch(k::Bltz, s, 0), [s, 0]),
        1 if t == 1 => (branch(k::Bgez, s, 0), [s, 0]),
        2 | 3 => {
            // The upper four bits are those of the place, which is in main memory.
            let target = ((opcode & 0x3FF_FFFF) << 2).wrapping_sub(RAM_START);
            if target as usize >= RAM {
                return None;
            }
            let is_call = opcode >> 26 == 3;
            let kind = if is_call { k::Jal } else { k::J };
            (
                Op::wide(kind, 0, target / 4),
                [if is_call { 31 } else { 0 }, 0],
            )
        }
        // "b" is a comparison of a register with itself.
        4 if s == t => {
            let target = (at + 1).wrapping_add_signed(distance as isize) & (OPS - 1);
            (Op::wide(k::J, 0, target as u32), [0, 0])
        }
        4 if t == 0 => (branch(k::Beqz, s, 0), [s, 0]),
        5 if t == 0 => (branch(k::Bnez, s, 0), [s, 0]),
        4 => (branch(k::Beq, s, t), [s, t]),
        5 => (branch(k::Bne, s, t), [s, t]),
        6 => (branch(k::Blez, s, 0), [s, 0]),
        7 => (branch(k::Bgtz, s, 0), [s, 0]),
        0x11 if s == 8 && t < 2 => {
            let kind = if t == 0 { k::Bc1f } else { k::Bc1t };
            // The comparison could be behind it.
            let slot = decode(behind, false).kind();
            if slot == k::Fcmp || slot == k::Ctc1 {
                return None;
            }
            (branch(kind, 0, 0), [0, 0])
        }
        _ => return None,
    };
    let slot = decode(behind, false);
    if slot.kind() == k::Nop {
        return Some((op, Behind::Nothing));
    }
    let is_apart = matches!(
        slot.kind(),
        k::Slot | k::Syscall | k::Illegal | k::Cache | k::Vfpu
    );
    let writes = written(slot);
    let uses_link = |register: u32| {
        // A call sets this register before the instruction behind it runs.
        let is_call = matches!(op.kind(), k::Jal | k::Jalr);
        is_call && register != 0 && reads_register(slot, register)
    };
    let conflicts = reads
        .iter()
        .any(|&register| register != 0 && (writes == Some(register) || uses_link(register)));
    if is_apart || conflicts || is_vector(behind) {
        return Some((op, Behind::Slot));
    }
    Some((op, Behind::First))
}

/// The register that an instruction changes, but for HI and LO, which no jump reads.
fn written(op: Op) -> Option<u32> {
    match op.kind() {
        k::Mfv => Some(op.vd() as u32),
        k::Const..=k::Bitrev | k::Lb..=k::Ll | k::Sc | k::Mfc1 | k::Cfc1 => Some(op.d() as u32),
        _ => None,
    }
}

/// Whether an instruction may look at a register. Says yes too often rather than too rarely.
fn reads_register(op: Op, register: u32) -> bool {
    let register = register as usize;
    match op.kind() {
        k::Nop | k::Const => false,
        k::LvS | k::LvQ | k::SvS | k::SvQ | k::Mtv | k::Mfv => op.vs() == register,
        // These change only a part of it.
        k::Ins | k::Movz | k::Movn | k::Lwl | k::Lwr if op.d() == register => true,
        _ => op.s() == register || op.t() == register,
    }
}
