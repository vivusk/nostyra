//! Decoded instructions of the RSP.

/// Writes to register 0 go here.
const NOWHERE: u8 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Undecoded,
    Nop,
    Set,
    AddImm,
    SltImm,
    SltuImm,
    AndImm,
    OrImm,
    XorImm,
    Add,
    Sub,
    And,
    Or,
    Xor,
    Nor,
    Slt,
    Sltu,
    ShiftLeft,
    ShiftRight,
    ShiftRightSigned,
    ShiftLeftBy,
    ShiftRightBy,
    ShiftRightSignedBy,
    /// Jumps and branches: `imm` is the target as an index.
    Jump,
    JumpLink,
    JumpRegister,
    JumpRegisterLink,
    BranchEqual,
    BranchNotEqual,
    BranchNotPositive,
    BranchPositive,
    BranchNegative,
    BranchNotNegative,
    Break,
    LoadByte,
    LoadByteUnsigned,
    LoadHalf,
    LoadHalfUnsigned,
    LoadWord,
    StoreByte,
    StoreHalf,
    StoreWord,
    MoveFromCop0,
    MoveToCop0,
    /// `b` is the vector register, `imm` the first byte in it.
    MoveFromVector,
    MoveToVector,
    MoveFromControl,
    MoveToControl,
    /// Whole vectors at an even place, the usual case: `b` is the vector register.
    LoadQuad,
    StoreQuad,
    LoadDouble,
    StoreDouble,
    LoadShort,
    StoreShort,
    /// All other vector loads and stores: `imm` is the opcode.
    VectorLoad,
    VectorStore,
    /// Vector operations: `a` = vs, `b` = vt, `c` = vd, `imm` = element.
    Vmulf,
    Vmulu,
    Vmudl,
    Vmudm,
    Vmudn,
    Vmudh,
    Vmacf,
    Vmacu,
    Vmadl,
    Vmadm,
    Vmadn,
    Vmadh,
    Vadd,
    Vsub,
    Vaddc,
    Vsubc,
    Vsar,
    Vlt,
    Veq,
    Vne,
    Vge,
    Vcl,
    Vch,
    Vmrg,
    Vand,
    Vnand,
    Vor,
    Vnor,
    Vxor,
    Vnxor,
    /// The divider: `imm` is the opcode.
    Divide,
    /// Rare ones: `imm` is the opcode.
    VectorOther,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    pub kind: Kind,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub imm: u32,
}

impl Op {
    pub const UNDECODED: Self = Self::new(Kind::Undecoded, 0, 0, 0, 0);
    const fn new(kind: Kind, a: u8, b: u8, c: u8, imm: u32) -> Self {
        Self { kind, a, b, c, imm }
    }
}

pub fn decode(opcode: u32, index: u32) -> Op {
    let (rs, rt, rd) = (
        (opcode >> 21 & 31) as u8,
        (opcode >> 16 & 31) as u8,
        (opcode >> 11 & 31) as u8,
    );
    let to = |register: u8| if register == 0 { NOWHERE } else { register };
    let signed = opcode as i16 as u32;
    let unsigned = opcode & 0xFFFF;
    let target = index.wrapping_add(1).wrapping_add(signed) & 0x3FF;
    let op = Op::new;
    let nop = op(Kind::Nop, 0, 0, 0, 0);
    let quiet = |op: Op| if op.c == NOWHERE { nop } else { op };
    match opcode >> 26 {
        0 => {
            let kind = match opcode & 0x3F {
                0x00 => Kind::ShiftLeft,
                0x02 => Kind::ShiftRight,
                0x03 => Kind::ShiftRightSigned,
                0x04 => Kind::ShiftLeftBy,
                0x06 => Kind::ShiftRightBy,
                0x07 => Kind::ShiftRightSignedBy,
                0x08 => return op(Kind::JumpRegister, rs, 0, 0, 0),
                0x09 => return op(Kind::JumpRegisterLink, rs, 0, to(rd), 0),
                0x0D => return op(Kind::Break, 0, 0, 0, 0),
                0x20 | 0x21 => Kind::Add,
                0x22 | 0x23 => Kind::Sub,
                0x24 => Kind::And,
                0x25 => Kind::Or,
                0x26 => Kind::Xor,
                0x27 => Kind::Nor,
                0x2A => Kind::Slt,
                0x2B => Kind::Sltu,
                _ => return nop,
            };
            quiet(op(kind, rs, rt, to(rd), opcode >> 6 & 31))
        }
        1 => {
            let kind = if rt & 1 == 0 {
                Kind::BranchNegative
            } else {
                Kind::BranchNotNegative
            };
            op(kind, rs, 0, if rt & 0x10 != 0 { 31 } else { 0 }, target)
        }
        2 => op(Kind::Jump, 0, 0, 0, opcode & 0x3FF),
        3 => op(Kind::JumpLink, 0, 0, 31, opcode & 0x3FF),
        4 => op(Kind::BranchEqual, rs, rt, 0, target),
        5 => op(Kind::BranchNotEqual, rs, rt, 0, target),
        6 => op(Kind::BranchNotPositive, rs, 0, 0, target),
        7 => op(Kind::BranchPositive, rs, 0, 0, target),
        8 | 9 if rs == 0 => quiet(op(Kind::Set, 0, 0, to(rt), signed)),
        8 | 9 => quiet(op(Kind::AddImm, rs, 0, to(rt), signed)),
        0x0A => quiet(op(Kind::SltImm, rs, 0, to(rt), signed)),
        0x0B => quiet(op(Kind::SltuImm, rs, 0, to(rt), signed)),
        0x0C => quiet(op(Kind::AndImm, rs, 0, to(rt), unsigned)),
        0x0D => quiet(op(Kind::OrImm, rs, 0, to(rt), unsigned)),
        0x0E => quiet(op(Kind::XorImm, rs, 0, to(rt), unsigned)),
        0x0F => quiet(op(Kind::Set, 0, 0, to(rt), opcode << 16)),
        0x10 if rs == 0 => op(Kind::MoveFromCop0, rd & 15, 0, to(rt), 0),
        0x10 if rs == 4 => op(Kind::MoveToCop0, rd & 15, rt, 0, 0),
        0x12 if rs >= 0x10 => decode_vector(opcode),
        0x12 => {
            let first = opcode >> 7 & 15;
            match rs {
                0 => op(Kind::MoveFromVector, 0, rd, to(rt), first),
                2 => op(Kind::MoveFromControl, rd, 0, to(rt), 0),
                4 => op(Kind::MoveToVector, rt, rd, 0, first),
                6 => op(Kind::MoveToControl, rt, rd, 0, 0),
                _ => nop,
            }
        }
        0x20 => op(Kind::LoadByte, rs, 0, to(rt), signed),
        0x21 => op(Kind::LoadHalf, rs, 0, to(rt), signed),
        0x23 | 0x27 => op(Kind::LoadWord, rs, 0, to(rt), signed),
        0x24 => op(Kind::LoadByteUnsigned, rs, 0, to(rt), signed),
        0x25 => op(Kind::LoadHalfUnsigned, rs, 0, to(rt), signed),
        0x28 => op(Kind::StoreByte, rs, rt, 0, signed),
        0x29 => op(Kind::StoreHalf, rs, rt, 0, signed),
        0x2B => op(Kind::StoreWord, rs, rt, 0, signed),
        0x32 | 0x3A => {
            let is_load = opcode >> 26 == 0x32;
            let first = (opcode >> 7 & 15) as u8;
            let offset = ((opcode << 25) as i32 >> 25) as u32;
            let pick = |load, store| if is_load { load } else { store };
            match (opcode >> 11 & 31, first) {
                (1, _) if first & 1 == 0 => op(
                    pick(Kind::LoadShort, Kind::StoreShort),
                    rs,
                    rt,
                    first >> 1,
                    offset << 1,
                ),
                (3, 0 | 8) => op(
                    pick(Kind::LoadDouble, Kind::StoreDouble),
                    rs,
                    rt,
                    first >> 1,
                    offset << 3,
                ),
                (4, 0) => op(
                    pick(Kind::LoadQuad, Kind::StoreQuad),
                    rs,
                    rt,
                    0,
                    offset << 4,
                ),
                _ => op(
                    pick(Kind::VectorLoad, Kind::VectorStore),
                    rs,
                    rt,
                    first,
                    opcode,
                ),
            }
        }
        _ => nop,
    }
}

