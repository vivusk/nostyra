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
pub mod gx;
pub mod hw;
pub mod interp;
mod paired;
