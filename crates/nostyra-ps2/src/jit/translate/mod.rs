//! What becomes of the console's instructions, for every machine. The instructions of the
//! machine that runs the core come from `machine::asm`, which has the same functions on
//! all of them; what they do is what ARM64 does with the instruction of that name.

#[cfg(not(target_arch = "wasm32"))]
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

/// The way from one block to another.
#[derive(Clone, Copy, Default)]
pub struct Way {
    /// Where the block is, if that is known and stays so.
    pub known: Option<usize>,
    /// The address of the number that tells it otherwise, on machines that look there
    /// each time.
    #[cfg_attr(not(target_arch = "wasm32"), expect(dead_code))]
    pub slot: usize,
}

#[cfg(not(target_arch = "wasm32"))]
impl Way {
    /// `at`: the block's place in the code memory, or 0.
    pub fn to(at: usize) -> Self {
        Self {
            known: (at != 0).then_some(at),
            slot: 0,
        }
    }
}
