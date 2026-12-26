//! Nostyra's own Nintendo DS core: the same machine on every platform, behind the libretro
//! API.
//!
//! `Console` is the machine and is plain safe Rust; `libretro_core` connects it to the C
//! boundary in `nostyra-core-kit`.
#![deny(unsafe_code)]

mod backup;
#[cfg(test)]
mod backup_tests;
mod backup_width;
mod bios;
mod bios_memory;
mod bios_tables;
#[cfg(test)]
mod bios_tests;
mod capture;
mod card;
#[cfg(test)]
mod chip_tests;
mod code;
pub mod console;
mod cp15;
mod cpu;
mod decode_arm;
mod decode_thumb;
mod dma;
mod firmware;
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
#[cfg(test)]
mod machine_tests;
mod math_unit;
mod memory;
mod op;
mod radio;
mod radio_registers;
mod raster;
mod raster_band;
mod raster_fill;
mod raster_finish;
mod raster_helper;
mod raster_shadow;
mod raster_span;
#[cfg(test)]
mod raster_tests;
mod rtc;
mod run;
mod run_rare;
#[cfg(test)]
mod sample_tests;
mod save_state;
mod screen;
mod screen_backgrounds;
mod screen_layers;
mod screen_sprites;
#[cfg(test)]
mod screen_tests;
mod sound;
mod sound_capture;
mod sound_channel;
mod sound_decoder;
#[cfg(test)]
mod sound_tests;
mod spi;
mod startup;
#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod state_tests;
mod textures;
#[cfg(test)]
mod thread_tests;
mod timers;
mod video;
mod vram;
#[cfg(test)]
mod wasm_tests;
