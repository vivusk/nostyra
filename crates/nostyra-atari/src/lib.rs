//! Nostyra's own core for the Atari 2600 and 7800: a fast emulator behind the libretro API.
//!
//! The consoles are plain safe Rust; `libretro_core` connects them to the C boundary in
//! `nostyra-core-kit`.
#![deny(unsafe_code)]

mod cart2600;
pub mod console2600;
pub mod controls2600;
#[cfg(test)]
mod fuzz_tests;
mod idle_loop;
mod libretro_core;
mod palette;
mod riot;
mod save_state;
#[cfg(test)]
mod state_tests;
mod tia;

pub use libretro_core::Console;
