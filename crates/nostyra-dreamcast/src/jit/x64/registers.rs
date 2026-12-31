//! Where the registers that the translator names really are. The processor has 16 of each
//! kind, so some of the program's stay in memory, and some names stand for places in the
//! frame, which is where the stack pointer points while blocks run.

use std::mem::offset_of;

use nostyra_jit_kit::x64::writer::{Hard, Place, RAX, RBP, RBX, RCX, RDI, RDX, RSI};
use nostyra_jit_kit::x64::Real;

use crate::cpu::Cpu;
use crate::jit::translate::names::{fr, Reg};

pub const TABLE_AT: i32 = 16;
pub const CODE_AT: i32 = 24;

/// R0 to R5 of the program.
pub const PROGRAM: [Hard; 6] = [RSI, RDI, 8, 9, 12, 13];
pub const MARKS: Hard = 14;
pub const FLAG: Hard = 15;
/// The first of the program's registers for numbers that is in memory.
pub const FIRST_FAR: usize = 12;

const fn own(n: usize) -> Real {
    if n < PROGRAM.len() {
        Real::Hard(PROGRAM[n])
    } else {
        Real::Word(RBP, (offset_of!(Cpu, r) + n * 4) as i32)
    }
}

/// See `translate::names`.
#[rustfmt::skip]
pub static NAMES: [Real; 32] = [
    Real::Hard(RAX), Real::Hard(RDX), Real::Frame(CODE_AT), own(0), own(1), own(2), own(3), own(4),
    own(5), own(6), own(7), own(8), own(9), own(10), own(11), own(12),
    Real::Hard(RCX), Real::Hard(10), Real::Nowhere, own(13),
    Real::Hard(RBX), own(14), own(15), Real::Hard(FLAG),
    Real::Word(RBP, offset_of!(Cpu, slice) as i32), Real::Hard(RBP), Real::Frame(TABLE_AT),
    Real::Hard(MARKS), Real::Nowhere, Real::Nowhere, Real::Nowhere, Real::Zero,
];

/// The place of a register for numbers in the program's state.
pub fn number_at(n: usize) -> Place {
    Place::At(RBP, (offset_of!(Cpu, f) + n * 4) as i32)
}

/// The place of a register for numbers: 0 to 3 are for moments.
pub fn x(reg: Reg) -> Place {
    const FIRST: Reg = fr(0);
    match reg {
        0..=3 => Place::Reg(reg),
        _ if ((reg - FIRST) as usize) < FIRST_FAR => Place::Reg(reg - FIRST + 4),
        _ => number_at((reg - FIRST) as usize),
    }
}
