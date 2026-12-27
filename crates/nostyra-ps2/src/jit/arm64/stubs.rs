//! Code at the start of the code memory that the blocks of the main processor share.

use std::mem::offset_of;

use super::asm::{Asm, Cond, Reg, SP, ZR};
use super::integers::{CPU, UNIT};
use super::vectors::{HIGHEST, LOWEST};
use crate::bus::{RAM_BYTES, SCRATCH_BYTES};
use crate::ee::cpu::Cpu;
use crate::float;
use crate::jit::memory::Calls;
use crate::jit::INTERPRET;

pub const RAM: Reg = 20;
pub const TABLE: Reg = 22;
pub const CODE: Reg = 23;
/// What a branch found out before its delay slot ran.
pub const TAKEN: Reg = 24;
pub const SLICE: Reg = 25;
/// The address of an access, or the program counter on the way out.
pub const AT: Reg = 16;
/// The value of an access.
pub const VALUE: Reg = 17;
/// The next instruction's address below, the cycles so far above.
pub const WHERE: Reg = 2;
const LINK: Reg = 30;

/// The frame: the console, the machine's own rounding, room for a vector, the weights of
/// the four flags.
const CONSOLE_AT: usize = 0;
pub const ROUNDING_AT: usize = 8;
const QUAD_AT: usize = 16;
pub const WEIGHTS_AT: usize = 32;
/// Room for the flags in the making, three vectors.
pub const FLAGS_AT: usize = 48;
const FRAME: i32 = 96;
/// What a call out of a block keeps: x2 to x15 and x30, q4 to q31.
const KEPT: i32 = 128 + 28 * 16;

/// Towards zero, denormals are zero.
pub const ROUNDING: u32 = 0x01C0_0000;

/// An address that is in main memory, not one of its other names.
pub const OUTSIDE: u32 = !(RAM_BYTES as u32 - 1);

#[derive(Default, Clone)]
pub struct Stubs {
    pub enter: usize,
    /// Leaves with the program counter in `AT`. At the start, so that an empty entry of
    /// the table leads here.
    pub leave: usize,
    /// The same, and asks for the interpreter.
    pub interpret: usize,
    /// Goes to the block at `AT`, or leaves.
    pub dispatch: usize,
    pub reads: [usize; 5],
    pub writes: [usize; 5],
    pub execute: usize,
    pub unit_enter: usize,
    pub unit_leave: usize,
    pub unit_kick: usize,
    pub unit_function: usize,
}

pub fn build(asm: &mut Asm, calls: &Calls) -> Stubs {
    let mut stubs = Stubs::default();
    asm.set(0, 0);
    leave(asm);
    stubs.interpret = asm.here();
    asm.set(0, INTERPRET as u32);
    leave(asm);
    stubs.dispatch = asm.here();
    dispatch(asm, stubs.leave);
    for size in 0..5 {
        stubs.reads[size] = asm.here();
        access(asm, size, false, calls);
        stubs.writes[size] = asm.here();
        access(asm, size, true, calls);
    }
    stubs.execute = asm.here();
    execute(asm, calls.execute);
    stubs.enter = asm.here();
    enter(asm);
    super::unit::stubs(asm, calls, &mut stubs);
    stubs
}

/// Saves what the caller's side of the calling convention wants back.
pub fn save_machine(asm: &mut Asm) {
    asm.add_sp(-160);
    for (i, reg) in (19..31).step_by(2).enumerate() {
        asm.stp_x(reg, reg + 1, SP, i as i32 * 16);
    }
    for (i, reg) in (8..16).step_by(2).enumerate() {
        asm.stp_d(reg, reg + 1, SP, 96 + i as i32 * 16);
    }
}

pub fn restore_machine(asm: &mut Asm) {
    for (i, reg) in (19..31).step_by(2).enumerate() {
        asm.ldp_x(reg, reg + 1, SP, i as i32 * 16);
    }
    for (i, reg) in (8..16).step_by(2).enumerate() {
        asm.ldp_d(reg, reg + 1, SP, 96 + i as i32 * 16);
    }
    asm.add_sp(160);
}

