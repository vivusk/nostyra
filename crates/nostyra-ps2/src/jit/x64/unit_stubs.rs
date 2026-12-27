//! Code that the programs of the vector units share.

use std::mem::offset_of;

use super::asm::Asm;
use super::constants::constants;
use super::registers::UNIT_CODE_AT;
use super::stubs::{restore_machine, restore_registers, save_machine, save_registers, IN_CALL};
use super::writer::Place::At;
use super::writer::{Writer, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use crate::jit::memory::Calls;
use crate::jit::translate::names::unit::{integer, BEFORE, CLIP, CYCLES, STATE, STATUS};
use crate::jit::translate::names::{UNIT, VALUE};
use crate::jit::translate::vectors::QUOTIENTS;
use crate::jit::units::{BEFORE as BEFORE_AT, CLIP as CLIP_AT, CYCLES as CYCLES_AT, NEXT_Q};
use crate::vu::Registers;

/// The frame: what calls out get, the machine's own rounding, room for a vector, and the
/// values that `registers` puts there.
const CALL_AT: i32 = 0;
pub const SPARE_AT: usize = 16;
const FRAME: i32 = 152;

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
    constants(&mut asm.out);
    stubs.leave = asm.here();
    leave(asm);
    stubs.kick = asm.here();
    call_out(&mut asm.out, calls.kick);
    stubs.function = asm.here();
    call_out(&mut asm.out, calls.function);
    stubs.enter = asm.here();
    enter(asm);
    stubs
}

/// The registers that live in the machine's own, or in the frame, while programs run.
fn kept() -> impl Iterator<Item = (u32, u32, usize)> {
    let integers = (1..16).map(|i| (integer(i), UNIT, offset_of!(Registers, vi) + i * 4));
    integers.chain([
        (STATUS, UNIT, offset_of!(Registers, status)),
        (CLIP, STATE, CLIP_AT * 4),
        (CYCLES, STATE, CYCLES_AT * 4),
        (BEFORE, STATE, BEFORE_AT * 4),
    ])
}

fn enter(asm: &mut Asm) {
    let out = &mut asm.out;
    save_machine(out, FRAME);
    out.store(3, At(RSP, CALL_AT), 9);
    out.mov_x(RBP, RDI);
    out.mov_x(RBX, RSI);
    out.mov_x(12, RDX);
    out.store(3, At(RSP, UNIT_CODE_AT), RCX);
    // Register 8 is one of those that get a value.
    out.mov_x(RCX, 8);
    for (reg, base, at) in kept() {
        asm.ldr(reg, base, at);
    }
    asm.ldr_s(QUOTIENTS, UNIT, offset_of!(Registers, q));
    asm.ldr(VALUE, STATE, NEXT_Q * 4);
    asm.ins_w(QUOTIENTS, 1, VALUE);
    asm.out.jump_reg(RCX);
}

fn leave(asm: &mut Asm) {
    for (reg, base, at) in kept() {
        asm.str(reg, base, at);
    }
    asm.str_s(QUOTIENTS, UNIT, offset_of!(Registers, q));
    asm.umov(VALUE, QUOTIENTS, 1);
    asm.str(VALUE, STATE, NEXT_Q * 4);
    asm.out.mov_x(RAX, RCX);
    restore_machine(&mut asm.out, FRAME);
}

/// Calls Rust with `AT`; the answer is in `VALUE`. Everything else stays.
fn call_out(out: &mut Writer, goal: u64) {
    save_registers(out);
    out.mov_x(RDI, At(RSP, IN_CALL + CALL_AT));
    out.mov(RSI, RCX);
    out.set(RDX, 0);
    out.set_x(RAX, goal);
    out.call_reg(RAX);
    out.mov(10, RAX);
    restore_registers(out);
    out.ret();
}
