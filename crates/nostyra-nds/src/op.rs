//! Decoded instructions: one form for ARM and Thumb of both processors.

/// What an instruction does. In the names, `Number` means that the second operand is
/// [`Op::imm`], `Register` that it is register `c`, and `Shifted` that it is register `c`
/// moved by a [`shift`]. An `s` before that means that flags are set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    /// Not looked at yet.
    Undecoded,
    /// The place behind the last instruction of a page.
    NextPage,
    /// Runs `inner` if the condition holds, and with R15 as the program sees it.
    Careful,
    Nop,
    AndNumber,
    AndRegister,
    AndShifted,
    AndsNumber,
    AndsRegister,
    AndsShifted,
    EorNumber,
    EorRegister,
    EorShifted,
    EorsNumber,
    EorsRegister,
    EorsShifted,
    SubNumber,
    SubRegister,
    SubShifted,
    SubsNumber,
    SubsRegister,
    SubsShifted,
    RsbNumber,
    RsbShifted,
    RsbsNumber,
    RsbsShifted,
    AddNumber,
    AddRegister,
    AddShifted,
    AddsNumber,
    AddsRegister,
    AddsShifted,
    AdcNumber,
    AdcShifted,
    AdcsNumber,
    AdcsShifted,
    SbcNumber,
    SbcShifted,
    SbcsNumber,
    SbcsShifted,
    RscNumber,
    RscShifted,
    RscsNumber,
    RscsShifted,
    TstNumber,
    TstRegister,
    TstShifted,
    TeqNumber,
    TeqShifted,
    CmpNumber,
    CmpRegister,
    CmpShifted,
    CmnNumber,
    CmnShifted,
    OrrNumber,
    OrrRegister,
    OrrShifted,
    OrrsNumber,
    OrrsRegister,
    OrrsShifted,
    MovNumber,
    MovRegister,
    MovShifted,
    MovsNumber,
    MovsRegister,
    MovsShifted,
    BicNumber,
    BicRegister,
    BicShifted,
    BicsNumber,
    BicsRegister,
    BicsShifted,
    MvnRegister,
    MvnShifted,
    MvnsNumber,
    MvnsRegister,
    MvnsShifted,
    /// Frequent shifts by 1 to 31.
    LslNumber,
    LslsNumber,
    LsrsNumber,
    AsrsNumber,
    /// A calculation whose result goes to R15. `imm` is the opcode.
    CalculatePc,

    /// `a` = `b` * `c`, plus register `d` if that is not 16.
    Multiply,
    Multiplys,
    /// `a` is the upper and `d` the lower half; `imm` has flags.
    MultiplyLong,
    /// Multiplications of halves. `imm` is the opcode.
    MultiplyHalves,
    /// QADD and the like. `imm` is the opcode.
    Saturate,
    CountZeros,

    // Memory: `a` is the register to load or store, `b` the base. Plain names add `imm`,
    // `Indexed` adds register `c`, `Any` does what `d` says, see [`address`].
    LoadWord,
    LoadWordIndexed,
    LoadWordAny,
    /// From the address `imm`.
    LoadWordAt,
    LoadWordPc,
    LoadHalf,
    LoadHalfIndexed,
    LoadHalfAny,
    LoadByte,
    LoadByteIndexed,
    LoadByteAny,
    LoadSignedHalf,
    LoadSignedHalfAny,
    LoadSignedByte,
    LoadSignedByteAny,
    StoreWord,
    StoreWordIndexed,
    StoreWordAny,
    StoreHalf,
    StoreHalfIndexed,
    StoreHalfAny,
    StoreByte,
    StoreByteIndexed,
    StoreByteAny,
    /// Register 15, to an address with a register that is added to it.
    StorePcAny,
    StorePcByteAny,
    LoadDouble,
    StoreDouble,
    /// `a` = [`block`] flags, `b` = base, `imm` = registers.
    LoadMany,
    LoadManyJump,
    StoreMany,
    Swap,
    SwapByte,

    /// To `imm`.
    Branch,
    /// If condition `d` holds.
    BranchIf,
    BranchLink,
    /// Changes between ARM and Thumb as well.
    BranchLinkExchange,
    /// To register `c`, ARM or Thumb by its bit 0.
    BranchExchange,
    BranchLinkExchangeRegister,
    /// To register `c`, without a change.
    BranchRegister,
    /// The second half of Thumb's BL: to R14 plus `imm`.
    CallSuffix,
    CallSuffixExchange,
    SoftwareInterrupt,
    /// Our own code in the BIOS asks for something: `imm` says what.
    Service,
    Undefined,
    ReadStatus,
    /// `a` = bytes to write, `d` = saved status, value `imm`, or register `c` if `b` is set.
    WriteStatus,
    /// MCR and MRC. `imm` is the opcode.
    Coprocessor,
}

/// Shifts, in `d`.
pub mod shift {
    /// By `imm`: 1 to 31, or 0 for none.
    pub const LEFT: u8 = 0;
    /// By `imm`: 1 to 32.
    pub const RIGHT: u8 = 1;
    pub const SIGNED_RIGHT: u8 = 2;
    /// By `imm`: 1 to 31.
    pub const ROTATE: u8 = 3;
    /// By one, through the carry.
    pub const ROTATE_CARRY: u8 = 4;
    /// By register `imm`; the same order as above.
    pub const LEFT_BY: u8 = 5;
    pub const RIGHT_BY: u8 = 6;
    pub const SIGNED_RIGHT_BY: u8 = 7;
    pub const ROTATE_BY: u8 = 8;
    /// The number `imm` itself; the carry becomes its upper bit.
    pub const ROTATED: u8 = 9;
}

/// How the `Any` kinds find their address, in `d`. The lower bits are a [`shift`].
pub mod address {
    /// The offset is register `c`, shifted.
    pub const REGISTER: u8 = 0x10;
    /// ... and is taken away.
    pub const DOWN: u8 = 0x20;
    /// The base becomes the new address, which is used, or not yet.
    pub const BEFORE: u8 = 0x40;
    pub const AFTER: u8 = 0x80;
}

/// Flags of LDM and STM, as in the opcode from bit 21 on.
pub mod block {
    pub const WRITE_BACK: u8 = 1;
    pub const USER: u8 = 2;
    pub const UP: u8 = 4;
    pub const BEFORE: u8 = 8;
}

/// `cond` of [`Kind::Careful`]: the condition, and this if the instruction sees R15 one
/// instruction further on than usual.
pub const LATE_PC: u8 = 0x10;
pub const ALWAYS: u8 = 14;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Op {
    pub kind: Kind,
    pub inner: Kind,
    pub cond: u8,
    /// Time in the processor's cycles, scaled to 67 MHz.
    pub cost: u8,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub imm: u32,
}

impl Op {
    pub const UNDECODED: Self = Self::new(Kind::Undecoded, [0; 4], 0);

    pub const fn new(kind: Kind, [a, b, c, d]: [u8; 4], imm: u32) -> Self {
        Self {
            kind,
            inner: Kind::Nop,
            cond: ALWAYS,
            cost: 0,
            a,
            b,
            c,
            d,
            imm,
        }
    }

    /// The same with a condition, or with R15 to be set before.
    pub fn careful(mut self, cond: u8) -> Self {
        if self.kind == Kind::Careful {
            self.cond |= cond & LATE_PC;
        } else {
            self.inner = self.kind;
            self.kind = Kind::Careful;
            self.cond = cond;
        }
        self
    }

    pub fn costs(mut self, cycles: u32) -> Self {
        self.cost = cycles.min(255) as u8;
        self
    }
}
