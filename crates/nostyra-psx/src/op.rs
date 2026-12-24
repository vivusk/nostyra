//! Decoded instructions.
//!
//! An opcode is taken apart once and kept as an [`Op`] of eight bytes. What an `Op` holds
//! may depend on the opcodes right before and behind it, never on anything else, so that it
//! can be kept until one of the three changes.

use crate::cpu::NOWHERE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Not looked at yet, or written over since.
    Undecoded,
    /// Rare cases that the plain interpreter handles, from here to the end of the block.
    Careful,
    Nop,
    /// `c = imm`
    Set,
    AddImm,
    AddImmTrap,
    SltImm,
    SltuImm,
    AndImm,
    OrImm,
    XorImm,
    Add,
    AddTrap,
    Sub,
    SubTrap,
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
    Mult,
    Multu,
    Div,
    Divu,
    MoveFromHi,
    MoveFromLo,
    MoveToHi,
    MoveToLo,
    /// Jumps: `imm` is the target without its upper four bits. Branches: `imm` is the way
    /// from the branch to the target.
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
    BranchNegativeLink,
    BranchNotNegativeLink,
    /// Always raises exception number `a`.
    Raise,
    MoveFromCop0,
    MoveToCop0,
    ReturnFromException,
    MoveFromGte,
    MoveToGte,
    GteCommand,
    LoadByte,
    LoadByteUnsigned,
    LoadHalf,
    LoadHalfUnsigned,
    LoadWord,
    LoadWordLeft,
    LoadWordRight,
    StoreByte,
    StoreHalf,
    StoreWord,
    StoreWordLeft,
    StoreWordRight,
    LoadGte,
    StoreGte,
    /// A load right behind a jump: its value arrives after the first instruction there.
    /// `c` is the kind of load, see [`load_kind`].
    SlotLoad,
    /// A call into the built-in BIOS.
    Bios,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    pub kind: Kind,
    pub a: u8,
    pub b: u8,
    /// The register written to.
    pub c: u8,
    pub imm: u32,
}

impl Op {
    pub const UNDECODED: Self = Self::new(Kind::Undecoded, 0, 0, 0, 0);

    const fn new(kind: Kind, a: u8, b: u8, c: u8, imm: u32) -> Self {
        Self { kind, a, b, c, imm }
    }
}

/// Fields of an opcode.
pub mod field {
    pub fn rs(opcode: u32) -> u8 {
        (opcode >> 21 & 31) as u8
    }
    pub fn rt(opcode: u32) -> u8 {
        (opcode >> 16 & 31) as u8
    }
    pub fn rd(opcode: u32) -> u8 {
        (opcode >> 11 & 31) as u8
    }
    pub fn signed(opcode: u32) -> u32 {
        opcode as i16 as u32
    }
    /// From the branch itself.
    pub fn branch_offset(opcode: u32) -> u32 {
        (signed(opcode) << 2).wrapping_add(4)
    }
    /// The upper four bits come from the address of the jump.
    pub fn jump_target(opcode: u32) -> u32 {
        (opcode & 0x03FF_FFFF) << 2
    }
}
use field::{branch_offset, jump_target, rd, rs, rt, signed};

/// Jumps and branches: the next opcode still runs.
pub fn is_jump(opcode: u32) -> bool {
    match opcode >> 26 {
        0 => matches!(opcode & 63, 8 | 9),
        1..=7 => true,
        // BCnF, BCnT.
        0x10..=0x13 => opcode >> 21 & 31 == 8,
        _ => false,
    }
}

/// Opcodes that a block ends behind: the main loop has to look at what they changed.
pub fn ends_block(opcode: u32) -> bool {
    match opcode >> 26 {
        0 => matches!(opcode & 63, 12 | 13),
        // MTC0 and the commands of coprocessor 0.
        0x10 => opcode >> 21 & 31 == 4 || opcode >> 25 & 1 != 0,
        0x3F => true,
        _ => false,
    }
}

