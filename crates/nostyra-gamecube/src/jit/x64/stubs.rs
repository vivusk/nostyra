//! Code at the start of the code memory that all blocks share.

use std::mem::offset_of;

use super::arithmetic::{Alu, Shift};
use super::asm::{Asm, Cond, Hole, Place};
use super::asm::{RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use crate::bus::CACHE_BYTES;
use crate::cpu::Cpu;
use crate::jit::memory::Calls;
use crate::jit::regs::Reg;
use crate::jit::{STALE, WAITS};
use crate::model::{Model, MORE_BYTES, RAM_BYTES};

// Registers with a fixed use.

/// The value of a slow access, and a spare one.
pub const VALUE: Reg = RAX;
/// The address of an access, or the program counter on the way out.
pub const AT: Reg = RCX;
/// The place in memory of an access, and a spare one.
pub const PLACE: Reg = RDX;
const RAM: Reg = RBX;
const CPU: Reg = RBP;

/// `CPU` points into the middle of the processor's state: constants from -128 to 127 are
/// shorter, and so the integer registers and what follows them are near.
const MIDDLE: usize = offset_of!(Cpu, cr);

/// A field of the processor's state.
pub fn field(offset: usize) -> Place {
    Place::At(CPU, offset as i32 - MIDDLE as i32)
}

/// Memory at the place in `PLACE` and a constant.
pub fn ram(offset: usize) -> Place {
    Place::Sum(RAM, PLACE, offset as i32)
}

/// Memory at a known place.
pub fn ram_at(place: u32) -> Place {
    Place::At(RAM, place as i32)
}

// The frame: the console, its locked cache, why the code comes back, the table of blocks,
// the start of the code memory, and the cycles before a call out of a block.
const CONSOLE_AT: i32 = 0;
const CACHE_AT: i32 = 8;
const WHY_AT: i32 = 16;
const TABLE_AT: i32 = 24;
const CODE_AT: i32 = 32;
const CYCLES_AT: i32 = 40;
/// With the registers and the address before it, a multiple of 16.
const FRAME: i32 = 56;

/// Something in the frame, for code that was called `calls` times deep.
fn frame(at: i32, calls: i32) -> Place {
    Place::At(RSP, at + 8 * calls)
}

pub const TABLE: Place = Place::At(RSP, TABLE_AT);
pub const CODE: Place = Place::At(RSP, CODE_AT);
/// Blocks put the cycles up to and with the present instruction here before they call.
pub const CYCLES: Place = Place::At(RSP, CYCLES_AT);

/// Registers that Rust keeps, and those that a call out of a block has to keep: the
/// address and all others that blocks use.
const KEPT_BY_RUST: [Reg; 6] = [RBX, RBP, 12, 13, 14, 15];
const KEPT: [Reg; 7] = [RCX, RSI, RDI, 8, 9, 10, 11];
const KEPT_FLOATS: std::ops::Range<Reg> = 2..16;
const KEPT_BYTES: i32 = 14 * 16 + 7 * 8;

/// The largest and smallest exponents of the scales of quantized numbers.
const SCALES: std::ops::RangeInclusive<i32> = -32..=32;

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
    /// Lets the interpreter run the instruction in `AT`, and keeps no register.
    pub execute: usize,
    /// The same, but keeps all registers.
    pub lend: usize,
    /// Makes the bits of a single from those of a double in `VALUE`, as `stfs` does it.
    pub cut: usize,
    /// The same for the pair in vector register 0: the first is the upper half.
    pub cut_pair: usize,
    pub constants: Constants,
}

/// Places of constants for vector instructions, each for both numbers of a pair.
#[derive(Default, Clone)]
pub struct Constants {
    pub sign: usize,
    pub all_but_sign: usize,
    pub one: usize,
    /// What `fctiw` puts above its result.
    pub integer: usize,
    /// The largest integer of 32 bits.
    pub largest: usize,
    /// The largest number of the quantized formats 4 to 7, as four singles.
    limits: usize,
    scales: usize,
}

