//! Nostyra's own Nintendo DS core: the same machine on every platform, behind the libretro
//! API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]

mod bios;
mod code;
pub mod console;
mod cp15;
mod cpu;
mod decode_arm;
mod decode_thumb;
mod dma;
mod gx;
mod gx_clip;
mod gx_commands;
mod gx_light;
mod gx_matrix;
mod gx_polygon;
mod interrupts;
mod io;
mod ipc;
mod libretro_core;
mod math_unit;
mod memory;
mod op;
mod raster;
mod raster_span;
mod run;
mod run_rare;
mod save_state;
mod startup;
#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod state_tests;
mod textures;
mod timers;
mod video;
mod vram;
#[cfg(test)]
mod wasm_tests;
