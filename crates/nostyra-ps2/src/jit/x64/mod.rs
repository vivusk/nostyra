//! Translation for processors of the x86 family with 64 bits, on every system.

pub mod asm;
mod constants;
#[cfg(test)]
mod encodings;
mod integers;
mod numbers;
mod packed;
mod registers;
mod stubs;
mod unit_stubs;
mod vectors;
mod writer;

pub use registers::{INTEGERS, VECTORS};
pub use stubs::{Stubs, FLAGS_AT};
pub use unit_stubs::{UnitStubs, SPARE_AT};

use super::calls::Calls;

/// Instructions have any number of bytes.
pub type Unit = u8;
pub type Code = Vec<Unit>;
/// Where code goes in the code memory.
pub type Base = usize;
/// What is seldom needed is behind the rest of a block.
pub const APART: bool = true;
/// How often a program of a vector unit is interpreted before it is translated.
pub const PATIENCE: u32 = 0;

/// More than any block takes.
pub const LARGEST_BLOCK: usize = 256 << 10;

/// Whether the processor has all that translated code uses. Intel's have it since 2013,
/// AMD's since 2015, but for some of the cheapest.
pub fn ready() -> bool {
    is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("lzcnt")
}

pub fn stubs(calls: &Calls) -> (Vec<Unit>, Stubs) {
    let mut asm = asm::Asm::new(0);
    let stubs = stubs::build(&mut asm, calls);
    (asm.into_code(), stubs)
}

/// The same for programs of the vector units.
pub fn unit_stubs(calls: &Calls) -> (Vec<Unit>, UnitStubs) {
    let mut asm = asm::Asm::of_unit(0);
    let stubs = unit_stubs::build(&mut asm, calls);
    (asm.into_code(), stubs)
}

/// The distance at `place` of a jump that goes to `goal`.
pub fn link(place: usize, goal: usize) -> [Unit; 4] {
    writer::distance(place + 4, goal)
}

/// The same as long as there is no goal: to the next instruction.
pub fn no_link() -> [Unit; 4] {
    [0; 4]
}