/// The register that a load (also from a coprocessor) fills with a delay, or 0.
pub fn delayed_register(opcode: u32) -> u8 {
    match opcode >> 26 {
        0x20..=0x26 => rt(opcode),
        0x10 | 0x12 if matches!(opcode >> 21 & 31, 0 | 2) => rt(opcode),
        _ => 0,
    }
}

/// LWL and LWR work together on one register: they see what the load before them brought,
/// without a delay.
pub fn merges_load(opcode: u32) -> bool {
    matches!(opcode >> 26, 0x22 | 0x26)
}

/// Whether an opcode reads or writes a register. Too often is harmless, too seldom not.
pub fn touches(opcode: u32, register: u8) -> bool {
    let (s, t, d) = (rs(opcode), rt(opcode), rd(opcode));
    match opcode >> 26 {
        0 => s == register || t == register || d == register,
        1 => s == register || register == 31,
        2 => false,
        3 => register == 31,
        0x10..=0x13 => opcode >> 25 & 1 == 0 && t == register,
        0x32 | 0x3A => s == register,
        0x3F => true,
        _ => s == register || t == register,
    }
}

/// Which kind of load an opcode is, for [`Kind::SlotLoad`].
pub fn load_kind(opcode: u32) -> u8 {
    (opcode >> 26) as u8
}

/// Register number for writing: nothing arrives in register 0.
fn into(register: u8) -> u8 {
    if register == 0 {
        NOWHERE
    } else {
        register
    }
}

