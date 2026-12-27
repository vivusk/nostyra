//! Nostyra's own GameCube core: so far a trial of how fast it can be.

#![deny(unsafe_code)]

pub mod boot;
pub mod bus;
pub mod console;
pub mod cpu;
pub mod disc;
pub mod dsp;
pub mod exi;
mod float;
pub mod gpu;
mod gpu_pipelines;
pub mod gx;
pub mod hw;
pub mod interp;
mod paired;
pub mod record;
pub mod scene;
pub mod shader;
pub mod texture;
pub mod vertex;
