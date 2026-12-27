//! Code at the start of the code memory that all blocks share.

use std::mem::offset_of;

use super::asm::{Asm, Cond, Hole, SP, ZR};
use crate::bus::CACHE_BYTES;
use crate::cpu::Cpu;
use crate::jit::memory::Calls;
use crate::jit::regs::Reg;
use crate::jit::{STALE, WAITS};
use crate::model::{Model, MORE_BYTES, RAM_BYTES};

/// Registers with a fixed use.
pub const CPU: Reg = 19;
pub const RAM: Reg = 20;
/// Addresses below this one are surely in memory, with room for a whole `lmw` or `dcbz`.
pub const LIMIT: Reg = 21;
pub const TABLE: Reg = 22;
pub const CODE: Reg = 23;
pub const TWO: Reg = 24;
pub const SLICE: Reg = 25;
/// The address of a slow access, or the program counter on the way out.
pub const AT: Reg = 16;
/// The value of a slow access.
pub const VALUE: Reg = 17;
/// The next instruction's address below, the cycles so far above.
pub const WHERE: Reg = 2;
const LINK: Reg = 30;

/// The frame: the console, its locked cache, whether a loop only waits.
const CONSOLE_AT: usize = 0;
const CACHE_AT: usize = 8;
const WAITED_AT: usize = 16;
const FRAME: u32 = 32;
/// What a call out of a block keeps: x2 to x16 and x30, q3 to q31.
const KEPT: u32 = 16 * 8 + 30 * 16;

#[derive(Default, Clone)]
pub struct Stubs {
    pub enter: usize,
    /// Leaves with the program counter in `AT`. At offset 0, so that an empty entry of the
    /// table leads here.
    pub leave: usize,
    /// Leaves after a round of a loop that only waits.
    pub wait: usize,
    /// Leaves because the block's code is not what it was.
    pub stale: usize,
    pub reads: [usize; 4],
    pub writes: [usize; 4],
    pub execute: usize,
    /// Makes the bits of a single from a double in register 0, as `stfs` does it.
    pub cut: usize,
}

pub fn build(asm: &mut Asm, calls: &Calls, model: Model) -> Stubs {
    let mut stubs = Stubs::default();
    leave(asm);
    for (stub, why) in [(&mut stubs.wait, WAITS), (&mut stubs.stale, STALE)] {
        *stub = asm.here();
        asm.set(VALUE, why as u32);
        asm.str_x(VALUE, SP, WAITED_AT);
        let hole = asm.b();
        asm.fill(hole, stubs.leave);
    }
    for size in 0..4 {
        stubs.reads[size] = asm.here();
        in_more(asm, size, false, model);
        access(asm, size, false, calls);
        stubs.writes[size] = asm.here();
        in_more(asm, size, true, model);
        access(asm, size, true, calls);
    }
    stubs.execute = asm.here();
    execute(asm, calls.execute);
    stubs.cut = asm.here();
    cut(asm);
    stubs.enter = asm.here();
    enter(asm);
    stubs
}

/// See `float::store_single`.
fn cut(asm: &mut Asm) {
    asm.lsr_x_const(VALUE, 0, 32);
    asm.lsr_x_const(0, 0, 29);
    asm.ubfx(1, VALUE, 20, 11);
    asm.cmp_const(1, 896, ZR);
    let small = asm.b_if(Cond::Ls);
    asm.and_const(VALUE, VALUE, 0xC000_0000, ZR);
    asm.bfi(VALUE, 0, 0, 30);
    asm.ret();
    // No normal single: a denormal by shifting, or nothing.
    asm.fill_here(small);
    asm.and_const(VALUE, VALUE, 0x8000_0000, ZR);
    asm.cmp_const(1, 874, ZR);
    let nothing = asm.b_if(Cond::Lo);
    asm.ubfx(0, 0, 0, 23);
    asm.orr_const(0, 0, 0x80_0000, ZR);
    asm.sub_const(1, 1, 897);
    asm.sub(1, ZR, 1);
    asm.lsr_x(0, 0, 1);
    asm.orr(VALUE, VALUE, 0);
    asm.fill_here(nothing);
    asm.ret();
}

