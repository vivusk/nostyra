//! Translates the console's code into this machine's, a block at a time. Everything here
//! can be thrown away at any moment: saved states never contain any of it.

#[cfg(target_arch = "aarch64")]
mod arm64;
#[cfg(not(target_arch = "wasm32"))]
mod memory;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
mod regs;
#[cfg(target_arch = "wasm32")]
pub(crate) mod wasm;
#[cfg(target_arch = "x86_64")]
mod x64;

#[cfg(target_arch = "aarch64")]
use arm64 as machine;
#[cfg(not(target_arch = "wasm32"))]
use native::{Block, UNIT};
#[cfg(target_arch = "x86_64")]
use x64 as machine;

#[cfg(not(target_arch = "wasm32"))]
pub use native::Jit;
#[cfg(target_arch = "wasm32")]
pub use wasm::sites;
#[cfg(target_arch = "wasm32")]
pub use wasm::Jit;

/// Entries of the table of blocks: one for every instruction that memory can hold.
const ENTRIES: usize = 8 << 20;

/// Why translated code came back, if not for the time: a round of a loop that only waits
/// is over, or a block's code is not what it was.
const WAITS: u64 = 1;
const STALE: u64 = 2;

/// What the translator did, for measuring.
#[derive(Default, Clone, Copy, Debug)]
pub struct Work {
    pub blocks: u64,
    pub instructions: u64,
    pub written: u64,
    pub cleared: u64,
}

fn entry(pc: u32) -> usize {
    (pc >> 2) as usize & (ENTRIES - 1)
}
