//! Nostyra's own GameCube core: so far a trial of how fast it can be.

#![deny(unsafe_code)]

pub mod blocks;
pub mod boot;
pub mod bus;
pub mod card;
pub mod console;
pub mod cpu;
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
#[cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", unix)))]
pub mod jit;
mod pages;
mod paired;
pub mod record;
pub mod remembered;
pub mod rounds;
pub mod scene;
pub mod shader;
mod state;
pub mod texture;
pub mod vertex;
pub mod workshop;