fn enter(asm: &mut Asm) {
    asm.sub_x_const(SP, SP, 176);
    for (i, reg) in (19..31).step_by(2).enumerate() {
        asm.stp_x(reg, reg + 1, SP, i as i32 * 16);
    }
    for (i, reg) in (8..16).step_by(2).enumerate() {
        asm.stp_d(reg, reg + 1, SP, 96 + i as i32 * 16);
    }
    asm.sub_x_const(SP, SP, FRAME);
    asm.str_x(5, SP, CONSOLE_AT);
    asm.str_x(6, SP, CACHE_AT);
    asm.str_x(ZR, SP, WAITED_AT);
    asm.mov_x(CPU, 0);
    asm.mov_x(RAM, 1);
    asm.mov_x(TABLE, 2);
    asm.mov_x(CODE, 3);
    asm.set(LIMIT, RAM_BYTES as u32 - 256);
    asm.set(TWO, 2);
    asm.ldr(SLICE, CPU, offset_of!(Cpu, slice));
    asm.br(4);
}

fn leave(asm: &mut Asm) {
    asm.str(AT, CPU, offset_of!(Cpu, pc));
    asm.str(SLICE, CPU, offset_of!(Cpu, slice));
    asm.ldr_x(0, SP, WAITED_AT);
    asm.add_x_const(SP, SP, FRAME);
    for (i, reg) in (19..31).step_by(2).enumerate() {
        asm.ldp_x(reg, reg + 1, SP, i as i32 * 16);
    }
    for (i, reg) in (8..16).step_by(2).enumerate() {
        asm.ldp_d(reg, reg + 1, SP, 96 + i as i32 * 16);
    }
    asm.add_x_const(SP, SP, 176);
    asm.ret();
}

/// Calls Rust with the console, `AT` and `VALUE`; keeps every register that blocks use.
fn call_out(asm: &mut Asm, goal: u64) {
    let registers = [3, 5, 7, 9, 11, 13, 15];
    asm.sub_x_const(SP, SP, KEPT);
    asm.stp_x(WHERE, LINK, SP, 0);
    for (i, &reg) in registers.iter().enumerate() {
        asm.stp_x(reg, reg + 1, SP, 16 + i as i32 * 16);
    }
    for i in 0..14 {
        asm.stp_q(3 + 2 * i, 4 + 2 * i, SP, 128 + i as i32 * 32);
    }
    asm.str_q(31, SP, 128 + 14 * 32);
    asm.lsr_x_const(0, WHERE, 32);
    asm.sub(0, SLICE, 0);
    asm.str(0, CPU, offset_of!(Cpu, slice));
    asm.str(WHERE, CPU, offset_of!(Cpu, pc));
    asm.ldr_x(0, SP, KEPT as usize + CONSOLE_AT);
    asm.mov(1, AT);
    asm.mov_x(2, VALUE);
    asm.set_x(VALUE, goal);
    asm.blr(VALUE);
    asm.mov_x(VALUE, 0);
    asm.ldp_x(WHERE, LINK, SP, 0);
    for (i, &reg) in registers.iter().enumerate() {
        asm.ldp_x(reg, reg + 1, SP, 16 + i as i32 * 16);
    }
    for i in 0..14 {
        asm.ldp_q(3 + 2 * i, 4 + 2 * i, SP, 128 + i as i32 * 32);
    }
    asm.ldr_q(31, SP, 128 + 14 * 32);
    asm.ldr(SLICE, CPU, offset_of!(Cpu, slice));
    asm.lsr_x_const(0, WHERE, 32);
    asm.add(SLICE, SLICE, 0);
    asm.add_x_const(SP, SP, KEPT);
    asm.ret();
}

pub fn load_raw(asm: &mut Asm, size: usize, to: Reg, base: Reg, at: Reg) {
    match size {
        0 => asm.ldrb_at(to, base, at),
        1 => asm.ldrh_at(to, base, at),
        2 => asm.ldr_at(to, base, at),
        _ => asm.ldr_x_at(to, base, at),
    }
}

