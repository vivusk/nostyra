//! Nostyra's own core for the Atari 2600 and 7800: a fast emulator behind the libretro API.
//!
//! The consoles are plain safe Rust; `libretro_core` connects them to the C boundary in
//! `nostyra-core-kit`.
#![deny(unsafe_code)]

mod bus7800;
mod cart2600;
mod cart7800;
pub mod console2600;
pub mod console7800;
#[cfg(test)]
mod console_tests;
pub mod controls2600;
mod controls7800;
#[cfg(test)]
mod fuzz7800_tests;
#[cfg(test)]
mod fuzz_tests;
mod idle_loop;
mod libretro_core;
mod maria;
mod palette;
mod pokey;
#[cfg(test)]
mod random_program_tests;
mod riot;
mod save_state;
#[cfg(test)]
mod sound_tests;
#[cfg(test)]
mod state_repair_tests;
#[cfg(test)]
mod state_tests;
mod synth;
#[cfg(test)]
mod test_programs;
mod tia;
mod tia_sound;

pub use libretro_core::Console;