/// The rounding and the constants that calculations need; `rounding` is the place in the
/// frame for the machine's own, `weights` that of the flags' weights.
pub fn set_up_numbers(asm: &mut Asm, rounding: usize, weights: usize) {
    asm.read_rounding(VALUE);
    asm.str_x(VALUE, SP, rounding);
    asm.set(VALUE, ROUNDING);
    asm.write_rounding(VALUE);
    asm.set_x(VALUE, 4 << 32 | 8);
    asm.str_x(VALUE, SP, weights);
    asm.set_x(VALUE, 1 << 32 | 2);
    asm.str_x(VALUE, SP, weights + 8);
    set_bounds(asm);
}

fn set_bounds(asm: &mut Asm) {
    asm.set(VALUE, float::LARGEST);
    asm.dup_w(HIGHEST, VALUE);
    asm.set(VALUE, float::LARGEST | 0x8000_0000);
    asm.dup_w(LOWEST, VALUE);
}

fn enter(asm: &mut Asm) {
    save_machine(asm);
    asm.add_sp(-FRAME);
    asm.str_x(6, SP, CONSOLE_AT);
    asm.mov_x(CPU, 0);
    asm.mov_x(RAM, 1);
    asm.mov_x(UNIT, 2);
    asm.mov_x(TABLE, 3);
    asm.mov_x(CODE, 4);
    set_up_numbers(asm, ROUNDING_AT, WEIGHTS_AT);
    asm.ldr(SLICE, CPU, offset_of!(Cpu, slice));
    asm.br(5);
}

/// Register 0 says why.
fn leave(asm: &mut Asm) {
    asm.str(AT, CPU, offset_of!(Cpu, pc));
    asm.str(SLICE, CPU, offset_of!(Cpu, slice));
    asm.ldr_x(VALUE, SP, ROUNDING_AT);
    asm.write_rounding(VALUE);
    asm.add_sp(FRAME);
    restore_machine(asm);
    asm.ret();
}

fn dispatch(asm: &mut Asm, leave: usize) {
    asm.test_run(AT, OUTSIDE | 3);
    let away = asm.b_if(Cond::Ne);
    asm.ldr_at(VALUE, TABLE, AT);
    asm.add_x(VALUE, VALUE, CODE);
    asm.br(VALUE);
    asm.fill(away, leave);
}

/// Calls Rust with the console, `AT` and `VALUE`; keeps every register that blocks use.
fn call_out(asm: &mut Asm, goal: u64, quad: bool) {
    let registers = [3, 5, 7, 9, 11, 13];
    asm.add_sp(-KEPT);
    asm.stp_x(WHERE, LINK, SP, 0);
    for (i, &reg) in registers.iter().enumerate() {
        asm.stp_x(reg, reg + 1, SP, 16 + i as i32 * 16);
    }
    asm.str_x(15, SP, 112);
    for i in 0..14 {
        asm.stp_q(4 + 2 * i, 5 + 2 * i, SP, 128 + i as i32 * 32);
    }
    let frame = KEPT as usize;
    asm.ldr_x(0, SP, frame + ROUNDING_AT);
    asm.write_rounding(0);
    asm.lsr_x_const(0, WHERE, 32);
    asm.sub(0, SLICE, 0);
    asm.str(0, CPU, offset_of!(Cpu, slice));
    asm.str(WHERE, CPU, offset_of!(Cpu, pc));
    asm.ldr_x(0, SP, frame + CONSOLE_AT);
    asm.mov(1, AT);
    if quad {
        asm.str_q(0, SP, frame + QUAD_AT);
        // The address, by way of an addition that takes the stack pointer.
        asm.put(0x9100_0000 | ((frame + QUAD_AT) as u32) << 10 | SP << 5 | 2);
    } else {
        asm.mov_x(2, VALUE);
    }
    asm.set_x(VALUE, goal);
    asm.blr(VALUE);
    asm.mov_x(VALUE, 0);
    if quad {
        asm.ldr_q(0, SP, frame + QUAD_AT);
    }
    asm.ldp_x(WHERE, LINK, SP, 0);
    for (i, &reg) in registers.iter().enumerate() {
        asm.ldp_x(reg, reg + 1, SP, 16 + i as i32 * 16);
    }
    asm.ldr_x(15, SP, 112);
    for i in 0..14 {
        asm.ldp_q(4 + 2 * i, 5 + 2 * i, SP, 128 + i as i32 * 32);
    }
    asm.ldr(SLICE, CPU, offset_of!(Cpu, slice));
    asm.lsr_x_const(0, WHERE, 32);
    asm.add(SLICE, SLICE, 0);
    asm.set(0, ROUNDING);
    asm.write_rounding(0);
    asm.add_sp(KEPT);
    asm.ret();
}

