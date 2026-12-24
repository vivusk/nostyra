//! Nostyra's own core for Sega's cartridge consoles.
#![deny(unsafe_code)]

mod cartridge8;
mod console8;
pub mod libretro_core;
mod m68k;
mod pads;
mod paint;
mod psg;
mod step_buffer;
mod system;
mod video8;
mod z80;
