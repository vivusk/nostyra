//! Nostyra's own Nintendo 64 core: the same machine on every platform, behind the libretro
//! API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]

mod ai;
mod boot_chip;
mod bus;
#[cfg(test)]
mod bus_tests;
mod cartridge;
#[cfg(not(target_arch = "wasm32"))]
mod chain;
mod code;
pub mod console;
mod cpu;
#[cfg(test)]
mod cpu_tests;
mod fpu;
pub mod fpu_check;
mod libretro_core;
mod memory;
mod op;
mod paks;
mod pi;
pub mod profile;
mod rdp;
mod rdp_combine;
mod rdp_depth;
mod rdp_fetch;
mod rdp_helper;
mod rdp_lod;
mod rdp_modes;
mod rdp_outline;
mod rdp_pipeline;
mod rdp_pixel;
mod rdp_sample;
mod rdp_span;
#[cfg(test)]
mod rdp_tests;
mod rdp_texture;
mod rsp;
#[cfg(not(target_arch = "wasm32"))]
mod rsp_chain;
mod rsp_core;
mod rsp_memory;
mod rsp_op;
mod rsp_program;
#[cfg(test)]
mod rsp_tests;
mod run;
#[cfg(test)]
mod sample_tests;
mod save_state;
#[cfg(test)]
mod save_tests;
mod saves;
mod sharing;
mod si;
pub mod soft_float;
mod sound;
#[cfg(test)]
mod sound_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
#[cfg(not(target_family = "wasm"))]
mod thread_tests;
mod vector;
mod vector_spread;
mod vi;
#[cfg(test)]
mod vi_tests;
#[cfg(test)]
mod wasm_tests;
mod who_draws;
