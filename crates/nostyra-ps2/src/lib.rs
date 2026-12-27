//! Nostyra's own PlayStation 2.

#![deny(unsafe_code)]

mod boot;
pub mod bus;
pub mod console;
pub mod disc;
pub mod dma;
pub mod ee;
pub mod float;
pub mod gif;
pub mod gs;
pub mod hardware;
mod ipu;
pub mod jit;
pub mod kernel;
mod services;
pub mod side;
pub mod time;
pub mod timers;
pub mod vif;
pub mod vu;
