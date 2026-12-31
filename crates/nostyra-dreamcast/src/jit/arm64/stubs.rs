//! Code at the start of the code memory that all blocks share.

use std::mem::offset_of;

use nostyra_jit_kit::names::SP;

use super::asm::Asm;
use crate::cpu::Cpu;
use crate::jit::translate::names::{fr, r, Reg};
use crate::jit::translate::names::{AT, BASE, CODE, CPU, MARKS, RAM, SLICE, T, TABLE, VALUE, ZR};
use crate::jit::translate::{other_place, LOOK};

const LINK: Reg = 30;

/// The frame: the console, the machine's own rounding, where code begins, and the way back
/// out of `execute`.
const CONSOLE_AT: usize = 0;
const ROUNDING_AT: usize = 8;
const CODE_AT: usize = 16;
const LINK_AT: usize = 24;
const FRAME: i32 = 32;

#[derive(Default)]
pub struct Stubs {
    pub enter: usize,
    /// Leaves with the program counter in `AT`; register 0 says why.
    pub leave: usize,
    /// Lets the interpreter run an instruction: its address in `AT`, the rest in `VALUE`.
    pub execute: usize,
    /// See `other_place`: for loads and short stores by size, and for stores from 4 bytes on.
    pub places: [usize; 4],
    pub stores: [usize; 2],
    /// FTRV for each vector. Register 1 is 0, and the vector the same, if the result is not
    /// one of numbers.
    pub transforms: [usize; 4],
    pub swap_banks: usize,
}

pub fn build(asm: &mut Asm, execute: u64) -> Stubs {
    let mut stubs = Stubs::default();
    // Empty entries of the table lead here: a program may jump to their address, too.
    asm.set(0, LOOK);
    stubs.leave = asm.here();
    asm.str(AT, CPU, offset_of!(Cpu, pc));
    save_registers(asm);
    leave(asm);
    for size in 0..4 {
        stubs.places[size] = asm.here();
        other_place(asm, size, false);
    }
    for size in 2..4 {
        stubs.stores[size - 2] = asm.here();
        other_place(asm, size, true);
    }
    for n in 0..4 {
        stubs.transforms[n] = asm.here();
        transform(asm, n);
    }
    stubs.swap_banks = asm.here();
    swap_banks(asm);
    stubs.execute = asm.here();
    call_out(asm, execute);
    stubs.enter = asm.here();
    enter(asm);
    stubs
}

/// See `fpu::transform`: products and sums are rounded to the nearest number each, and
/// denormals count until the end.
fn transform(asm: &mut Asm, n: usize) {
    const NOTHING: Reg = 7;
    const SUM: Reg = 12;
    asm.minus_zeros(NOTHING);
    for i in 0..4 {
        asm.fadd_s(i as Reg, fr(n * 4 + i), NOTHING);
    }
    asm.add_x_const(1, CPU, offset_of!(Cpu, f) as i64 + 64, 0);
    asm.ldp_q(8, 9, 1, 0);
    asm.ldp_q(10, 11, 1, 32);
    asm.write_rounding(ZR);
    for i in 0..4 {
        asm.fmul_by_first(8 + i, 8 + i, i);
    }
    asm.zero_q(SUM);
    for i in 0..4 {
        asm.fadd(SUM, SUM, 8 + i);
    }
    asm.ldr(VALUE, CPU, offset_of!(Cpu, rounding));
    asm.write_rounding(VALUE);
    asm.fadd(SUM, SUM, NOTHING);
    asm.fcmeq(8, SUM, SUM);
    asm.uminv(8, 8);
    asm.fmov_w_s(1, 8);
    let other = asm.cbz(1);
    for i in 0..4 {
        asm.dup_s(fr(n * 4 + i), SUM, i as u32);
    }
    asm.fill_here(other);
    asm.ret();
}

