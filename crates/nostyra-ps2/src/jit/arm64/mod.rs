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
mod vector;
mod vectors;

pub use block::Translator;
pub use stubs::Stubs;

use super::memory::Calls;

pub type Unit = u32;

/// More than any block takes.
pub const LARGEST_BLOCK: usize = 32 << 10;

pub fn stubs(calls: &Calls) -> (Vec<Unit>, Stubs) {
    let mut asm = asm::Asm::default();
    let stubs = stubs::build(&mut asm, calls);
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
