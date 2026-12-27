//! Accesses to memory that did not go where blocks expect them to.

use super::names::{Cond, AT, VALUE, ZR};
use crate::bus::{RAM_BYTES, SCRATCH_BYTES};
use crate::jit::machine::asm::Asm;

/// An access under one of the other names of main memory or in the scratchpad: code for a
/// call, which goes back from there. What Rust has to do is for the code that follows. See
/// `bus::place`. The value is in `VALUE`, or in vector register 0.
pub fn access(asm: &mut Asm, size: usize, write: bool) {
    if size == 4 {
        asm.and_const(AT, AT, !15, 0);
    }
    let reach = |asm: &mut Asm| {
        let value = if size == 4 { 0 } else { VALUE };
        if write {
            asm.store(size, value, 0);
        } else {
            asm.load(size, value, 0);
        }
        asm.ret();
    };
    asm.test_run(AT, 0x1E00_0000);
    let other = asm.b_if(Cond::Ne);
    asm.and_const(0, AT, RAM_BYTES as u32 - 1, 0);
    reach(asm);
    asm.fill_here(other);
    asm.lsr_const(1, AT, 28);
    asm.cmp_const(1, 7, ZR);
    let no_scratchpad = asm.b_if(Cond::Ne);
    asm.and_const(0, AT, SCRATCH_BYTES as u32 - 1, 0);
    asm.orr_run(0, 0, RAM_BYTES as u32);
    reach(asm);
    asm.fill_here(no_scratchpad);
    asm.cmp_const(1, 3, ZR);
    let elsewhere = asm.b_if(Cond::Ne);
    asm.and_const(0, AT, RAM_BYTES as u32 - 1, 0);
    reach(asm);
    asm.fill_here(elsewhere);
}