/// Decodes an opcode. `before` and `behind` are its neighbours; `has_bios` says that the
/// built-in BIOS may have calls here, and `is_last` that memory ends behind the opcode. The
/// address does not matter, because the same memory is seen at several ones.
pub fn decode(opcode: u32, before: u32, behind: u32, has_bios: bool, is_last: bool) -> Op {
    use Kind::*;
    let (s, t, d) = (rs(opcode), rt(opcode), rd(opcode));
    let op = |kind, a, b, c, imm| Op::new(kind, a, b, into(c), imm);
    let imm = signed(opcode);
    let raise = |code: u8| Op::new(Raise, code, 0, NOWHERE, 0);
    let loaded = delayed_register(opcode);
    let in_slot = is_jump(before);
    // What is behind the end of memory is not in the block, and may change unnoticed.
    if in_slot && is_jump(opcode) || is_last && (is_jump(opcode) || loaded != 0) {
        return op(Careful, 0, 0, 0, 0);
    }
    if loaded != 0 {
        if in_slot {
            return if opcode >> 26 >= 0x20 && !matches!(opcode >> 26, 0x22 | 0x26) {
                Op::new(SlotLoad, s, load_kind(opcode), loaded, imm)
            } else {
                op(Careful, 0, 0, 0, 0)
            };
        }
        let merges = merges_load(behind) && rs(behind) != loaded;
        if touches(behind, loaded) && !merges {
            return op(Careful, 0, 0, 0, 0);
        }
    }
    match opcode >> 26 {
        0 => {
            let shift = opcode >> 6 & 31;
            match opcode & 63 {
                _ if opcode == 0 => op(Nop, 0, 0, 0, 0),
                0 => op(ShiftLeft, 0, t, d, shift),
                2 => op(ShiftRight, 0, t, d, shift),
                3 => op(ShiftRightSigned, 0, t, d, shift),
                4 => op(ShiftLeftBy, s, t, d, 0),
                6 => op(ShiftRightBy, s, t, d, 0),
                7 => op(ShiftRightSignedBy, s, t, d, 0),
                8 => op(JumpRegister, s, 0, 0, 0),
                9 => op(JumpRegisterLink, s, 0, d, 0),
                12 => raise(8),
                13 => raise(9),
                16 => op(MoveFromHi, 0, 0, d, 0),
                17 => op(MoveToHi, s, 0, 0, 0),
                18 => op(MoveFromLo, 0, 0, d, 0),
                19 => op(MoveToLo, s, 0, 0, 0),
                24 => op(Mult, s, t, 0, 0),
                25 => op(Multu, s, t, 0, 0),
                26 => op(Div, s, t, 0, 0),
                27 => op(Divu, s, t, 0, 0),
                32 => op(AddTrap, s, t, d, 0),
                33 => op(Add, s, t, d, 0),
                34 => op(SubTrap, s, t, d, 0),
                35 => op(Sub, s, t, d, 0),
                36 => op(And, s, t, d, 0),
                37 => op(Or, s, t, d, 0),
                38 => op(Xor, s, t, d, 0),
                39 => op(Nor, s, t, d, 0),
                42 => op(Slt, s, t, d, 0),
                43 => op(Sltu, s, t, d, 0),
                _ => raise(10),
            }
        }
        1 => {
            let kind = match (t & 1 != 0, t & 0x1E == 0x10) {
                (false, false) => BranchNegative,
                (true, false) => BranchNotNegative,
                (false, true) => BranchNegativeLink,
                (true, true) => BranchNotNegativeLink,
            };
            op(kind, s, 0, 31, branch_offset(opcode))
        }
        2 => op(Jump, 0, 0, 0, jump_target(opcode)),
        3 => op(JumpLink, 0, 0, 31, jump_target(opcode)),
        4 => op(BranchEqual, s, t, 0, branch_offset(opcode)),
        5 => op(BranchNotEqual, s, t, 0, branch_offset(opcode)),
        6 => op(BranchNotPositive, s, 0, 0, branch_offset(opcode)),
        7 => op(BranchPositive, s, 0, 0, branch_offset(opcode)),
        8 => op(AddImmTrap, s, 0, t, imm),
        9 if s == 0 => op(Set, 0, 0, t, imm),
        9 => op(AddImm, s, 0, t, imm),
        10 => op(SltImm, s, 0, t, imm),
        11 => op(SltuImm, s, 0, t, imm),
        12 => op(AndImm, s, 0, t, opcode & 0xFFFF),
        13 if s == 0 => op(Set, 0, 0, t, opcode & 0xFFFF),
        13 => op(OrImm, s, 0, t, opcode & 0xFFFF),
        14 => op(XorImm, s, 0, t, opcode & 0xFFFF),
        15 => op(Set, 0, 0, t, opcode << 16),
        0x10 => match s {
            0 => op(MoveFromCop0, d, 0, t, 0),
            4 => op(MoveToCop0, d, t, 0, 0),
            16.. if opcode & 63 == 16 => op(ReturnFromException, 0, 0, 0, 0),
            _ => op(Careful, 0, 0, 0, 0),
        },
        0x12 => match s {
            0 => op(MoveFromGte, d, 0, t, 0),
            2 => op(MoveFromGte, d + 32, 0, t, 0),
            4 => op(MoveToGte, d, t, 0, 0),
            6 => op(MoveToGte, d + 32, t, 0, 0),
            16.. => op(GteCommand, 0, 0, 0, opcode),
            _ => op(Careful, 0, 0, 0, 0),
        },
        // Coprocessors that are not there, and loads and stores for coprocessor 0.
        0x11 | 0x13 | 0x30 | 0x31 | 0x33 | 0x38 | 0x39 | 0x3B => op(Careful, 0, 0, 0, 0),
        0x20 => op(LoadByte, s, 0, t, imm),
        0x21 => op(LoadHalf, s, 0, t, imm),
        0x22 => op(LoadWordLeft, s, t, t, imm),
        0x23 => op(LoadWord, s, 0, t, imm),
        0x24 => op(LoadByteUnsigned, s, 0, t, imm),
        0x25 => op(LoadHalfUnsigned, s, 0, t, imm),
        0x26 => op(LoadWordRight, s, t, t, imm),
        0x28 => op(StoreByte, s, t, 0, imm),
        0x29 => op(StoreHalf, s, t, 0, imm),
        0x2A => op(StoreWordLeft, s, t, 0, imm),
        0x2B => op(StoreWord, s, t, 0, imm),
        0x2E => op(StoreWordRight, s, t, 0, imm),
        0x32 => op(LoadGte, s, t, 0, imm),
        0x3A => op(StoreGte, s, t, 0, imm),
        0x3F if has_bios => op(Bios, 0, 0, 0, opcode & 0xFFFF),
        _ => raise(10),
    }
}
