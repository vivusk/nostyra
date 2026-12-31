//! Translation for processors of the ARM64 family.

pub mod asm;
mod stubs;

pub use nostyra_jit_kit::arm64::{link, no_link};
pub use stubs::Stubs;

use crate::cpu::fpscr;

pub type Unit = u32;
pub type Code = Vec<Unit>;
/// Where code goes in the code memory.
pub type Base = usize;
/// More than any block takes.
pub const LARGEST_BLOCK: usize = 32 << 10;

/// Every processor of the family has what translated code uses.
pub fn ready() -> bool {
    true
}

/// How the processor rounds while a program with this FPSCR runs. Denormals are zero.
pub fn rounding(fpscr: u32) -> u32 {
    const DENORMALS: u32 = 1 << 24;
    const TO_ZERO: u32 = 3 << 22;
    if fpscr & fpscr::TO_ZERO != 0 {
        DENORMALS | TO_ZERO
    } else {
        DENORMALS
    }
}

pub fn stubs(execute: u64) -> (Vec<Unit>, Stubs) {
    let mut asm = asm::Asm::new(0);
    let stubs = stubs::build(&mut asm, execute);
    (asm.into_code(), stubs)
}
