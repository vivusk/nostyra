//! Decoded instructions of the Allegrex, one number of 64 bits each.
//!
//! | bits | |
//! |---|---|
//! | 0-8 | kind |
//! | 9-14 | register that is written, [`NOWHERE`] for the one that is always 0 |
//! | 15-20 | first register |
//! | 21-26 | second register |
//! | 27-47 | a number with a sign |
//! | 48-63 | time from this instruction to the end of its run (`code.rs`) |
//!
//! Instructions of the vector unit have registers of 7 bits: 9-15, 16-22 and 23-29, their size
//! in 30-31, and a number with a sign in 32-47. A constant has 32 bits from bit 15 on, a jump
//! its target there, and what is kept as it was read ([`Op::raw`]) its opcode.

pub const KIND_BITS: u32 = 9;
pub const REST_AT: u32 = 48;
/// Takes what is written to register 0.
pub const NOWHERE: u32 = 32;
pub const HI: usize = 33;
pub const LO: usize = 34;
/// Registers of 6 bits, so that no number is out of range.
pub const REGISTERS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(transparent)]
pub struct Op(pub u64);

impl Op {
    pub const fn new(kind: u16, d: u32, s: u32, t: u32, number: i32) -> Self {
        let number = (number as u32 & 0x1F_FFFF) as u64;
        Self(
            kind as u64
                | (d as u64 & 63) << 9
                | (s as u64 & 63) << 15
                | (t as u64 & 63) << 21
                | number << 27,
        )
    }

    /// Size from 1 to 4.
    pub const fn vector(kind: u16, [d, s, t]: [u32; 3], size: u32, number: i32) -> Self {
        let number = (number as u32 & 0xFFFF) as u64;
        Self(
            kind as u64
                | (d as u64 & 127) << 9
                | (s as u64 & 127) << 16
                | (t as u64 & 127) << 23
                | ((size as u64 - 1) & 3) << 30
                | number << 32,
        )
    }

    /// 32 bits besides one register.
    pub const fn wide(kind: u16, d: u32, value: u32) -> Self {
        Self(kind as u64 | (d as u64 & 63) << 9 | (value as u64) << 15)
    }

    #[inline(always)]
    pub const fn kind(self) -> u16 {
        self.0 as u16 & ((1 << KIND_BITS) - 1)
    }
    #[inline(always)]
    pub const fn with_kind(self, kind: u16) -> Self {
        Self(self.0 & !((1 << KIND_BITS) - 1) | kind as u64)
    }
    #[inline(always)]
    pub const fn d(self) -> usize {
        (self.0 >> 9) as usize & 63
    }
    #[inline(always)]
    pub const fn s(self) -> usize {
        (self.0 >> 15) as usize & 63
    }
    #[inline(always)]
    pub const fn t(self) -> usize {
        (self.0 >> 21) as usize & 63
    }
    #[inline(always)]
    pub const fn number(self) -> u32 {
        ((self.0 as i64) << 16 >> 43) as u32
    }
    #[inline(always)]
    pub const fn value(self) -> u32 {
        (self.0 >> 15) as u32
    }
    /// The opcode of an instruction that is not taken apart before it runs.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.value()
    }
    #[inline(always)]
    pub const fn vd(self) -> usize {
        (self.0 >> 9) as usize & 127
    }
    #[inline(always)]
    pub const fn vs(self) -> usize {
        (self.0 >> 16) as usize & 127
    }
    #[inline(always)]
    pub const fn vt(self) -> usize {
        (self.0 >> 23) as usize & 127
    }
    /// One less than the size.
    #[inline(always)]
    pub const fn size(self) -> usize {
        (self.0 >> 30) as usize & 3
    }
    #[inline(always)]
    pub const fn offset(self) -> u32 {
        ((self.0 as i64) << 16 >> 48) as u32
    }
    #[inline(always)]
    pub const fn rest(self) -> u64 {
        self.0 >> REST_AT
    }
}