impl Constants {
    pub fn limit(&self, format: u32) -> Place {
        Place::Code(self.limits + (format as usize - 4) * 16)
    }

    /// Two to the power of `exponent`, as one single.
    pub fn scale(&self, exponent: i32) -> Place {
        Place::Code(self.scales + (exponent - SCALES.start()) as usize * 4)
    }
}

pub fn build(asm: &mut Asm, calls: &Calls, model: Model) -> Stubs {
    let mut stubs = Stubs::default();
    leave(asm);
    for (stub, why) in [(&mut stubs.wait, WAITS), (&mut stubs.stale, STALE)] {
        *stub = asm.here();
        asm.store_const(frame(WHY_AT, 0), why as u32);
        asm.jump(stubs.leave);
    }
    for size in 0..4 {
        stubs.reads[size] = asm.here();
        in_more(asm, size, false, model);
        read(asm, size, calls);
        stubs.writes[size] = asm.here();
        in_more(asm, size, true, model);
        write(asm, size, calls);
    }
    stubs.execute = asm.here();
    execute(asm, calls.execute);
    stubs.lend = asm.here();
    call_out(asm, calls.execute);
    stubs.cut = asm.here();
    cut(asm);
    stubs.cut_pair = asm.here();
    cut_pair(asm, stubs.cut);
    stubs.enter = asm.here();
    enter(asm);
    stubs.constants = constants(asm);
    stubs
}

fn constants(asm: &mut Asm) -> Constants {
    let mut pair = |first: u64, second: u64| {
        asm.align(16);
        let at = asm.here();
        asm.bytes(&first.to_le_bytes());
        asm.bytes(&second.to_le_bytes());
        at
    };
    let single = |value: f32| u64::from(value.to_bits()) * 0x1_0000_0001;
    let one = 1f64.to_bits();
    let mut constants = Constants {
        sign: pair(1 << 63, 1 << 63),
        all_but_sign: pair(!(1 << 63), !(1 << 63)),
        one: pair(one, one),
        integer: pair(0xFFF8 << 48, 0),
        largest: pair(f64::from(i32::MAX).to_bits(), 0),
        ..Default::default()
    };
    let limits = [255.0, 65535.0, 127.0, 32767.0].map(|limit| pair(single(limit), single(limit)));
    constants.limits = limits[0];
    constants.scales = asm.here();
    for exponent in SCALES {
        asm.bytes(&(((127 + exponent) as u32) << 23).to_le_bytes());
    }
    constants
}

fn enter(asm: &mut Asm) {
    for reg in KEPT_BY_RUST {
        asm.push(reg);
    }
    asm.alu_x_const(Alu::Sub, RSP, FRAME as u32);
    // The first six come in registers, the last one lies above the way back.
    asm.lea_x(RBP, Place::At(RDI, MIDDLE as i32));
    asm.mov_x(RBX, RSI);
    asm.store(3, frame(TABLE_AT, 0), RDX);
    asm.store(3, frame(CODE_AT, 0), RCX);
    asm.store(3, frame(CONSOLE_AT, 0), 9);
    asm.mov_x(RAX, Place::At(RSP, FRAME + 6 * 8 + 8));
    asm.store(3, frame(CACHE_AT, 0), RAX);
    asm.set(RAX, 0);
    asm.store(3, frame(WHY_AT, 0), RAX);
    asm.jump_reg(8);
}

fn leave(asm: &mut Asm) {
    asm.store(2, field(offset_of!(Cpu, pc)), AT);
    asm.mov_x(RAX, frame(WHY_AT, 0));
    asm.alu_x_const(Alu::Add, RSP, FRAME as u32);
    for reg in KEPT_BY_RUST.into_iter().rev() {
        asm.pop(reg);
    }
    asm.ret();
}

/// The cycles of the block so far go off the slice, or back onto it.
fn count(asm: &mut Asm, what: Alu, calls: i32) {
    asm.mov(RDX, frame(CYCLES_AT, calls));
    asm.alu_store(what, field(offset_of!(Cpu, slice)), RDX);
}

