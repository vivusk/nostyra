//! Names for registers of the machine that runs the core, the same for every machine:
//! each says for itself what they really are.

pub type Reg = u32;

/// The register that is always zero, or the stack pointer as the base of an address.
pub const ZR: Reg = 31;
pub const SP: Reg = 31;

// Registers 0 and 1 are for moments. Those from 3 on, as many as the machine has, hold
// what the program calculates with.

/// The address of an access, or the program counter on the way out.
pub const AT: Reg = 16;
/// The value of an access; also for constants on their way.
pub const VALUE: Reg = 17;
/// The registers of a vector unit.
pub const UNIT: Reg = 21;

// The main processor's blocks.

/// The next instruction's address below, the cycles so far above.
pub const WHERE: Reg = 2;
pub const CPU: Reg = 19;
pub const RAM: Reg = 20;
pub const TABLE: Reg = 22;
pub const CODE: Reg = 23;
/// What a branch found out before its delay slot ran.
pub const TAKEN: Reg = 24;
pub const SLICE: Reg = 25;

/// Programs of the vector units.
pub mod unit {
    use super::Reg;

    /// Whether a branch is taken, or where it goes.
    pub const TAKEN: Reg = 2;
    pub const STATE: Reg = 19;
    pub const DATA: Reg = 20;
    pub const STATUS: Reg = 22;
    pub const CODE: Reg = 23;
    /// `clip` as the next one finds it.
    pub const CLIP: Reg = 24;
    pub const CYCLES: Reg = 25;
    /// An integer register as it was before the last pair.
    pub const BEFORE: Reg = 28;

    const INTEGERS: [Reg; 15] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 26, 27];

    /// The register that holds an integer register for the whole program.
    pub const fn integer(number: usize) -> Reg {
        match number {
            0 => super::ZR,
            n => INTEGERS[n - 1],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
#[allow(dead_code)]
pub enum Cond {
    Eq = 0,
    Ne = 1,
    /// Without a sign, at least.
    Cs = 2,
    Lo = 3,
    Mi = 4,
    Pl = 5,
    Hi = 8,
    Ls = 9,
    Ge = 10,
    Lt = 11,
    Gt = 12,
    Le = 13,
}

impl Cond {
    #[cfg_attr(target_arch = "wasm32", expect(dead_code))]
    pub fn not(self) -> Self {
        use Cond::*;
        match self {
            Eq => Ne,
            Ne => Eq,
            Cs => Lo,
            Lo => Cs,
            Mi => Pl,
            Pl => Mi,
            Hi => Ls,
            Ls => Hi,
            Ge => Lt,
            Lt => Ge,
            Gt => Le,
            Le => Gt,
        }
    }
}

/// The size of a vector's parts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Lanes {
    Bytes = 0,
    Halves = 1,
    Words = 2,
    Doubles = 3,
}

/// A branch whose goal is not known yet.
#[derive(Clone, Copy, Debug)]
pub struct Hole(pub usize);
