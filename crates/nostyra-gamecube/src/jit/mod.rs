//! Translates the console's code into this machine's, a block at a time. Everything here
//! can be thrown away at any moment: saved states never contain any of it.

use crate::model::{place_of, Model};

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

/// The table of blocks has an entry for every instruction that memory can hold: 32 MB on a
/// GameCube. On a Wii it is that of 64 MB, and again so many for the second memory.
const fn entries(model: Model) -> usize {
    match model {
        Model::GameCube => 8 << 20,
        Model::Wii => 32 << 20,
    }
}

/// The part of an address that finds its entry among those of one memory on a Wii, and the
/// bit that tells which memory.
const WITHIN: u32 = 0x03FF_FFFC;
const MORE_BIT: u32 = 0x1000_0000;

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

/// The entry of an address in a table of `entries`.
fn entry(pc: u32, entries: usize) -> usize {
    let more = (pc & MORE_BIT) >> 2;
    (((pc & WITHIN) | more) >> 2) as usize & (entries - 1)
}

/// The line of 32 bytes that an address is in, counted through both memories.
fn line(at: u32) -> usize {
    place_of(at & 0x3FFF_FFFF) / 32
}