/// Calls Rust with the console, `AT` and `VALUE`; keeps every register that blocks use.
fn call_out(asm: &mut Asm, goal: u64) {
    // In multiples of eight bytes, as `frame` has it.
    let deep = 1 + KEPT_BYTES / 8;
    asm.alu_x_const(Alu::Sub, RSP, KEPT_BYTES as u32);
    let float = |reg: Reg| Place::At(RSP, (reg as i32 - 2) * 16);
    let integer = |i: usize| Place::At(RSP, 14 * 16 + i as i32 * 8);
    for reg in KEPT_FLOATS {
        asm.store_pair(float(reg), reg);
    }
    for (i, reg) in KEPT.into_iter().enumerate() {
        asm.store(3, integer(i), reg);
    }
    count(asm, Alu::Sub, deep);
    asm.mov_x(RDI, frame(CONSOLE_AT, deep));
    asm.mov(RSI, AT);
    asm.mov_x(RDX, VALUE);
    asm.set_x(RAX, goal);
    asm.call_reg(RAX);
    count(asm, Alu::Add, deep);
    for reg in KEPT_FLOATS {
        asm.load_pair(reg, float(reg));
    }
    for (i, reg) in KEPT.into_iter().enumerate() {
        asm.mov_x(reg, integer(i));
    }
    asm.alu_x_const(Alu::Add, RSP, KEPT_BYTES as u32);
    asm.ret();
}

/// Lets the interpreter run the instruction in `AT`. The block has written everything back
/// and expects nothing in registers.
fn execute(asm: &mut Asm, goal: u64) {
    // A call wants the stack at a multiple of 16.
    asm.push(RAX);
    count(asm, Alu::Sub, 2);
    asm.mov_x(RDI, frame(CONSOLE_AT, 2));
    asm.mov(RSI, AT);
    asm.set_x(RAX, goal);
    asm.call_reg(RAX);
    count(asm, Alu::Add, 2);
    asm.pop(RAX);
    asm.ret();
}

/// Goes on if the address in `AT` is in the locked cache, with its place there in `PLACE`.
/// Gives the jumps for all other addresses.
fn in_cache(asm: &mut Asm, size: usize) -> [Hole; 2] {
    asm.rotate_right(false, PLACE, AT, 28);
    asm.alu_const(Alu::And, PLACE, 15);
    asm.alu_const(Alu::Cmp, PLACE, 0xE);
    let elsewhere = asm.jump_if(Cond::NotEqual);
    asm.mov(PLACE, AT);
    asm.alu_const(Alu::And, PLACE, CACHE_BYTES as u32 - 1);
    asm.alu_const(Alu::Cmp, PLACE, CACHE_BYTES as u32 - (1 << size));
    let over_the_end = asm.jump_if(Cond::Above);
    asm.alu_x(Alu::Add, PLACE, frame(CACHE_AT, 1));
    [elsewhere, over_the_end]
}

/// An access to the Wii's second memory, through its windows at 0x9000_0000 and
/// 0xD000_0000. It lies behind the first one.
fn in_more(asm: &mut Asm, size: usize, write: bool, model: Model) {
    if model == Model::GameCube {
        return;
    }
    asm.mov(PLACE, AT);
    // The bit that tells the two windows apart does not matter.
    asm.alu_const(Alu::And, PLACE, 0xBC00_0000);
    asm.alu_const(Alu::Cmp, PLACE, 0x9000_0000);
    let elsewhere = asm.jump_if(Cond::NotEqual);
    asm.mov(PLACE, AT);
    asm.alu_const(Alu::And, PLACE, MORE_BYTES as u32 - 1);
    asm.alu_const(Alu::Cmp, PLACE, (MORE_BYTES - (1 << size)) as u32);
    let over_the_end = asm.jump_if(Cond::Above);
    if write {
        asm.store(size, ram(RAM_BYTES), VALUE);
    } else {
        asm.load(size, VALUE, ram(RAM_BYTES));
    }
    asm.ret();
    asm.fill_here(elsewhere);
    asm.fill_here(over_the_end);
}

