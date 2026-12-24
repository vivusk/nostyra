//! Nostyra's own Game Boy Advance core: a fast emulator behind the libretro API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]

mod backup;
#[cfg(test)]
mod backup_tests;
mod bios;
mod bios_functions;
mod bios_math;
#[cfg(test)]
mod bios_tests;
pub mod cartridge;
mod code;
pub mod console;
#[cfg(test)]
mod console_tests;
mod cpu;
mod decode_arm;
mod decode_thumb;
mod dma;
#[cfg(test)]
mod dma_tests;
#[cfg(test)]
mod hardware_tests;
mod idle_loop;
#[cfg(test)]
mod idle_loop_tests;
mod io;
mod libretro_core;
mod memory;
#[cfg(test)]
mod memory_tests;
mod ops_arm;
mod ops_arm_memory;
mod ops_flow;
mod ops_memory;
mod ops_pairs;
mod ops_thumb;
mod ppu;
mod ppu_backgrounds;
mod ppu_line;
mod ppu_sprites;
#[cfg(test)]
mod ppu_tests;
mod rtc;
mod save_state;
mod serial;
#[cfg(test)]
mod shortcut_tests;
mod sound;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod test_programs;
mod timer;
#[cfg(test)]
mod timer_tests;
