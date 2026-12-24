//! Nostyra's own SNES core: a fast emulator behind the libretro API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_api` is the C boundary and
//! the only place with unsafe code.
#![deny(unsafe_code)]

mod apu;
mod apu_boot;
pub mod cartridge;
mod chips;
pub mod console;
mod cpu_addressing;
mod cpu_alu;
mod cpu_bus;
mod cpu_control_opcodes;
mod cpu_io;
mod cpu_opcodes;
mod cpu_registers;
mod dma;
mod dsp;
mod dsp_tables;
mod dsp_voice;
mod idle_loop;
mod libretro_api;
mod libretro_types;
mod memory_map;
pub mod ppu;
mod ppu_background;
mod ppu_color;
mod ppu_line;
mod ppu_mode7;
mod ppu_registers;
mod ppu_reuse;
#[cfg(test)]
mod ppu_reuse_tests;
mod ppu_sprites;
mod ppu_tile_lines;
mod ppu_tiles;
mod processor;
mod save_state;
mod spc700;
mod spc700_control_opcodes;
mod spc700_opcodes;
mod state_codec;
#[cfg(test)]
mod state_tests;
mod waiting;
#[cfg(test)]
mod waiting_tests;
