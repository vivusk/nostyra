//! Names that all machines share. A register is a number; each machine says for itself what
//! it really is.

pub type Reg = u32;

/// The register that is always zero, or the stack pointer as the base of an address.
pub const ZR: Reg = 31;
pub const SP: Reg = 31;
/// Where the console's main memory begins.
pub const RAM: Reg = 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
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
    pub fn opposite(self) -> Self {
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
