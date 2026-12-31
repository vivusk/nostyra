//! Names for registers of the machine that runs the core, the same for every machine:
//! each says for itself what they really are.

pub use nostyra_jit_kit::names::{Cond, Hole, Reg, RAM, ZR};

// Registers 0 and 1 are for moments.

/// Where translated code begins.
#[cfg(target_arch = "aarch64")]
pub const CODE: Reg = 2;
/// The address of an access, or where the program goes on.
pub const AT: Reg = 16;
/// The value of an access.
pub const VALUE: Reg = 17;
/// The flag that the program compares into: 0 or 1.
pub const T: Reg = 23;
/// The time until translated code has to come back.
pub const SLICE: Reg = 24;
pub const CPU: Reg = 25;
/// Where blocks are found by their address: the part for the block's mode.
pub const TABLE: Reg = 26;
/// The marks of main memory's pieces, see `code.rs`.
#[cfg(target_arch = "aarch64")]
pub const MARKS: Reg = 27;
/// The usual address of main memory.
#[cfg(target_arch = "aarch64")]
pub const BASE: Reg = 28;

/// The program's own registers. The upper halves are always zero.
const R: [Reg; 16] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 19, 21, 22];

pub const fn r(n: usize) -> Reg {
    R[n & 15]
}

/// A register for numbers, for moments.
pub const V0: Reg = 0;

/// The program's registers for numbers, of the bank in use.
pub const fn fr(n: usize) -> Reg {
    16 + (n as Reg & 15)
}
