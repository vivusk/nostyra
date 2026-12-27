//! Translation for processors of the ARM64 family.

pub mod asm;
mod stubs;
mod unit_stubs;

pub use stubs::{Stubs, FLAGS_AT};
pub use unit_stubs::{UnitStubs, SPARE_AT};

use super::translate::names::Reg;

use super::memory::Calls;

pub type Unit = u32;

/// The registers for what the main processor's blocks calculate with.
pub const INTEGERS: [Reg; 16] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 26, 27, 28];
/// As many vector registers, from number 7 on.
pub const VECTORS: usize = 25;
/// The larger one of two zeros is the one without a sign, for `fmax` and `fmin`.
pub const ORDERS_ZEROS: bool = true;

/// More than any block takes.
pub const LARGEST_BLOCK: usize = 32 << 10;

pub fn stubs(calls: &Calls) -> (Vec<Unit>, Stubs) {
    let mut asm = asm::Asm::default();
    let stubs = stubs::build(&mut asm, calls);
    (asm.code, stubs)
}

/// The same for programs of the vector units.
pub fn unit_stubs(calls: &Calls) -> (Vec<Unit>, UnitStubs) {
    let mut asm = asm::Asm::default();
    let stubs = unit_stubs::build(&mut asm, calls);
    (asm.code, stubs)
}

/// The branch at `place` that goes to `goal`.
pub fn link(place: usize, goal: usize) -> [Unit; 1] {
    let mut asm = asm::Asm::default();
    asm.b_by(goal as i64 - place as i64, false);
    [asm.code[0]]
}

/// The same branch as long as there is no goal: to the next instruction.
pub fn no_link() -> [Unit; 1] {
    link(0, 1)
}
