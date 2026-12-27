//! Nostyra's own GameCube core. `Console` is the machine, `Gpu` draws what it wants drawn,
//! and `Player` is both with a card and discs, for the libretro interface.

#![deny(unsafe_code)]

pub mod blocks;
pub mod boot;
pub mod bus;
pub mod card;
mod card_files;
pub mod console;
pub mod cpu;
mod decoded;
pub mod disc;
#[cfg(not(target_arch = "wasm32"))]
pub mod drawing;
pub mod dsp;
pub mod exi;
mod float;
pub mod gpu;
mod gpu_pictures;
mod gpu_pipelines;
pub mod gx;
pub mod hw;
pub mod interp;
#[cfg(any(
    target_arch = "x86_64",
    target_arch = "wasm32",
    all(target_arch = "aarch64", unix)
))]
pub mod jit;
mod libretro_core;
pub mod model;
#[cfg(target_arch = "wasm32")]
mod page;
mod pages;
mod paired;
pub mod peek;
pub mod player;
pub mod record;
pub mod remembered;
pub mod rounds;
pub mod scene;
mod screen;
pub mod shader;
pub mod sound;
mod state;
pub mod stream;
pub mod texture;
mod tray;
pub mod vertex;
mod wide;
pub mod wii;
pub mod workshop;
