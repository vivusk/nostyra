//! Nostyra's own PlayStation core: the same machine on every platform, behind the libretro
//! API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]
// Names of parts that later stages bring.
#![allow(dead_code)]

mod beam;
mod bios;
mod bios_heap;
mod bios_kernel;
mod bios_text;
mod code;
pub mod console;
mod cpu;
mod dma;
mod gpu;
mod gpu_commands;
#[cfg(test)]
mod gpu_tests;
mod gte;
#[cfg(test)]
mod hardware_tests;
mod interrupts;
mod io;
mod libretro_core;
mod memory;
mod op;
mod paint;
mod plain;
#[cfg(test)]
mod random_program_tests;
mod run;
mod save_state;
mod scan_out;
mod shapes;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod test_programs;
mod timers;
mod transfer;
#[cfg(test)]
mod wasm_tests;
