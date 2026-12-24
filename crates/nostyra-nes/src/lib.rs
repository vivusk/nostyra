//! Nostyra's own NES core: a fast emulator behind the libretro API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]

mod apu;
mod apu_channels;
mod apu_dmc;
mod banks;
mod boards;
pub mod cartridge;
mod clock;
pub mod console;
mod controllers;
mod cpu_bus;
mod dma;
mod expansion_audio;
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod hardware_tests;
mod idle_loop;
mod libretro_core;
mod memory_map;
mod palette;
mod ppu;
mod ppu_address_rises;
mod ppu_dots;
mod ppu_line_cache;
mod ppu_lines;
mod ppu_registers;
mod ppu_sprites;
mod ppu_tile_source;
mod save_state;
#[cfg(test)]
mod sound_state_tests;
#[cfg(test)]
mod state_tests;
mod synth;
