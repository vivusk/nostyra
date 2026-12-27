//! The translator for processors of the x86 family with 64 bits, on every system.

mod access;
mod arithmetic;
mod asm;
mod cold;
mod conditions;
#[cfg(test)]
mod encodings;
mod floating;
mod integer;
mod quantized;
mod stubs;
mod translate;
mod vector;

use asm::Asm;
pub use stubs::Stubs;
pub use translate::Translator;

use super::memory::Calls;
use crate::model::Model;

/// Instructions have any number of bytes.
pub type Unit = u8;
/// More than any block needs.
pub const LARGEST_BLOCK: usize = 128 << 10;
/// Blocks begin at multiples of this.
const ALIGNMENT: usize = 16;

/// Whether the processor has all that translated code uses. Intel's have it since 2013,
/// AMD's since 2015, but for some of the cheapest.
pub fn ready() -> bool {
    is_x86_feature_detected!("avx")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("bmi1")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("lzcnt")
        && is_x86_feature_detected!("movbe")
}

/// The code that all blocks share, for the start of the code memory.
pub fn stubs(calls: &Calls, model: Model) -> (Vec<Unit>, Stubs) {
    let mut asm = Asm::default();
    let stubs = stubs::build(&mut asm, calls, model);
    asm.align(ALIGNMENT);
    (asm.code, stubs)
}

/// What the distance at `place` becomes when the goal of a block's jump exists.
pub fn link(place: usize, goal: usize) -> [Unit; 4] {
    asm::distance(place + 4, goal)
}