pub fn load(asm: &mut Asm, size: usize, to: Reg, at: Reg) {
    match size {
        0 => asm.ldrb_at(to, RAM, at),
        1 => asm.ldrh_at(to, RAM, at),
        2 => asm.ldr_at(to, RAM, at),
        3 => asm.ldr_x_at(to, RAM, at),
        _ => asm.ldr_q_at(to, RAM, at),
    }
}

pub fn store(asm: &mut Asm, size: usize, from: Reg, at: Reg) {
    match size {
        0 => asm.strb_at(from, RAM, at),
        1 => asm.strh_at(from, RAM, at),
        2 => asm.str_at(from, RAM, at),
        3 => asm.str_x_at(from, RAM, at),
        _ => asm.str_q_at(from, RAM, at),
    }
}

/// An access under one of the other names of main memory, in the scratchpad, or
/// elsewhere, which Rust does. See `bus::place`. The value is in `VALUE`, or in vector
/// register 0.
fn access(asm: &mut Asm, size: usize, write: bool, calls: &Calls) {
    if size == 4 {
        asm.and_const(AT, AT, !15, 0);
    }
    let reach = |asm: &mut Asm| {
        let value = if size == 4 { 0 } else { VALUE };
        if write {
            store(asm, size, value, 0);
        } else {
            load(asm, size, value, 0);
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
    asm.set(1, RAM_BYTES as u32);
    asm.add(0, 0, 1);
    reach(asm);
    asm.fill_here(no_scratchpad);
    asm.cmp_const(1, 3, ZR);
    let elsewhere = asm.b_if(Cond::Ne);
    asm.and_const(0, AT, RAM_BYTES as u32 - 1, 0);
    reach(asm);
    asm.fill_here(elsewhere);
    let list = if write { &calls.writes } else { &calls.reads };
    call_out(asm, list[size], size == 4);
}

/// Lets the interpreter run the instruction in `AT`. The block has written everything
/// back and expects nothing in registers.
fn execute(asm: &mut Asm, goal: u64) {
    asm.lsr_x_const(26, WHERE, 32);
    asm.mov_x(27, LINK);
    asm.ldr_x(0, SP, ROUNDING_AT);
    asm.write_rounding(0);
    asm.sub(0, SLICE, 26);
    asm.str(0, CPU, offset_of!(Cpu, slice));
    asm.str(WHERE, CPU, offset_of!(Cpu, pc));
    asm.ldr_x(0, SP, CONSOLE_AT);
    asm.mov(1, AT);
    asm.set_x(AT, goal);
    asm.blr(AT);
    asm.ldr(SLICE, CPU, offset_of!(Cpu, slice));
    asm.add(SLICE, SLICE, 26);
    asm.set(VALUE, ROUNDING);
    asm.write_rounding(VALUE);
    set_bounds(asm);
    asm.br(27);
}
