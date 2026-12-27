//! Translates the console's code into this machine's, a block at a time. Everything here
//! can be thrown away at any moment: saved states never contain any of it.

use crate::model::place_of;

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

/// The line of 32 bytes that an address is in, counted through both memories.
fn line(at: u32) -> usize {
    place_of(at & 0x3FFF_FFFF) / 32
}
