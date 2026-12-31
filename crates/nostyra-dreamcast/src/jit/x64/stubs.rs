//! Code at the start of the code memory that all blocks share.

use std::mem::offset_of;

use nostyra_jit_kit::x64::writer::Place::{At, Code};
use nostyra_jit_kit::x64::writer::{
    Alu, Hard, Place, Writer, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP,
};

use super::asm::Asm;
use super::registers::{CODE_AT, FLAG, MARKS, PROGRAM, TABLE_AT};
use super::NEAREST;
use crate::cpu::Cpu;
use crate::jit::translate::{other_place, LOOK};

/// The frame: the console, the machine's own rounding, and what `registers` puts there.
/// While blocks run, the stack pointer is a multiple of 16.
const CONSOLE_AT: i32 = 0;
const ROUNDING_AT: i32 = 8;
const FRAME: i32 = 40;
/// What the caller's side of the calling convention wants back.
const KEPT: [Hard; 6] = [RBX, RBP, 12, 13, 14, 15];
/// The value of an access, or what `execute` has to do.
const VALUE: Hard = 10;

/// Constants, behind the jump at place 0. Four times each.
const CONSTANTS: usize = 16;
pub const ABSOLUTE: Place = Code(CONSTANTS);
/// What is added to these stays what it is, but denormals become zero.
pub const MINUS_ZEROS: Place = Code(CONSTANTS + 16);
/// 2 to the power of 31.
pub const TOO_LARGE: Place = Code(CONSTANTS + 32);
pub const ROUNDING_TO_NEAREST: Place = Code(CONSTANTS + 48);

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
    /// See `numbers`: FTRV for each vector, and FRCHG.
    pub transforms: [usize; 4],
    pub swap_banks: usize,
}

pub fn build(asm: &mut Asm, execute: u64) -> Stubs {
    let mut stubs = Stubs::default();
    // Empty entries of the table lead here: a program may jump to their address, too.
    let empty = asm.out.jump_somewhere();
    asm.out.code.resize(CONSTANTS, 0xCC);
    for value in [!(1 << 31), 1 << 31, 0x4F00_0000, NEAREST] {
        for _ in 0..4 {
            asm.out.bytes(&u32::to_le_bytes(value));
        }
    }
    asm.out.land(empty);
    asm.set(0, LOOK);
    stubs.leave = asm.here();
    asm.out.store(2, At(RBP, offset_of!(Cpu, pc) as i32), RCX);
    save_registers(asm);
    leave(&mut asm.out);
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
        asm.transform_apart(n);
    }
    stubs.swap_banks = asm.here();
    asm.swap_banks_apart();
    stubs.execute = asm.here();
    call_out(asm, execute);
    stubs.enter = asm.here();
    enter(asm);
    stubs
}

/// The program's registers that are not in memory anyway, with their places.
fn own() -> impl Iterator<Item = (Hard, Place)> {
    let numbers = PROGRAM.into_iter().enumerate();
    let own = numbers.map(|(i, reg)| (reg, offset_of!(Cpu, r) + i * 4));
    own.chain([(FLAG, offset_of!(Cpu, t))])
        .map(|(reg, at)| (reg, At(RBP, at as i32)))
}

fn save_registers(asm: &mut Asm) {
    for (reg, place) in own() {
        asm.out.store(2, place, reg);
    }
    asm.save_numbers();
}

fn load_registers(asm: &mut Asm) {
    for (reg, place) in own() {
        asm.out.mov(reg, place);
    }
    asm.load_numbers();
}

fn enter(asm: &mut Asm) {
    for reg in KEPT {
        asm.out.push(reg);
    }
    asm.out.alu_const(Alu::Sub, true, RSP, FRAME);
    asm.out.store_rounding(At(RSP, ROUNDING_AT));
    // The seventh argument, behind the registers and the address to go back to.
    asm.out.mov_x(RAX, At(RSP, FRAME + 6 * 8 + 8));
    asm.out.store(3, At(RSP, CONSOLE_AT), RAX);
    asm.out.mov_x(RBP, RDI);
    asm.out.mov_x(RBX, RSI);
    asm.out.mov_x(MARKS, RDX);
    asm.out.store(3, At(RSP, TABLE_AT), RCX);
    asm.out.store(3, At(RSP, CODE_AT), 8);
    asm.out.mov_x(RAX, 9);
    load_registers(asm);
    asm.out.jump_reg(RAX);
}

/// The registers are in memory, and `rax` says why.
fn leave(out: &mut Writer) {
    out.load_rounding(At(RSP, ROUNDING_AT));
    out.alu_const(Alu::Add, true, RSP, FRAME);
    for reg in KEPT.into_iter().rev() {
        out.pop(reg);
    }
    out.ret();
}

fn call_out(asm: &mut Asm, execute: u64) {
    // Seen from in here, the frame is behind the address to go back to.
    const BY: i32 = 16;
    save_registers(asm);
    let out = &mut asm.out;
    out.alu_const(Alu::Sub, true, RSP, 8);
    out.load_rounding(At(RSP, BY + ROUNDING_AT));
    out.mov_x(RDI, At(RSP, BY + CONSOLE_AT));
    out.mov(RSI, RCX);
    out.mov_x(RDX, VALUE);
    out.set_x(RAX, execute);
    out.call_reg(RAX);
    out.alu_const(Alu::Add, true, RSP, 8);
    let leaves = asm.cbnz(0);
    load_registers(asm);
    asm.ret();
    asm.fill_here(leaves);
    asm.out.alu_const(Alu::Add, true, RSP, 8);
    leave(&mut asm.out);
}
