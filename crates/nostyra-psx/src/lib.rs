//! Nostyra's own PlayStation core: the same machine on every platform, behind the libretro
//! API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]

mod beam;
mod bios;
mod bios_files;
mod bios_heap;
mod bios_kernel;
mod bios_ports;
mod bios_programs;
mod bios_sort;
#[cfg(test)]
mod bios_tests;
mod bios_text;
mod card;
#[cfg(test)]
#[path = "../tests/support/card_program.rs"]
mod card_program;
mod cd_audio;
mod cdrom;
mod cdrom_commands;
#[cfg(test)]
mod cdrom_tests;
mod code;
pub mod console;
mod cpu;
#[cfg(test)]
mod cpu_tests;
#[cfg(test)]
mod device_tests;
mod disc;
mod disc_sound;
mod dma;
mod envelope;
mod gpu;
mod gpu_commands;
#[cfg(test)]
mod gpu_tests;
mod gte;
#[cfg(test)]
mod hardware_tests;
mod idle_loop;
#[cfg(test)]
mod idle_loop_tests;
mod interrupts;
mod io;
mod libretro_core;
#[cfg(test)]
mod libretro_core_tests;
mod mdec;
mod memory;
mod op;
mod pad;
mod paint;
mod plain;
mod port;
#[cfg(test)]
mod port_tests;
#[cfg(test)]
mod random_program_tests;
mod reverb;
mod run;
mod save_state;
mod scan_out;
mod serial;
mod shapes;
mod sound_tables;
#[cfg(test)]
mod sound_tests;
mod spu;
mod startup;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
#[path = "../tests/support/test_disc.rs"]
mod test_disc;
#[cfg(test)]
mod test_programs;
mod timers;
mod transfer;
mod voice;
#[cfg(test)]
mod wasm_tests;
