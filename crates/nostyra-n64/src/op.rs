//! Decoded instructions of the VR4300.
//!
//! An opcode is taken apart once and kept as an [`Op`] of eight bytes. What an `Op` holds
//! depends only on the opcode and on whether the FPU has 32 full registers (Status.FR).

/// Writes to register 0 go here.
pub const NOWHERE: u8 = 32;

macro_rules! kinds {
    ($($(#[$about:meta])* $name:ident,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Kind {
            $($(#[$about])* $name,)*
        }

        impl Kind {
            /// The kind with this number.
            #[inline(always)]
            #[allow(non_upper_case_globals)]
            pub const fn new(number: u8) -> Self {
                $(const $name: u8 = Kind::$name as u8;)*
                match number {
                    $($name => Self::$name,)*
                    _ => Self::Undecoded,
                }
            }
        }
    };
}

kinds! {
    /// Not looked at yet, or written over since.
    Undecoded,
    Nop,
    /// `c = imm`, extended with its sign.
    Set,
    AddImm,
    AddImmTrap,
    AddImm64,
    AddImm64Trap,
    SltImm,
    SltuImm,
    AndImm,
    OrImm,
    XorImm,
    Add,
    AddTrap,
    Sub,
    SubTrap,
    Add64,
    Add64Trap,
    Sub64,
    Sub64Trap,
    And,
    Or,
    Xor,
    Nor,
    /// `c = a`
    Move,
    Slt,
    Sltu,
    ShiftLeft,
    ShiftRight,
    ShiftRightSigned,
    ShiftLeftBy,
    ShiftRightBy,
    ShiftRightSignedBy,
    ShiftLeft64,
    ShiftRight64,
    ShiftRightSigned64,
    ShiftLeft64By,
    ShiftRight64By,
    ShiftRightSigned64By,
    Mult,
    Multu,
    Div,
    Divu,
    Mult64,
    Mult64u,
    Div64,
    Div64u,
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
    /// These four link if `c` is register 31.
    BranchNegative,
    BranchNotNegative,
    BranchNegativeLikely,
    BranchNotNegativeLikely,
    BranchEqualLikely,
    BranchNotEqualLikely,
    BranchNotPositiveLikely,
    BranchPositiveLikely,
    /// FPU condition: `b` is the wanted one, `c` is 1 for likely.
    BranchFpu,
    /// A branch to itself with nothing in its slot: only an interrupt ends it.
    Idle,
    /// The same with a jump. On a mapped page it may lead elsewhere after all.
    IdleJump,
    /// Trap if a condition (`c`: funct) holds, against a register or `imm`.
    Trap,
    TrapImm,
    /// Always raises exception number `a`.
    Raise,
    /// COP0: `a` is the register there.
    MoveFromCop0,
    MoveFromCop0Long,
    MoveToCop0,
    MoveToCop0Long,
    /// TLB instructions and ERET, `imm` is the funct.
    Cop0,
    Cache,
    LoadByte,
    LoadByteUnsigned,
    LoadHalf,
    LoadHalfUnsigned,
    LoadWord,
    LoadWordUnsigned,
    LoadDouble,
    LoadWordLeft,
    LoadWordRight,
    LoadDoubleLeft,
    LoadDoubleRight,
    LoadLinked,
    LoadLinkedDouble,
    StoreByte,
    StoreHalf,
    StoreWord,
    StoreDouble,
    StoreWordLeft,
    StoreWordRight,
    StoreDoubleLeft,
    StoreDoubleRight,
    StoreConditional,
    StoreConditionalDouble,
    /// FPU registers are numbers of 32-bit halves, see [`single`] and [`double`].
    LoadFpuWord,
    LoadFpuDouble,
    StoreFpuWord,
    StoreFpuDouble,
    MoveFromFpu,
    MoveFromFpuLong,
    MoveToFpu,
    MoveToFpuLong,
    MoveFromFpuControl,
    MoveToFpuControl,
    AddS,
    SubS,
    MulS,
    DivS,
    AddD,
    SubD,
    MulD,
    DivD,
    MoveS,
    MoveD,
    /// All other arithmetic: `imm` is the opcode.
    Fpu,
    /// COP2, which only has one latch.
    Cop2,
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
    const NOP: Self = Self::new(Kind::Nop, 0, 0, 0, 0);

    const fn new(kind: Kind, a: u8, b: u8, c: u8, imm: u32) -> Self {
        Self { kind, a, b, c, imm }
    }

    /// The same as one number, as it is kept: so it is loaded at once. 0 is
    /// [`Kind::Undecoded`].
    #[inline(always)]
    pub fn bits(self) -> u64 {
        self.kind as u64
            | u64::from(self.a) << 8
            | u64::from(self.b) << 16
            | u64::from(self.c) << 24
            | u64::from(self.imm) << 32
    }

    /// Takes such a number apart again, whose kind is known.
    #[inline(always)]
    pub const fn from_bits(kind: Kind, bits: u64) -> Self {
        Self::new(
            kind,
            (bits >> 8) as u8,
            (bits >> 16) as u8,
            (bits >> 24) as u8,
            (bits >> 32) as u32,
        )
    }
}

/// The half that holds FPU register `n` as a 32-bit number. With 16 registers (FR = 0) the
/// odd ones are the upper halves of the even ones, which stay where they are with FR = 1:
/// Rogue Squadron goes back and forth between the two and keeps numbers over that.
#[inline(always)]
pub fn single(n: u8, full: bool) -> u8 {
    if full {
        n * 2
    } else {
        (n & !1) * 2 + (n & 1)
    }
}

/// The lower half of FPU register `n` as a 64-bit number.
#[inline(always)]
pub fn double(n: u8, full: bool) -> u8 {
    if full {
        n * 2
    } else {
        (n & !1) * 2
    }
}

pub fn is_jump(opcode: u32) -> bool {
    match opcode >> 26 {
        0 => matches!(opcode & 0x3F, 8 | 9),
        1 => opcode >> 16 & 0x1F <= 3 || (0x10..=0x13).contains(&(opcode >> 16 & 0x1F)),
        2..=7 | 0x14..=0x17 => true,
        0x11 => opcode >> 21 & 0x1F == 8,
        _ => false,
    }
}

/// Instructions after which nothing of the same block may run: what follows may be another
/// place, or run in another mode.
pub fn ends_block(opcode: u32) -> bool {
    match opcode >> 26 {
        0 => matches!(opcode & 0x3F, 0x0C | 0x0D),
        // ERET, TLB, and writes to COP0.
        0x10 => opcode & 1 << 25 != 0 || matches!(opcode >> 21 & 0x1F, 4 | 5),
        _ => false,
    }
}

/// Cycles until the next instruction can start, without the caches.
pub fn cycles(opcode: u32) -> u32 {
    match (opcode >> 26, opcode & 0x3F) {
        (0, 0x18 | 0x19) => 5,
        (0, 0x1A | 0x1B) => 37,
        (0, 0x1C | 0x1D) => 8,
        (0, 0x1E | 0x1F) => 69,
        (0x11, funct) => {
            let is_double = opcode >> 21 & 0x1F == 17;
            match (opcode >> 21 & 0x1F, funct) {
                (0..=15, _) => 1,
                (_, 0 | 1) => 3,
                (_, 2) if is_double => 8,
                (_, 2) => 5,
                (_, 3 | 4) if is_double => 58,
                (_, 3 | 4) => 29,
                (_, 8..=0x25) => 5,
                _ => 1,
            }
        }
        _ => 1,
    }
}

/// Whether `opcode` waits a cycle because `before` loads something it seems to use.
pub fn waits_for_load(before: u32, opcode: u32) -> bool {
    let target = before >> 16 & 0x1F;
    let (rs, rt) = (opcode >> 21 & 0x1F, opcode >> 16 & 0x1F);
    match before >> 26 {
        0x1A | 0x1B | 0x20..=0x27 | 0x30 | 0x34 | 0x37 => {
            target != 0 && opcode >> 26 != 0x11 && (rs == target || rt == target)
        }
        0x31 | 0x35 => opcode >> 26 == 0x11 && (opcode >> 11 & 0x1F == target || rt == target),
        _ => false,
    }
}

pub fn decode(opcode: u32, full: bool) -> Op {
    let (rs, rt, rd) = (
        (opcode >> 21 & 0x1F) as u8,
        (opcode >> 16 & 0x1F) as u8,
        (opcode >> 11 & 0x1F) as u8,
    );
    let sa = opcode >> 6 & 0x1F;
    let to = |register: u8| if register == 0 { NOWHERE } else { register };
    let signed = opcode as i16 as u32;
    let unsigned = opcode & 0xFFFF;
    // Branches are one instruction behind their own address.
    let way = (signed << 2).wrapping_add(4);
    let op = Op::new;

    // Results nobody can see, for instructions that do nothing else.
    let quiet = |op: Op| if op.c == NOWHERE { Op::NOP } else { op };
    let imm = |kind| quiet(op(kind, rs, rt, to(rt), signed));
    let logic = |kind| quiet(op(kind, rs, rt, to(rt), unsigned));
    let reg = |kind| quiet(op(kind, rs, rt, to(rd), 0));
    let shift = |kind, by| quiet(op(kind, rs, rt, to(rd), by));
    let load = |kind| op(kind, rs, rt, to(rt), signed);
    let store = |kind| op(kind, rs, rt, 0, signed);
    let reserved = op(Kind::Raise, 10, 0, 0, 0);

    match opcode >> 26 {
        0 => match opcode & 0x3F {
            0x00 => shift(Kind::ShiftLeft, sa),
            0x02 => shift(Kind::ShiftRight, sa),
            0x03 => shift(Kind::ShiftRightSigned, sa),
            0x04 => reg(Kind::ShiftLeftBy),
            0x06 => reg(Kind::ShiftRightBy),
            0x07 => reg(Kind::ShiftRightSignedBy),
            0x08 => op(Kind::JumpRegister, rs, 0, 0, 0),
            0x09 => op(Kind::JumpRegisterLink, rs, 0, to(rd), 0),
            0x0C => op(Kind::Raise, 8, 0, 0, 0),
            0x0D => op(Kind::Raise, 9, 0, 0, 0),
            0x0F => Op::NOP,
            0x10 => reg(Kind::MoveFromHi),
            0x11 => op(Kind::MoveToHi, rs, 0, 0, 0),
            0x12 => reg(Kind::MoveFromLo),
            0x13 => op(Kind::MoveToLo, rs, 0, 0, 0),
            0x14 => reg(Kind::ShiftLeft64By),
            0x16 => reg(Kind::ShiftRight64By),
            0x17 => reg(Kind::ShiftRightSigned64By),
            0x18 => op(Kind::Mult, rs, rt, 0, 0),
            0x19 => op(Kind::Multu, rs, rt, 0, 0),
            0x1A => op(Kind::Div, rs, rt, 0, 0),
            0x1B => op(Kind::Divu, rs, rt, 0, 0),
            0x1C => op(Kind::Mult64, rs, rt, 0, 0),
            0x1D => op(Kind::Mult64u, rs, rt, 0, 0),
            0x1E => op(Kind::Div64, rs, rt, 0, 0),
            0x1F => op(Kind::Div64u, rs, rt, 0, 0),
            0x20 => op(Kind::AddTrap, rs, rt, to(rd), 0),
            0x21 => reg(Kind::Add),
            0x22 => op(Kind::SubTrap, rs, rt, to(rd), 0),
            0x23 => reg(Kind::Sub),
            0x24 => reg(Kind::And),
            0x25 if rt == 0 => quiet(op(Kind::Move, rs, 0, to(rd), 0)),
            0x25 if rs == 0 => quiet(op(Kind::Move, rt, 0, to(rd), 0)),
            0x25 => reg(Kind::Or),
            0x26 => reg(Kind::Xor),
            0x27 => reg(Kind::Nor),
            0x2A => reg(Kind::Slt),
            0x2B => reg(Kind::Sltu),
            0x2C => op(Kind::Add64Trap, rs, rt, to(rd), 0),
            0x2D if rt == 0 => quiet(op(Kind::Move, rs, 0, to(rd), 0)),
            0x2D => reg(Kind::Add64),
            0x2E => op(Kind::Sub64Trap, rs, rt, to(rd), 0),
            0x2F => reg(Kind::Sub64),
            funct @ (0x30..=0x34 | 0x36) => op(Kind::Trap, rs, rt, funct as u8 & 7, 0),
            0x38 => shift(Kind::ShiftLeft64, sa),
            0x3A => shift(Kind::ShiftRight64, sa),
            0x3B => shift(Kind::ShiftRightSigned64, sa),
            0x3C => shift(Kind::ShiftLeft64, sa + 32),
            0x3E => shift(Kind::ShiftRight64, sa + 32),
            0x3F => shift(Kind::ShiftRightSigned64, sa + 32),
            _ => reserved,
        },
        1 => match rt {
            0x00 => op(Kind::BranchNegative, rs, 0, 0, way),
            0x01 => op(Kind::BranchNotNegative, rs, 0, 0, way),
            0x02 => op(Kind::BranchNegativeLikely, rs, 0, 0, way),
            0x03 => op(Kind::BranchNotNegativeLikely, rs, 0, 0, way),
            0x08..=0x0C | 0x0E => op(Kind::TrapImm, rs, 0, rt & 7, signed),
            0x10 => op(Kind::BranchNegative, rs, 0, 31, way),
            0x11 => op(Kind::BranchNotNegative, rs, 0, 31, way),
            0x12 => op(Kind::BranchNegativeLikely, rs, 0, 31, way),
            0x13 => op(Kind::BranchNotNegativeLikely, rs, 0, 31, way),
            _ => reserved,
        },
        2 => op(Kind::Jump, 0, 0, 0, opcode << 2 & 0x0FFF_FFFF),
        3 => op(Kind::JumpLink, 0, 0, 31, opcode << 2 & 0x0FFF_FFFF),
        4 => op(Kind::BranchEqual, rs, rt, 0, way),
        5 => op(Kind::BranchNotEqual, rs, rt, 0, way),
        6 => op(Kind::BranchNotPositive, rs, 0, 0, way),
        7 => op(Kind::BranchPositive, rs, 0, 0, way),
        0x08 => op(Kind::AddImmTrap, rs, 0, to(rt), signed),
        0x09 if rs == 0 => quiet(op(Kind::Set, 0, 0, to(rt), signed)),
        0x09 => imm(Kind::AddImm),
        0x0A => imm(Kind::SltImm),
        0x0B => imm(Kind::SltuImm),
        0x0C => logic(Kind::AndImm),
        0x0D if rs == 0 => quiet(op(Kind::Set, 0, 0, to(rt), unsigned)),
        0x0D => logic(Kind::OrImm),
        0x0E => logic(Kind::XorImm),
        0x0F => quiet(op(Kind::Set, 0, 0, to(rt), opcode << 16)),
        0x10 => match rs {
            0 => op(Kind::MoveFromCop0, rd, 0, to(rt), 0),
            1 => op(Kind::MoveFromCop0Long, rd, 0, to(rt), 0),
            4 => op(Kind::MoveToCop0, rd, rt, 0, 0),
            5 => op(Kind::MoveToCop0Long, rd, rt, 0, 0),
            0x10.. => op(Kind::Cop0, 0, 0, 0, opcode & 0x3F),
            _ => reserved,
        },
        0x11 => decode_fpu(opcode, full),
        0x12 => op(Kind::Cop2, rs, rt, to(rt), 0),
        0x14 => op(Kind::BranchEqualLikely, rs, rt, 0, way),
        0x15 => op(Kind::BranchNotEqualLikely, rs, rt, 0, way),
        0x16 => op(Kind::BranchNotPositiveLikely, rs, 0, 0, way),
        0x17 => op(Kind::BranchPositiveLikely, rs, 0, 0, way),
        0x18 => op(Kind::AddImm64Trap, rs, 0, to(rt), signed),
        0x19 => imm(Kind::AddImm64),
        0x1A => load(Kind::LoadDoubleLeft),
        0x1B => load(Kind::LoadDoubleRight),
        0x20 => load(Kind::LoadByte),
        0x21 => load(Kind::LoadHalf),
        0x22 => load(Kind::LoadWordLeft),
        0x23 => load(Kind::LoadWord),
        0x24 => load(Kind::LoadByteUnsigned),
        0x25 => load(Kind::LoadHalfUnsigned),
        0x26 => load(Kind::LoadWordRight),
        0x27 => load(Kind::LoadWordUnsigned),
        0x28 => store(Kind::StoreByte),
        0x29 => store(Kind::StoreHalf),
        0x2A => store(Kind::StoreWordLeft),
        0x2B => store(Kind::StoreWord),
        0x2C => store(Kind::StoreDoubleLeft),
        0x2D => store(Kind::StoreDoubleRight),
        0x2E => store(Kind::StoreWordRight),
        0x2F => op(Kind::Cache, rs, rt, 0, signed),
        0x30 => load(Kind::LoadLinked),
        0x34 => load(Kind::LoadLinkedDouble),
        0x37 => load(Kind::LoadDouble),
        0x31 => op(Kind::LoadFpuWord, rs, 0, single(rt, full), signed),
        0x35 => op(Kind::LoadFpuDouble, rs, 0, double(rt, full), signed),
        0x38 => op(Kind::StoreConditional, rs, rt, to(rt), signed),
        0x3C => op(Kind::StoreConditionalDouble, rs, rt, to(rt), signed),
        0x39 => op(Kind::StoreFpuWord, rs, single(rt, full), 0, signed),
        0x3D => op(Kind::StoreFpuDouble, rs, double(rt, full), 0, signed),
        0x3F => store(Kind::StoreDouble),
        _ => reserved,
    }
}

fn decode_fpu(opcode: u32, full: bool) -> Op {
    let (format, ft, fs, fd) = (
        opcode >> 21 & 0x1F,
        (opcode >> 16 & 0x1F) as u8,
        (opcode >> 11 & 0x1F) as u8,
        (opcode >> 6 & 0x1F) as u8,
    );
    let to = |register: u8| if register == 0 { NOWHERE } else { register };
    let s = |n| single(n, full);
    let d = |n| double(n, full);
    match (format, opcode & 0x3F) {
        (0, _) => Op::new(Kind::MoveFromFpu, s(fs), 0, to(ft), 0),
        (1, _) => Op::new(Kind::MoveFromFpuLong, d(fs), 0, to(ft), 0),
        (2, _) => Op::new(Kind::MoveFromFpuControl, fs, 0, to(ft), 0),
        (4, _) => Op::new(Kind::MoveToFpu, 0, ft, s(fs), 0),
        (5, _) => Op::new(Kind::MoveToFpuLong, 0, ft, d(fs), 0),
        (6, _) => Op::new(Kind::MoveToFpuControl, fs, ft, 0, 0),
        (8, _) => {
            let way = ((opcode as i16 as u32) << 2).wrapping_add(4);
            Op::new(Kind::BranchFpu, 0, ft & 1, ft >> 1 & 1, way)
        }
        (16, funct @ 0..=3) => {
            let kind = [Kind::AddS, Kind::SubS, Kind::MulS, Kind::DivS][funct as usize];
            Op::new(kind, s(fs), s(ft), s(fd), opcode)
        }
        (17, funct @ 0..=3) => {
            let kind = [Kind::AddD, Kind::SubD, Kind::MulD, Kind::DivD][funct as usize];
            Op::new(kind, d(fs), d(ft), d(fd), opcode)
        }
        (16, 6) => Op::new(Kind::MoveS, s(fs), 0, s(fd), 0),
        (17, 6) => Op::new(Kind::MoveD, d(fs), 0, d(fd), 0),
        _ => Op::new(Kind::Fpu, fs, ft, fd, opcode),
    }
}

#[cfg(test)]
mod tests {
    use super::{double, single};

    #[test]
    fn both_layouts_of_the_fpu_share_the_even_registers() {
        for n in (0..32).step_by(2) {
            assert_eq!(single(n, false), single(n, true));
            assert_eq!(double(n, false), double(n, true));
            assert_eq!(single(n + 1, false), single(n, true) + 1);
            assert_eq!(double(n + 1, false), double(n, false));
        }
    }
}
