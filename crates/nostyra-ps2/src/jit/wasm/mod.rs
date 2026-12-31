//! Translation for browsers. A page cannot run code from memory, but it can add modules of
//! WebAssembly, and that takes a while: the interpreter runs everything first, and what
//! comes often is translated together with the code around it.

pub mod asm;
pub mod bridge;
mod numbers;
mod vectors;

pub use nostyra_jit_kit::wasm::code;

use super::calls::Calls;
use super::translate::names::Reg;

pub type Code = code::Function;
pub type Base = bridge::Places;

/// Branches only go forward, so what is seldom needed is where it is needed.
pub const APART: bool = false;
/// How often a program of a vector unit is interpreted before it is translated.
pub const PATIENCE: u32 = if cfg!(test) { 0 } else { 3 };
/// Functions that the table may have before everything starts anew.
pub const ROOM: u32 = 1 << 16;

/// Names of registers for what the main processor's blocks calculate with: one for each
/// of the console's, so that nothing has to make room.
pub const INTEGERS: [Reg; 54] = {
    let mut all = [32; 54];
    let mut i = 0;
    while i < all.len() {
        all[i] += i as Reg;
        i += 1;
    }
    all
};
/// As many as there are names in `translate::integers`.
pub const VECTORS: usize = 103;
/// Vector registers that the translators use by number come before those.
const FIRST_VECTORS: usize = 7 + VECTORS;

/// Places in the frame, see `bridge::Frame`.
pub const FLAGS_AT: usize = 0;
pub const SPARE_AT: usize = 48;

#[cfg(test)]
pub fn ready() -> bool {
    true
}

/// Instead of places in memory: numbers that `asm` knows.
mod stub {
    pub const LEAVE: usize = 0;
    pub const INTERPRET: usize = 1;
    pub const EXECUTE: usize = 2;
    pub const KICK: usize = 3;
    pub const FUNCTION: usize = 4;
    pub const READS: usize = 8;
    pub const WRITES: usize = 16;
}

pub struct Stubs {
    pub leave: usize,
    pub interpret: usize,
    pub reads: [usize; 5],
    pub writes: [usize; 5],
    pub execute: usize,
}

pub const STUBS: Stubs = Stubs {
    leave: stub::LEAVE,
    interpret: stub::INTERPRET,
    reads: numbers_from(stub::READS),
    writes: numbers_from(stub::WRITES),
    execute: stub::EXECUTE,
};

pub struct UnitStubs {
    pub leave: usize,
    pub kick: usize,
    pub function: usize,
}

pub const UNIT_STUBS: UnitStubs = UnitStubs {
    leave: stub::LEAVE,
    kick: stub::KICK,
    function: stub::FUNCTION,
};

const fn numbers_from(first: usize) -> [usize; 5] {
    [first, first + 1, first + 2, first + 3, first + 4]
}

/// The core's function for one of these.
fn function(calls: &Calls, stub: usize) -> u64 {
    match stub {
        stub::EXECUTE => calls.execute,
        stub::KICK => calls.kick,
        stub::FUNCTION => calls.function,
        _ if stub >= stub::WRITES => calls.writes[stub - stub::WRITES],
        _ => calls.reads[stub - stub::READS],
    }
}
