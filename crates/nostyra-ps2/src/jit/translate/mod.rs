//! What becomes of the console's instructions, for every machine. The instructions of the
//! machine that runs the core come from `machine::asm`, which has the same functions on
//! all of them; what they do is what ARM64 does with the instruction of that name.

pub mod access;
mod block;
mod calculate;
mod flags;
mod floating;
mod integer;
mod integers;
mod media;
pub mod names;
mod unit;
mod unit_lower;
mod vector;
pub mod vectors;

pub use block::Translator;
pub use unit::UnitTranslator;

/// An address that is in main memory, not one of its other names.
pub const OUTSIDE: u32 = !(crate::bus::RAM_BYTES as u32 - 1);
