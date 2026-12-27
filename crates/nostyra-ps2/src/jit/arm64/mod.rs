//! Translation for processors of the ARM64 family.

mod asm;
mod block;
mod calculate;
mod flags;
mod floating;
mod integer;
mod integers;
mod media;
mod stubs;
mod unit;
mod unit_lower;
mod unit_stubs;
mod vector;
mod vectors;

pub use block::Translator;
pub use stubs::Stubs;
pub use unit::UnitTranslator;
pub use unit_stubs::UnitStubs;

use super::memory::Calls;

pub type Unit = u32;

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
