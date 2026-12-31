//! Translation for processors of the x86 family with 64 bits, on every system.

pub mod asm;
mod numbers;
mod registers;
mod stubs;

pub use nostyra_jit_kit::x64::{link, no_link};
pub use stubs::Stubs;

use crate::cpu::fpscr;

/// Instructions have any number of bytes.
pub type Unit = u8;
pub type Code = Vec<Unit>;
/// Where code goes in the code memory.
pub type Base = usize;
/// More than any block takes.
pub const LARGEST_BLOCK: usize = 128 << 10;

/// Nothing interrupts, and results are the nearest numbers.
const NEAREST: u32 = 0x1F80;

/// Whether the processor has all that translated code uses. Intel's have it since 2013,
/// AMD's since 2015, but for some of the cheapest.
pub fn ready() -> bool {
    is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("bmi2")
        && is_x86_feature_detected!("fma")
}

/// How the processor rounds while a program with this FPSCR runs. Denormals are zero.
pub fn rounding(fpscr: u32) -> u32 {
    const DENORMALS: u32 = 1 << 15 | 1 << 6;
    const TO_ZERO: u32 = 3 << 13;
    if fpscr & fpscr::TO_ZERO != 0 {
        NEAREST | DENORMALS | TO_ZERO
    } else {
        NEAREST | DENORMALS
    }
}

pub fn stubs(execute: u64) -> (Vec<Unit>, Stubs) {
    let mut asm = asm::Asm::new(0);
    let stubs = stubs::build(&mut asm, execute);
    (asm.into_code(), stubs)
}