macro_rules! kinds {
    ($($name:ident $cost:literal,)*) => {
        #[derive(Clone, Copy, Debug)]
        #[repr(u16)]
        enum Kind { $($name,)* }
        /// What an instruction does, as numbers to match on.
        #[allow(non_upper_case_globals)]
        pub mod kind {
            $(pub const $name: u16 = super::Kind::$name as u16;)*
            pub const LAST: u16 = [$($name),*].len() as u16 - 1;
        }
        const COSTS: [u8; 512] = {
            let mut costs = [2; 512];
            $(costs[Kind::$name as usize] = $cost;)*
            costs
        };
        #[cfg(feature = "profile")]
        pub const NAMES: &[&str] = &[$(stringify!($name),)*];
    };
}

// The time is in half cycles, on average: the processor begins one instruction per cycle, but
// often waits for memory.
kinds! {
    Undecoded 0,
    Nop 2, Const 2, Move 2,
    Addu 2, Subu 2, And 2, Or 2, Xor 2, Nor 2, Slt 2, Sltu 2, Max 2, Min 2,
    Addiu 2, Slti 2, Sltiu 2, Andi 2, Ori 2, Xori 2,
    Sll 2, Srl 2, Sra 2, Rotr 2, Sllv 2, Srlv 2, Srav 2, Rotrv 2,
    Movz 2, Movn 2, Ext 2, Ins 2, Seb 2, Seh 2, Clz 2, Clo 2, Wsbh 2, Wsbw 2, Bitrev 2,
    Mult 6, Multu 6, Madd 6, Maddu 6, Msub 6, Msubu 6, Div 60, Divu 60,
    Lb 4, Lbu 4, Lh 4, Lhu 4, Lw 4, Lwl 4, Lwr 4, Ll 4,
    Sb 3, Sh 3, Sw 3, Swl 3, Swr 3, Sc 3,
    Lwc1 4, Swc1 3, Mfc1 2, Mtc1 2, Cfc1 2, Ctc1 2,
    FaddS 2, FsubS 2, FmulS 2, FdivS 56, FsqrtS 56, FabsS 2, FmovS 2, FnegS 2,
    RoundW 2, TruncW 2, CeilW 2, FloorW 2, CvtW 2, CvtS 2, Fcmp 2,
    // Vectors.
    LvS 4, LvQ 8, SvS 3, SvQ 7, Mtv 2, Mfv 2,
    Vmov 2, Vzero 2, Vadd 2, Vsub 2, Vmul 2, Vdot 2, Vscl 2, Vtfm4 8, Vtfm3 6, Vhtfm4 8, Vmmul4 32,
    // All others.
    Vfpu 2,
    Cache 2,
    // The end of a run. These leave out the instruction behind them, because it does nothing
    // or has run already.
    Beq 3, Bne 3, Beqz 3, Bnez 3, Blez 3, Bgtz 3, Bltz 3, Bgez 3, Bc1f 3, Bc1t 3,
    J 3, Jal 3, Jr 3, Jalr 3,
    // The same, but in the place of the instruction that was behind them. Nobody may jump there.
    BeqLate 3, BneLate 3, BeqzLate 3, BnezLate 3, BlezLate 3, BgtzLate 3, BltzLate 3, BgezLate 3,
    Bc1fLate 3, Bc1tLate 3, JLate 3, JalLate 3, JrLate 3, JalrLate 3,
    // Jumps that run the instruction behind them by themselves.
    Slot 3,
    // A function of the system. `Call` is a jump back with such an instruction behind it.
    Syscall 4, Call 7, Illegal 2,
    // The last place of a page.
    PageEnd 0,
}

/// What an instruction costs, in half cycles.
pub fn cost(kind: u16) -> u32 {
    u32::from(COSTS[usize::from(kind) & 511])
}

/// How far the numbers of late jumps are from those of the others.
pub const EARLY_AND_LATE: u16 = kind::BeqLate - kind::Beq;

/// Whether nobody may begin here.
#[inline(always)]
pub const fn is_late(kind: u16) -> bool {
    kind.wrapping_sub(kind::BeqLate) <= kind::JalrLate - kind::BeqLate
}
