//! The translator for ARM processors of 64 bits.

mod asm;
mod floating;
mod integer;
mod stubs;
mod translate;

use asm::Asm;
pub use stubs::Stubs;
pub use translate::Translator;

use super::memory::Calls;
use crate::model::Model;

/// All instructions have four bytes.
pub type Unit = u32;
/// More than any block needs, in units.
pub const LARGEST_BLOCK: usize = 16 << 10;

/// Every processor of this kind has all that translated code uses.
pub fn ready() -> bool {
    true
}

/// The code that all blocks share, for the start of the code memory.
pub fn stubs(calls: &Calls, model: Model) -> (Vec<Unit>, Stubs) {
    let mut asm = Asm::default();
    let stubs = stubs::build(&mut asm, calls, model);
    (asm.code, stubs)
}

/// What a block's branch at `place` becomes when its goal exists.
pub fn link(place: usize, goal: usize) -> [Unit; 1] {
    let mut asm = Asm::default();
    asm.b_by(goal as i64 - place as i64, false);
    [asm.code[0]]
}
