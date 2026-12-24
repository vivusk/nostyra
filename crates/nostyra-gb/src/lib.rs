//! Nostyra's own Game Boy and Game Boy Color core: a fast emulator behind the libretro API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]

mod bus;
mod camera;
pub mod cartridge;
mod clock;
pub mod console;
#[cfg(test)]
mod copy_tests;
mod copy_units;
mod cpu_opcodes;
mod cpu_registers;
#[cfg(test)]
mod hardware_tests;
mod huc3;
mod idle_loop;
mod io;
mod libretro_core;
mod mapper;
#[cfg(test)]
mod mapper_tests;
#[cfg(test)]
mod picture_tests;
mod ppu;
mod ppu_line;
mod ppu_reuse;
#[cfg(test)]
mod ppu_reuse_tests;
mod ppu_signal;
mod ppu_sprites;
mod ppu_timing;
#[cfg(test)]
mod random_program_tests;
mod register_copy;
mod save_state;
mod serial;
#[cfg(test)]
mod speed_tests;
mod start_up;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod test_programs;
mod tilt_sensor;
mod timer;
#[cfg(test)]
mod waiting_tests;

use nostyra_gb_sound as sound;