fn decode_vector(opcode: u32) -> Op {
    let (element, vt, vs, vd) = (
        opcode >> 21 & 15,
        (opcode >> 16 & 31) as u8,
        (opcode >> 11 & 31) as u8,
        (opcode >> 6 & 31) as u8,
    );
    let kind = match opcode & 0x3F {
        0x00 => Kind::Vmulf,
        0x01 => Kind::Vmulu,
        0x04 => Kind::Vmudl,
        0x05 => Kind::Vmudm,
        0x06 => Kind::Vmudn,
        0x07 => Kind::Vmudh,
        0x08 => Kind::Vmacf,
        0x09 => Kind::Vmacu,
        0x0C => Kind::Vmadl,
        0x0D => Kind::Vmadm,
        0x0E => Kind::Vmadn,
        0x0F => Kind::Vmadh,
        0x10 => Kind::Vadd,
        0x11 => Kind::Vsub,
        0x14 => Kind::Vaddc,
        0x15 => Kind::Vsubc,
        0x1D => Kind::Vsar,
        0x20 => Kind::Vlt,
        0x21 => Kind::Veq,
        0x22 => Kind::Vne,
        0x23 => Kind::Vge,
        0x24 => Kind::Vcl,
        0x25 => Kind::Vch,
        0x27 => Kind::Vmrg,
        0x28 => Kind::Vand,
        0x29 => Kind::Vnand,
        0x2A => Kind::Vor,
        0x2B => Kind::Vnor,
        0x2C => Kind::Vxor,
        0x2D => Kind::Vnxor,
        0x30..=0x36 => return Op::new(Kind::Divide, vs, vt, vd, opcode),
        0x37 | 0x3F => return Op::new(Kind::Nop, 0, 0, 0, 0),
        _ => return Op::new(Kind::VectorOther, vs, vt, vd, opcode),
    };
    Op::new(kind, vs, vt, vd, element)
}

/// Whether an instruction runs in the vector unit.
pub fn is_vector(opcode: u32) -> bool {
    opcode >> 25 == 0x25
}

/// The vector register that `opcode` writes, if any.
fn written_vector(opcode: u32) -> Option<u32> {
    match opcode >> 26 {
        0x12 if is_vector(opcode) => Some(opcode >> 6 & 31),
        0x12 if opcode >> 21 & 31 == 4 => Some(opcode >> 11 & 31),
        0x32 => Some(opcode >> 16 & 31),
        _ => None,
    }
}

fn touches_vector(opcode: u32, register: u32) -> bool {
    match opcode >> 26 {
        0x12 if is_vector(opcode) => [6, 11, 16]
            .iter()
            .any(|shift| opcode >> shift & 31 == register),
        0x12 => opcode >> 11 & 31 == register,
        0x32 | 0x3A => opcode >> 16 & 31 == register,
        _ => false,
    }
}

/// Whether two neighbours run in the same cycle.
pub fn pairs(first: u32, second: u32) -> bool {
    is_vector(first) != is_vector(second)
        && written_vector(first).is_none_or(|register| !touches_vector(second, register))
}
