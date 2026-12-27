//! Where the registers that the translators name really are. The processor has 16 of each
//! kind, so some of the names stand for places in the frame, which is where the stack
//! pointer points while blocks run.

use std::mem::offset_of;

use super::writer::{Hard, RAX, RBP, RBX, RCX, RDI, RDX, RSI};
use crate::console::Console;
use crate::jit::translate::names::Reg;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Real {
    Hard(Hard),
    /// In the frame. A value of 32 bits has zeros above it there as well.
    Frame(i32),
    /// Only for addresses: a register plus a constant.
    Near(Hard, i32),
    Zero,
    /// Nobody uses this name.
    Nowhere,
}

use Real::{Frame, Near, Nowhere, Zero};

/// For values on their way; no name stands for it.
pub const SPARE: Hard = 11;
/// The same for vectors.
pub const X_SPARE: Hard = 14;
pub const X_OTHER: Hard = 15;

/// The registers for what the main processor's blocks calculate with.
pub const INTEGERS: [Reg; 7] = [3, 4, 5, 6, 7, 8, 9];
/// As many vector registers, from number 7 on.
pub const VECTORS: usize = 9;

/// All that a called function may overwrite, of the registers that blocks keep.
pub const LOST_IN_CALLS: [Hard; 4] = [RSI, RDI, 8, 9];
pub const X_LOST_IN_CALLS: std::ops::Range<Hard> = 4..14;

const A: Real = Real::Hard(RAX);
const D: Real = Real::Hard(RDX);
const C: Real = Real::Hard(RCX);
const TEN: Real = Real::Hard(10);
const BP: Real = Real::Hard(RBP);
const B: Real = Real::Hard(RBX);
const TWELVE: Real = Real::Hard(12);
/// Those behind `INTEGERS`, the first four of which a called function may overwrite.
const R0: Real = Real::Hard(RSI);
const R1: Real = Real::Hard(RDI);
const R2: Real = Real::Hard(8);
const R3: Real = Real::Hard(9);
const R4: Real = Real::Hard(13);
const R5: Real = Real::Hard(14);
const R6: Real = Real::Hard(15);

pub const WHERE_AT: i32 = 80;
pub const TABLE_AT: i32 = 88;
pub const CODE_AT: i32 = 96;
const TAKEN_AT: i32 = 104;

/// From the main processor's registers to those of the first vector unit: both are parts
/// of the console.
const TO_UNIT: i32 = offset_of!(Console, vu0.reg) as i32 - offset_of!(Console, cpu) as i32;

/// For blocks of the main processor, see `translate::names`.
#[rustfmt::skip]
pub static OF_BLOCKS: [Real; 32] = [
    A, D, Frame(WHERE_AT), R0, R1, R2, R3, R4,
    R5, R6, Nowhere, Nowhere, Nowhere, Nowhere, Nowhere, Nowhere,
    C, TEN, Nowhere, BP, B, Near(RBP, TO_UNIT), Frame(TABLE_AT), Frame(CODE_AT),
    Frame(TAKEN_AT), TWELVE, Nowhere, Nowhere, Nowhere, Nowhere, Nowhere, Zero,
];

pub const UNIT_CODE_AT: i32 = 32;

/// For programs of the vector units. Their first seven integer registers are the ones that
/// programs use most.
#[rustfmt::skip]
pub static OF_UNITS: [Real; 32] = [
    A, D, Frame(40), R0, R1, R2, R3, R4,
    R5, R6, Frame(48), Frame(56), Frame(64), Frame(72), Frame(80), Frame(88),
    C, TEN, Nowhere, TWELVE, B, BP, Frame(96), Frame(UNIT_CODE_AT),
    Frame(104), Frame(112), Frame(120), Frame(128), Frame(136), Nowhere, Nowhere, Zero,
];