/// Reads that are not in main memory: the locked cache is done here, everything else in
/// Rust.
fn read(asm: &mut Asm, size: usize, calls: &Calls) {
    let others = in_cache(asm, size);
    asm.load(size, VALUE, Place::At(PLACE, 0));
    asm.ret();
    for hole in others {
        asm.fill_here(hole);
    }
    call_out(asm, calls.reads[size]);
}

/// Writes likewise, and the gather pipe as well.
fn write(asm: &mut Asm, size: usize, calls: &Calls) {
    let others = in_cache(asm, size);
    asm.store(size, Place::At(PLACE, 0), VALUE);
    asm.ret();
    for hole in others {
        asm.fill_here(hole);
    }
    asm.mov(PLACE, AT);
    asm.alu_const(Alu::And, PLACE, 0x3FFF_FFE0);
    asm.alu_const(Alu::Cmp, PLACE, 0x0C00_8000);
    let other = asm.jump_if(Cond::NotEqual);
    let bytes = field(offset_of!(Cpu, pipe_bytes));
    asm.mov(PLACE, bytes);
    let pipe = offset_of!(Cpu, pipe) as i32 - MIDDLE as i32;
    asm.store(size, Place::Sum(CPU, PLACE, pipe), VALUE);
    asm.alu_const(Alu::Add, PLACE, 1 << size);
    asm.store(2, bytes, PLACE);
    asm.alu_const(Alu::Cmp, PLACE, 32);
    let full = asm.jump_if(Cond::NotBelow);
    asm.ret();
    asm.fill_here(other);
    call_out(asm, calls.writes[size]);
    asm.fill_here(full);
    call_out(asm, calls.burst);
}

/// See `float::store_single`.
fn cut(asm: &mut Asm) {
    asm.rotate_right(true, RDX, RAX, 52);
    asm.alu_const(Alu::And, RDX, 0x7FF);
    asm.alu_const(Alu::Cmp, RDX, 896);
    let small = asm.jump_if(Cond::NotAbove);
    asm.rotate_right(true, RDX, RAX, 32);
    asm.alu_const(Alu::And, RDX, 0xC000_0000);
    asm.shift_x_const(Shift::Right, RAX, 29);
    asm.alu_const(Alu::And, RAX, 0x3FFF_FFFF);
    asm.alu(Alu::Or, RAX, RDX);
    asm.ret();
    // No normal single: a denormal by shifting, or nothing.
    asm.fill_here(small);
    asm.alu_const(Alu::Cmp, RDX, 874);
    let nothing = asm.jump_if(Cond::Below);
    asm.push(RCX);
    asm.set(RCX, 897);
    asm.alu(Alu::Sub, RCX, RDX);
    asm.rotate_right(true, RDX, RAX, 32);
    asm.alu_const(Alu::And, RDX, 0x8000_0000);
    asm.shift_x_const(Shift::Right, RAX, 29);
    asm.alu_const(Alu::And, RAX, 0x7F_FFFF);
    asm.alu_const(Alu::Or, RAX, 0x80_0000);
    asm.shift_by(Shift::Right, false, RAX, RAX, RCX);
    asm.alu(Alu::Or, RAX, RDX);
    asm.pop(RCX);
    asm.ret();
    asm.fill_here(nothing);
    asm.shift_x_const(Shift::Right, RAX, 32);
    asm.alu_const(Alu::And, RAX, 0x8000_0000);
    asm.ret();
}

fn cut_pair(asm: &mut Asm, cut: usize) {
    asm.double_of(RAX, 0);
    asm.call(cut);
    asm.shift_x_const(Shift::Left, RAX, 32);
    asm.push(RAX);
    asm.unpckhpd(0, 0, 0);
    asm.double_of(RAX, 0);
    asm.call(cut);
    asm.pop(RDX);
    asm.alu_x(Alu::Or, RAX, RDX);
    asm.ret();
}
