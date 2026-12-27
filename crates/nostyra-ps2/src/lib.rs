//! Nostyra's own PlayStation 2.

#![deny(unsafe_code)]

#[macro_use]
pub mod state;
mod boot;
pub mod bus;
pub mod console;
pub mod disc;
pub mod dma;
#[cfg(not(target_arch = "wasm32"))]
mod drawing;
pub mod ee;
pub mod float;
pub mod gif;
pub mod gs;
pub mod hardware;
mod ipu;
pub mod jit;
pub mod kernel;
#[cfg(not(target_arch = "wasm32"))]
mod libretro_core;
#[cfg(not(target_arch = "wasm32"))]
pub mod player;
pub mod screen;
mod services;
pub mod side;
pub mod time;
pub mod timers;
pub mod vif;
pub mod vu;
