//! The NMOS 6502 and its relatives, for any machine: the NES (no decimal mode), the Atari
//! 2600 and 7800 (with it).
//!
//! The processor knows nothing about the machine. It runs instructions against a [`Bus`]
//! until the bus's deadline, which the machine moves to its next event; interrupts are the
//! machine's business between two runs. Every access carries the clock at which it ends, so
//! a machine can bring its other chips up to date exactly when they are looked at.
#![deny(unsafe_code)]

mod addressing;
mod alu;
mod bus;
mod cpu;
mod opcodes;
#[cfg(test)]
mod tests;
mod undocumented;

pub use bus::Bus;
pub use cpu::Cpu;
