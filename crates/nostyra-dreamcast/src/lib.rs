//! Nostyra's own Dreamcast core, written from hardware documents.
//!
//! Its processor's programs are translated where the computer allows that, and interpreted
//! elsewhere, with the same results bit for bit. Pictures are drawn by the computer's processor,
//! so that they are the same on every platform.

#![deny(unsafe_code)]

mod aica;
mod arm;
mod asic;
#[cfg(test)]
mod battery_tests;
mod bios;
mod bump;
pub mod bus;
#[cfg(not(target_arch = "wasm32"))]
mod chain;
#[cfg(test)]
mod clip_tests;
mod code;
pub mod console;
mod cpu;
mod decode;
mod disc;
#[cfg(test)]
mod disc_kit;
#[cfg(test)]
mod drawing_tests;
mod dsp;
mod face;
mod fog;
mod fpu;
mod gdrom;
mod halves;
pub mod jit;
mod lanes;
#[cfg(test)]
mod layer_tests;
mod libretro_core;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod list_kit;
mod maple;
mod memory;
mod music;
mod onchip;
mod op;
mod output;
mod paint;
mod pairs;
mod plain;
pub mod profile;
pub mod pvr;
mod range;
mod renderer;
mod run;
#[cfg(test)]
mod sample_tests;
mod save_state;
mod scene;
mod sound_dma;
#[cfg(test)]
mod state_tests;
mod texture;
mod tile;
mod tiles;
mod tray;
mod vibration;
mod vmu;
mod voice;
mod volume;
#[cfg(test)]
mod volume_tests;
mod vram;
mod wait;
mod walk;
