//! Code at the start of the code memory that the blocks of the main processor share.

use std::mem::offset_of;

use super::asm::Asm;
use super::constants::{constants, ROUNDING};
use super::registers::{CODE_AT, LOST_IN_CALLS, TABLE_AT, WHERE_AT, X_LOST_IN_CALLS};
use super::writer::Place::At;
use super::writer::{Alu, Hard, Shift, Writer, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use crate::ee::cpu::Cpu;
use crate::jit::memory::Calls;
use crate::jit::translate::access;
use crate::jit::INTERPRET;

/// The frame: the console, the machine's own rounding, room for a vector and for the flags
/// in the making, and the values that `registers` puts there. While blocks run, the stack
/// pointer is a multiple of 16.
const CONSOLE_AT: i32 = 0;
pub const ROUNDING_AT: i32 = 8;
const QUAD_AT: i32 = 16;
pub const FLAGS_AT: usize = 32;
const FRAME: i32 = 120;
/// What the caller's side of the calling convention wants back.
const KEPT_BY_CALLS: [Hard; 6] = [RBX, RBP, 12, 13, 14, 15];

/// What a call out of a block keeps: 4 registers and 10 vectors; with the address to go
/// back to, a multiple of 16.
const KEPT: i32 = 32 + 160 + 8;

/// The cycles left, see `registers`.
const SLICE: Hard = 12;
/// The value of an access.
const VALUE: Hard = 10;
const PC: i32 = offset_of!(Cpu, pc) as i32;
const SLICE_AT: i32 = offset_of!(Cpu, slice) as i32;

#[derive(Default, Clone)]
pub struct Stubs {
    pub enter: usize,
    /// Leaves with the program counter in `AT`. Place 0, where an empty entry of the
    /// table leads, comes here.
    pub leave: usize,
    /// The same, and asks for the interpreter.
    pub interpret: usize,
    pub reads: [usize; 5],
    pub writes: [usize; 5],
    pub execute: usize,
}

pub fn build(asm: &mut Asm, calls: &Calls) -> Stubs {
    let mut stubs = Stubs::default();
    let empty = asm.out.jump_somewhere();
    constants(&mut asm.out);
    asm.out.land(empty);
    stubs.leave = asm.here();
    asm.out.set(RAX, 0);
    leave(&mut asm.out);
    stubs.interpret = asm.here();
    asm.out.set(RAX, INTERPRET as u32);
    leave(&mut asm.out);
    for size in 0..5 {
        for (write, list, places) in [
            (false, &calls.reads, &mut stubs.reads),
            (true, &calls.writes, &mut stubs.writes),
        ] {
            places[size] = asm.here();
            access::access(asm, size, write);
            call_out(&mut asm.out, list[size], size == 4);
        }
    }
    stubs.execute = asm.here();
    execute(&mut asm.out, calls.execute);
    stubs.enter = asm.here();
    enter(&mut asm.out);
    stubs
}

/// Saves the registers that the caller wants back and makes the frame.
pub fn save_machine(out: &mut Writer, frame: i32) {
    for reg in KEPT_BY_CALLS {
        out.push(reg);
    }
    out.alu_const(Alu::Sub, true, RSP, frame);
    out.store_rounding(At(RSP, ROUNDING_AT));
    out.load_rounding(ROUNDING);
}

pub fn restore_machine(out: &mut Writer, frame: i32) {
    out.load_rounding(At(RSP, ROUNDING_AT));
    out.alu_const(Alu::Add, true, RSP, frame);
    for reg in KEPT_BY_CALLS.into_iter().rev() {
        out.pop(reg);
    }
    out.ret();
}

fn enter(out: &mut Writer) {
    save_machine(out, FRAME);
    // The seventh argument, behind the registers and the address to go back to.
    out.mov_x(RAX, At(RSP, FRAME + 6 * 8 + 8));
    out.store(3, At(RSP, CONSOLE_AT), RAX);
    out.mov_x(RBP, RDI);
    out.mov_x(RBX, RSI);
    // The third one, the first vector unit, is found from the first.
    out.store(3, At(RSP, TABLE_AT), RCX);
    out.store(3, At(RSP, CODE_AT), 8);
    out.mov(SLICE, At(RBP, SLICE_AT));
    out.jump_reg(9);
}

/// `rax` says why.
fn leave(out: &mut Writer) {
    out.store(2, At(RBP, PC), RCX);
    out.store(2, At(RBP, SLICE_AT), SLICE);
    restore_machine(out, FRAME);
}

/// Keeps what blocks hold in registers, below the stack pointer moved on by `KEPT`.
pub fn save_registers(out: &mut Writer) {
    out.alu_const(Alu::Sub, true, RSP, KEPT);
    for (i, reg) in LOST_IN_CALLS.into_iter().enumerate() {
        out.store(3, At(RSP, i as i32 * 8), reg);
    }
    for (i, reg) in X_LOST_IN_CALLS.enumerate() {
        out.movups_store(At(RSP, 32 + i as i32 * 16), reg);
    }
    out.load_rounding(At(RSP, IN_CALL + ROUNDING_AT));
}

pub fn restore_registers(out: &mut Writer) {
    out.load_rounding(ROUNDING);
    for (i, reg) in LOST_IN_CALLS.into_iter().enumerate() {
        out.mov_x(reg, At(RSP, i as i32 * 8));
    }
    for (i, reg) in X_LOST_IN_CALLS.enumerate() {
        out.movups(reg, At(RSP, 32 + i as i32 * 16));
    }
    out.alu_const(Alu::Add, true, RSP, KEPT);
}

/// The frame as seen from inside of a call out.
pub const IN_CALL: i32 = KEPT + 8;

/// Tells the console where the block is; `frame` is the distance to the frame. Leaves the
/// block's cycles so far in `rax`.
fn tell_place(out: &mut Writer, frame: i32) {
    out.mov_x(RAX, At(RSP, frame + WHERE_AT));
    out.store(2, At(RBP, PC), RAX);
    out.shift_const(Shift::Right, true, RAX, 32);
    out.alu(Alu::Sub, false, SLICE, RAX);
    out.store(2, At(RBP, SLICE_AT), SLICE);
    out.mov_x(RDI, At(RSP, frame + CONSOLE_AT));
}

/// Calls Rust with the console, the address in `rcx` and the value; keeps every register
/// that blocks use.
fn call_out(out: &mut Writer, goal: u64, quad: bool) {
    save_registers(out);
    tell_place(out, IN_CALL);
    out.mov(RSI, RCX);
    if quad {
        out.movups_store(At(RSP, IN_CALL + QUAD_AT), 0);
        out.lea(true, RDX, At(RSP, IN_CALL + QUAD_AT));
    } else {
        out.mov_x(RDX, VALUE);
    }
    out.set_x(RAX, goal);
    out.call_reg(RAX);
    out.mov_x(VALUE, RAX);
    if quad {
        out.movups(0, At(RSP, IN_CALL + QUAD_AT));
    }
    restore_registers(out);
    // The slice may have been cut meanwhile.
    out.mov(SLICE, At(RSP, 8 + WHERE_AT + 4));
    out.alu(Alu::Add, false, SLICE, At(RBP, SLICE_AT));
    out.ret();
}

/// Lets the interpreter run the instruction in `rcx`. The block has written everything
/// back and expects nothing in registers.
fn execute(out: &mut Writer, goal: u64) {
    out.alu_const(Alu::Sub, true, RSP, 8);
    out.load_rounding(At(RSP, 16 + ROUNDING_AT));
    tell_place(out, 16);
    out.mov(RSI, RCX);
    out.set_x(RAX, goal);
    out.call_reg(RAX);
    out.load_rounding(ROUNDING);
    out.mov(SLICE, At(RSP, 16 + WHERE_AT + 4));
    out.alu(Alu::Add, false, SLICE, At(RBP, SLICE_AT));
    out.alu_const(Alu::Add, true, RSP, 8);
    out.ret();
}
