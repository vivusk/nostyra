//! Code that the programs of the vector units share.

use std::mem::offset_of;

use super::asm::Asm;
use super::stubs::{restore_machine, save_machine, set_up_numbers, WEIGHTS_AT};
use super::stubs::{ROUNDING, ROUNDING_AT};
use crate::jit::memory::Calls;
use crate::jit::translate::names::unit::{
    integer, BEFORE, CLIP, CODE, CYCLES, DATA, STATE, STATUS,
};
use crate::jit::translate::names::{Reg, AT, SP, UNIT, VALUE};
use crate::jit::translate::vectors::QUOTIENTS;
use crate::jit::units::{BEFORE as BEFORE_AT, CLIP as CLIP_AT, CYCLES as CYCLES_AT, NEXT_Q};
use crate::vu::Registers;

const LINK: Reg = 30;

const CALL_AT: usize = 0;
/// Room for a vector, and the weights of three bits for `clip`.
pub const SPARE_AT: usize = 48;
pub const CLIP_WEIGHTS_AT: usize = 64;
const FRAME: i32 = 96;
const KEPT: i32 = 128 + 26 * 16;

#[derive(Clone, Default)]
pub struct UnitStubs {
    pub enter: usize,
    /// Leaves with the reason in `AT`.
    pub leave: usize,
    pub kick: usize,
    pub function: usize,
}

pub fn build(asm: &mut Asm, calls: &Calls) -> UnitStubs {
    let mut stubs = UnitStubs::default();
    // Place 0 means "no block"; nothing may begin there.
    asm.ret();
    stubs.leave = asm.here();
    leave(asm);
    stubs.kick = asm.here();
    call_out(asm, calls.kick);
    stubs.function = asm.here();
    call_out(asm, calls.function);
    stubs.enter = asm.here();
    enter(asm);
    stubs
}

fn enter(asm: &mut Asm) {
    save_machine(asm);
    asm.add_sp(-FRAME);
    asm.str_x(5, SP, CALL_AT);
    asm.mov_x(UNIT, 0);
    asm.mov_x(DATA, 1);
    asm.mov_x(STATE, 2);
    asm.mov_x(CODE, 3);
    asm.mov_x(AT, 4);
    set_up_numbers(asm, ROUNDING_AT, WEIGHTS_AT);
    asm.set_x(VALUE, 4 << 32 | 1);
    asm.str_x(VALUE, SP, CLIP_WEIGHTS_AT);
    asm.set_x(VALUE, 16);
    asm.str_x(VALUE, SP, CLIP_WEIGHTS_AT + 8);
    for i in 1..16 {
        asm.ldr(integer(i), UNIT, offset_of!(Registers, vi) + i * 4);
    }
    asm.ldr(STATUS, UNIT, offset_of!(Registers, status));
    asm.ldr(CLIP, STATE, CLIP_AT * 4);
    asm.ldr(CYCLES, STATE, CYCLES_AT * 4);
    asm.ldr(BEFORE, STATE, BEFORE_AT * 4);
    asm.ldr_s(QUOTIENTS, UNIT, offset_of!(Registers, q));
    asm.ldr(VALUE, STATE, NEXT_Q * 4);
    asm.ins_w(QUOTIENTS, 1, VALUE);
    asm.br(AT);
}

fn leave(asm: &mut Asm) {
    for i in 1..16 {
        asm.str(integer(i), UNIT, offset_of!(Registers, vi) + i * 4);
    }
    asm.str(STATUS, UNIT, offset_of!(Registers, status));
    asm.str(CLIP, STATE, CLIP_AT * 4);
    asm.str(CYCLES, STATE, CYCLES_AT * 4);
    asm.str(BEFORE, STATE, BEFORE_AT * 4);
    asm.str_s(QUOTIENTS, UNIT, offset_of!(Registers, q));
    asm.umov(VALUE, QUOTIENTS, 1);
    asm.str(VALUE, STATE, NEXT_Q * 4);
    asm.ldr_x(VALUE, SP, ROUNDING_AT);
    asm.write_rounding(VALUE);
    asm.mov_x(0, AT);
    asm.add_sp(FRAME);
    restore_machine(asm);
    asm.ret();
}

/// Calls Rust with `AT`; the answer is in `VALUE`. Everything else stays.
fn call_out(asm: &mut Asm, goal: u64) {
    asm.add_sp(-KEPT);
    asm.stp_x(2, LINK, SP, 0);
    for (i, reg) in (3..15).step_by(2).enumerate() {
        asm.stp_x(reg, reg + 1, SP, 16 + i as i32 * 16);
    }
    asm.str_x(15, SP, 112);
    for i in 0..13 {
        asm.stp_q(6 + 2 * i, 7 + 2 * i, SP, 128 + i as i32 * 32);
    }
    asm.ldr_x(0, SP, KEPT as usize + ROUNDING_AT);
    asm.write_rounding(0);
    asm.ldr_x(0, SP, KEPT as usize + CALL_AT);
    asm.mov(1, AT);
    asm.set(2, 0);
    asm.set_x(VALUE, goal);
    asm.blr(VALUE);
    asm.mov_x(AT, 0);
    asm.set(0, ROUNDING);
    asm.write_rounding(0);
    super::stubs::set_bounds(asm);
    asm.mov_x(VALUE, AT);
    asm.ldp_x(2, LINK, SP, 0);
    for (i, reg) in (3..15).step_by(2).enumerate() {
        asm.ldp_x(reg, reg + 1, SP, 16 + i as i32 * 16);
    }
    asm.ldr_x(15, SP, 112);
    for i in 0..13 {
        asm.ldp_q(6 + 2 * i, 7 + 2 * i, SP, 128 + i as i32 * 32);
    }
    asm.add_sp(KEPT);
    asm.ret();
}