pub fn store_raw(asm: &mut Asm, size: usize, from: Reg, base: Reg, at: Reg) {
    match size {
        0 => asm.strb_at(from, base, at),
        1 => asm.strh_at(from, base, at),
        2 => asm.str_at(from, base, at),
        _ => asm.str_x_at(from, base, at),
    }
}

/// An access to the Wii's second memory, through its windows at 0x9000_0000 and
/// 0xD000_0000. It lies behind the first one.
fn in_more(asm: &mut Asm, size: usize, write: bool, model: Model) {
    if model == Model::GameCube {
        return;
    }
    asm.ubfx(0, AT, 26, 6);
    // The bit that tells the two windows apart does not matter.
    asm.and_const(0, 0, 0x2F, ZR);
    asm.cmp_const(0, 0x24, ZR);
    let elsewhere = asm.b_if(Cond::Ne);
    asm.ubfx(0, AT, 0, 26);
    asm.set(1, (MORE_BYTES - (1 << size)) as u32);
    asm.cmp(0, 1);
    let over_the_end = asm.b_if(Cond::Hi);
    asm.set(1, RAM_BYTES as u32);
    asm.add(0, 0, 1);
    if write {
        store_raw(asm, size, VALUE, RAM, 0);
    } else {
        load_raw(asm, size, VALUE, RAM, 0);
    }
    asm.ret();
    asm.fill_here(elsewhere);
    asm.fill_here(over_the_end);
}

/// An access that is not in main memory: the locked cache and the gather pipe are done
/// here, everything else in Rust.
fn access(asm: &mut Asm, size: usize, write: bool, calls: &Calls) {
    asm.ubfx(0, AT, 28, 4);
    asm.cmp_const(0, 0xE, 1);
    let elsewhere = asm.b_if(Cond::Ne);
    asm.and_const(0, AT, CACHE_BYTES as u32 - 1, ZR);
    asm.cmp_const(0, CACHE_BYTES as u32 - (1 << size), 1);
    let over_the_end = asm.b_if(Cond::Hi);
    asm.ldr_x(1, SP, CACHE_AT);
    if write {
        store_raw(asm, size, VALUE, 1, 0);
    } else {
        load_raw(asm, size, VALUE, 1, 0);
    }
    asm.ret();
    asm.fill_here(elsewhere);
    let mut full: Option<Hole> = None;
    if write {
        asm.and_const(0, AT, 0x3FFF_FFE0, 1);
        asm.set(1, 0x0C00_8000);
        asm.cmp(0, 1);
        let other = asm.b_if(Cond::Ne);
        asm.ldr(0, CPU, offset_of!(Cpu, pipe_bytes));
        asm.add_x_const(1, CPU, offset_of!(Cpu, pipe) as u32);
        store_raw(asm, size, VALUE, 1, 0);
        asm.add_const(0, 0, 1 << size, ZR);
        asm.str(0, CPU, offset_of!(Cpu, pipe_bytes));
        asm.cmp_const(0, 32, ZR);
        full = Some(asm.b_if(Cond::Cs));
        asm.ret();
        asm.fill_here(other);
    }
    asm.fill_here(over_the_end);
    call_out(
        asm,
        if write {
            calls.writes[size]
        } else {
            calls.reads[size]
        },
    );
    if let Some(full) = full {
        asm.fill_here(full);
        call_out(asm, calls.burst);
    }
}

/// Lets the interpreter run the instruction in `AT`. The block has written everything back
/// and expects nothing in registers. `WHERE` has the instruction's own address.
fn execute(asm: &mut Asm, goal: u64) {
    asm.lsr_x_const(26, WHERE, 32);
    asm.mov_x(27, LINK);
    asm.sub(0, SLICE, 26);
    asm.str(0, CPU, offset_of!(Cpu, slice));
    asm.str(WHERE, CPU, offset_of!(Cpu, pc));
    asm.ldr_x(0, SP, CONSOLE_AT);
    asm.mov(1, AT);
    asm.set_x(AT, goal);
    asm.blr(AT);
    asm.ldr(SLICE, CPU, offset_of!(Cpu, slice));
    asm.add(SLICE, SLICE, 26);
    asm.br(27);
}
