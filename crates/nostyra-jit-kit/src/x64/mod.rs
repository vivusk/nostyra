//! Writes x86-64 instructions: `writer` and `packed` with the processor's own registers,
//! `asm` and `integers` with the names that translators use.

mod asm;
#[cfg(test)]
mod encodings;
mod integers;
pub mod packed;
pub mod writer;

pub use asm::{Asm, Real, SPARE};

/// The distance at `place` of a jump that goes to `goal`.
pub fn link(place: usize, goal: usize) -> [u8; 4] {
    writer::distance(place + 4, goal)
}

/// The same as long as there is no goal: to the next instruction.
pub fn no_link() -> [u8; 4] {
    [0; 4]
}
