//! Nostyra's own PSP core, written from documents about the hardware and the system's
//! functions.
//!
//! The processor runs decoded instructions without a compiler, pictures are drawn by the
//! computer's processor, and the system's functions are written anew, so that it works the same
//! on every platform and needs no firmware.

#![deny(unsafe_code)]

pub mod atrac3;
pub mod atrac3plus;
pub mod bus;
#[cfg(not(target_arch = "wasm32"))]
mod chain;
mod clock;
mod code;
pub mod console;
mod cosines;
pub mod costs;
mod cpu;
mod curves;
mod decode;
mod disc;
mod elf;
mod face;
mod fpu;
pub mod ge;
mod ge_state;
mod geometry;
pub mod h264;
mod letters;
mod libretro_core;
mod light;
mod maths;
mod memory;
mod names;
mod op;
mod overlay;
pub mod packs;
mod paint;
mod pairs;
mod plain;
pub mod profile;
mod quick_hash;
pub mod renderer;
mod reverb;
mod reverb_tables;
mod run;
#[cfg(test)]
mod sample_tests;
mod save_state;
mod sfo;
mod speaker;
mod stick;
mod style;
pub mod system;
mod target;
mod texture;
mod vertex;
mod vfpu;
mod voice;
mod vram;
