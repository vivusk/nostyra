//! Nostyra's own Atari Lynx core: a fast emulator behind the libretro API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]

mod boot;
mod bus;
pub mod cartridge;
pub mod console;
#[cfg(test)]
mod console_tests;
mod cpu;
mod cpu_alu;
mod cpu_opcodes;
mod eeprom;
mod idle_loop;
mod libretro_core;
mod mikey_io;
mod picture;
#[cfg(test)]
mod random_program_tests;
mod save_state;
mod sound;
mod sprite;
mod sprite_paint;
mod sprite_source;
#[cfg(test)]
mod sprite_tests;
mod sprite_timing;
#[cfg(test)]
mod state_tests;
mod suzy;
mod suzy_io;
mod synth;
#[cfg(test)]
mod test_programs;
mod thief;
#[cfg(test)]
mod timer_tests;
mod timers;
mod uart;
mod video;
