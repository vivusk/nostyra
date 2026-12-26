//! Registers of the Allegrex.

use nostyra_core_kit::state_fields;

use crate::memory::RAM_START;
use crate::op::REGISTERS;

/// Control registers of the vector unit.
pub mod control {
    pub const PREFIX_S: usize = 0;
    pub const PREFIX_T: usize = 1;
    pub const PREFIX_D: usize = 2;
    pub const CC: usize = 3;
    pub const RANDOM: usize = 8;
    /// Prefixes that change nothing.
    pub const NO_PREFIXES: [u32; 3] = [0xE4, 0xE4, 0];
}

/// Names of registers.
pub mod reg {
    pub const V0: usize = 2;
    pub const V1: usize = 3;
    pub const A0: usize = 4;
    pub const T0: usize = 8;
    pub const K0: usize = 26;
    pub const GP: usize = 28;
    pub const SP: usize = 29;
    pub const FP: usize = 30;
    pub const RA: usize = 31;
}

#[derive(Clone)]
pub struct Cpu {
    /// The registers, a place for what nobody wants, HI and LO: see `op.rs`.
    pub r: [u32; REGISTERS],
    pub f: [u32; 32],
    /// Matrices, column by column.
    pub v: [u32; 128],
    pub vc: [u32; 16],
    pub fcr31: u32,
    pub pc: u32,
}

state_fields!(Cpu: r, f, v, vc, fcr31, pc);

impl Cpu {
    pub fn new() -> Self {
        let mut vc = [0; 16];
        vc[..3].copy_from_slice(&control::NO_PREFIXES);
        vc[control::RANDOM..].fill(0x3F80_0001);
        Self {
            r: [0; REGISTERS],
            f: [0; 32],
            v: [0; 128],
            vc,
            fcr31: 0xE00,
            pc: RAM_START,
        }
    }

    /// An argument of a function, from 0 on. The first eight are in registers.
    pub fn argument(&self, number: usize) -> u32 {
        self.r[reg::A0 + number]
    }
}
