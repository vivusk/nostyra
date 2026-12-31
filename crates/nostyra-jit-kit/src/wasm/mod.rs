//! Writes WebAssembly: `code` functions and modules, `asm` and `integers` the instructions
//! with the names that translators use.

mod asm;
pub mod code;
mod integers;

pub use asm::{Asm, Compared, Near, LOADS, STORES};