fn swap_banks(asm: &mut Asm) {
    for i in (0..16).step_by(2) {
        let at = (offset_of!(Cpu, f) + 64 + i * 4) as i32;
        asm.ldp_s(0, 1, CPU, at);
        asm.stp_s(fr(i), fr(i + 1), CPU, at);
        asm.fmov_s(fr(i), 0);
        asm.fmov_s(fr(i + 1), 1);
    }
    asm.ret();
}

/// Everything of the program that lives in registers goes to memory.
fn save_registers(asm: &mut Asm) {
    for i in (0..16).step_by(2) {
        asm.stp(r(i), r(i + 1), CPU, (offset_of!(Cpu, r) + i * 4) as i32);
        asm.stp_s(fr(i), fr(i + 1), CPU, (offset_of!(Cpu, f) + i * 4) as i32);
    }
    asm.str(T, CPU, offset_of!(Cpu, t));
    asm.str(SLICE, CPU, offset_of!(Cpu, slice));
}

fn load_registers(asm: &mut Asm) {
    for i in (0..16).step_by(2) {
        asm.ldp(r(i), r(i + 1), CPU, (offset_of!(Cpu, r) + i * 4) as i32);
        asm.ldp_s(fr(i), fr(i + 1), CPU, (offset_of!(Cpu, f) + i * 4) as i32);
    }
    asm.ldr(T, CPU, offset_of!(Cpu, t));
    asm.ldr(SLICE, CPU, offset_of!(Cpu, slice));
    asm.ldr(VALUE, CPU, offset_of!(Cpu, rounding));
    asm.write_rounding(VALUE);
}

fn enter(asm: &mut Asm) {
    asm.add_sp(-160);
    for (i, reg) in (19..31).step_by(2).enumerate() {
        asm.stp_x(reg, reg + 1, SP, i as i32 * 16);
    }
    for (i, reg) in (8..16).step_by(2).enumerate() {
        asm.stp_d(reg, reg + 1, SP, 96 + i as i32 * 16);
    }
    asm.add_sp(-FRAME);
    asm.str_x(6, SP, CONSOLE_AT);
    asm.str_x(4, SP, CODE_AT);
    asm.read_rounding(VALUE);
    asm.str_x(VALUE, SP, ROUNDING_AT);
    asm.mov_x(CPU, 0);
    asm.mov_x(RAM, 1);
    asm.mov_x(MARKS, 2);
    asm.mov_x(TABLE, 3);
    asm.mov_x(CODE, 4);
    asm.mov_x(AT, 5);
    asm.set(BASE, 0x8C00_0000);
    load_registers(asm);
    asm.br(AT);
}

/// The registers are in memory, and register 0 says why.
fn leave(asm: &mut Asm) {
    asm.ldr_x(VALUE, SP, ROUNDING_AT);
    asm.write_rounding(VALUE);
    asm.add_sp(FRAME);
    for (i, reg) in (19..31).step_by(2).enumerate() {
        asm.ldp_x(reg, reg + 1, SP, i as i32 * 16);
    }
    for (i, reg) in (8..16).step_by(2).enumerate() {
        asm.ldp_d(reg, reg + 1, SP, 96 + i as i32 * 16);
    }
    asm.add_sp(160);
    asm.ret();
}

fn call_out(asm: &mut Asm, execute: u64) {
    save_registers(asm);
    asm.str_x(LINK, SP, LINK_AT);
    asm.ldr_x(0, SP, ROUNDING_AT);
    asm.write_rounding(0);
    asm.ldr_x(0, SP, CONSOLE_AT);
    asm.mov(1, AT);
    asm.mov_x(2, VALUE);
    asm.set_x(VALUE, execute);
    asm.blr(VALUE);
    let leaves = asm.cbnz(0);
    load_registers(asm);
    asm.ldr_x(CODE, SP, CODE_AT);
    asm.ldr_x(LINK, SP, LINK_AT);
    asm.ret();
    asm.fill_here(leaves);
    leave(asm);
}
