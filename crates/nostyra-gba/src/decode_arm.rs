//! From ARM opcodes to handlers.

use crate::code::{Handler, Op, JUMPS, NEEDS_PC};
use crate::console::Console;
use crate::decode_thumb::constant;
use crate::idle_loop::is_waiting_loop;
use crate::ops_arm::*;
use crate::ops_arm_memory::{block, swap, transfer};
use crate::ops_flow::*;
use crate::ops_memory::{BYTE, HALF, SIGNED_BYTE, SIGNED_HALF, WORD};
use crate::ops_thumb::{plain_add_number, set_number};

pub fn decode_arm(m: &mut Console, opcode: u32, address: u32) -> Op {
    let condition = (opcode >> 28) as u8;
    // "Never", which later processors use for something else.
    if condition == 15 {
        return Op::new(plain_add_number, 0, 0, 0, 0);
    }
    if opcode >> 25 & 7 == 5 {
        let target = address
            .wrapping_add(8)
            .wrapping_add((((opcode << 8) as i32) >> 6) as u32);
        if opcode >> 24 & 1 != 0 {
            return Op::new(branch_with_link, 0, 0, 0, target)
                .with(JUMPS)
                .when(condition);
        }
        let waits = is_waiting_loop(m, target, address);
        return Op::new(branch_if(condition, waits), 0, 0, 0, target).with(JUMPS);
    }
    decode_rest(m, opcode, address).when(condition)
}

fn field(opcode: u32, at: u32) -> u8 {
    (opcode >> at & 15) as u8
}

fn decode_rest(m: &mut Console, opcode: u32, address: u32) -> Op {
    let nothing = Op::new(undefined, 0, 0, 0, 0).with(JUMPS);
    match opcode >> 25 & 7 {
        0 if opcode & 0x0FFF_FFF0 == 0x012F_FF10 => {
            let register = field(opcode, 0);
            Op::new(branch_exchange, 0, 0, register, 0).with(JUMPS | NEEDS_PC)
        }
        0 if opcode & 0x90 == 0x90 => multiply_or_halfword(opcode),
        0 | 1 if opcode >> 23 & 3 == 2 && opcode >> 20 & 1 == 0 => status(opcode),
        0 | 1 => calculate(opcode, address),
        3 if opcode & 0x10 != 0 => nothing,
        2 | 3 => single_transfer(m, opcode, address),
        4 => {
            let run: Handler = if opcode >> 20 & 1 != 0 {
                block::<true>
            } else {
                block::<false>
            };
            let list = opcode & 0xFFFF;
            let needs = if list == 0 || list >> 15 != 0 || field(opcode, 16) == 15 {
                JUMPS | NEEDS_PC
            } else {
                0
            };
            let kind = (opcode >> 20 & 31) as u8;
            Op::new(run, kind, field(opcode, 16), 0, list).with(needs)
        }
        7 if opcode >> 24 & 1 != 0 => Op::new(software_interrupt, 0, 0, 0, 0).with(JUMPS),
        _ => nothing,
    }
}

/// A shift by a number: its form, and how far.
fn shift(opcode: u32) -> (u8, u32) {
    let by = opcode >> 7 & 31;
    match (opcode >> 5 & 3, by) {
        (0, 0) => (REGISTER, 0),
        (0, _) => (LEFT, by),
        (1, 0) => (RIGHT, 32),
        (1, _) => (RIGHT, by),
        (2, 0) => (SIGNED_RIGHT, 32),
        (2, _) => (SIGNED_RIGHT, by),
        (_, 0) => (ROTATE_CARRY, 1),
        _ => (ROTATE, by),
    }
}

/// Kind, form of the second operand, and the instruction without its handler.
pub fn split_calculation(opcode: u32) -> (u8, u8, Op) {
    let kind = field(opcode, 21);
    let (form, imm) = if opcode >> 25 & 1 != 0 {
        let by = opcode >> 7 & 30;
        let value = (opcode & 0xFF).rotate_right(by);
        (if by == 0 { NUMBER } else { ROTATED }, value)
    } else if opcode & 0x10 != 0 {
        (BY_REGISTER, opcode >> 8 & 15 | (opcode >> 5 & 3) << 4)
    } else {
        shift(opcode)
    };
    let op = Op::new(
        undefined,
        field(opcode, 12),
        field(opcode, 16),
        field(opcode, 0),
        imm,
    );
    (kind, form, op)
}

fn calculate(opcode: u32, address: u32) -> Op {
    let (kind, form, mut op) = split_calculation(opcode);
    let sets_flags = opcode >> 20 & 1 != 0;
    if op.a() == 15 {
        return Op::new(calculate_pc, 0, 0, 0, opcode).with(JUMPS | NEEDS_PC);
    }
    if form <= ROTATED && !sets_flags {
        // Frequent, and with nothing left to do: MOV, MVN, and an address near R15.
        let pc = address.wrapping_add(8);
        let value = match (kind, op.b()) {
            (13, _) => Some(op.imm()),
            (15, _) => Some(!op.imm()),
            (4, 15) => Some(pc.wrapping_add(op.imm())),
            (2, 15) => Some(pc.wrapping_sub(op.imm())),
            _ => None,
        };
        if let Some(value) = value {
            return Op::new(set_number, op.a(), 0, 0, value);
        }
    }
    op.run = calculation(kind, sets_flags, form);
    let uses_pc = op.b() == 15 && kind != 13 && kind != 15 || form >= REGISTER && op.c() == 15;
    if uses_pc {
        op = op.with(NEEDS_PC);
    }
    op
}

fn status(opcode: u32) -> Op {
    let saved = opcode >> 22 & 1;
    if opcode >> 21 & 1 == 0 {
        return Op::new(read_status, field(opcode, 12), 0, 0, saved);
    }
    let is_number = opcode >> 25 & 1 != 0;
    let value = (opcode & 0xFF).rotate_right(opcode >> 7 & 30);
    let target = field(opcode, 16) | (saved as u8) << 7;
    Op::new(
        write_status,
        target,
        u8::from(!is_number),
        field(opcode, 0),
        value,
    )
    .with(JUMPS)
}

fn base_change(opcode: u32) -> u8 {
    match (opcode >> 24 & 1 != 0, opcode >> 21 & 1 != 0) {
        (true, false) => 0,
        (true, true) => 1,
        (false, _) => 2,
    }
}

fn single_transfer(m: &mut Console, opcode: u32, address: u32) -> Op {
    let (rd, rn) = (field(opcode, 12), field(opcode, 16));
    let loads = opcode >> 20 & 1 != 0;
    let up = opcode >> 23 & 1 != 0;
    let size = if opcode >> 22 & 1 != 0 { BYTE } else { WORD };
    let base = base_change(opcode);
    let (form, imm) = if opcode >> 25 & 1 != 0 {
        let (form, by) = shift(opcode);
        (form, by | u32::from(!up) << 8)
    } else {
        let offset = opcode & 0xFFF;
        (NUMBER, if up { offset } else { offset.wrapping_neg() })
    };
    if loads && rn == 15 && rd != 15 && form == NUMBER && base == 0 && size == WORD {
        let from = address.wrapping_add(8).wrapping_add(imm);
        if from & 3 == 0 {
            return constant(m, rd, from);
        }
    }
    let run = transfer(loads, size, form, base);
    let mut flags = if loads && rd == 15 { JUMPS } else { 0 };
    if rn == 15 || rd == 15 || form != NUMBER && field(opcode, 0) == 15 {
        flags |= NEEDS_PC;
    }
    Op::new(run, rd, rn, field(opcode, 0), imm).with(flags)
}

fn multiply_or_halfword(opcode: u32) -> Op {
    let [low, second, third, first] = [0, 8, 12, 16].map(|at| field(opcode, at));
    let flags = opcode >> 20 & 1 != 0;
    match opcode >> 5 & 3 {
        0 if opcode >> 24 & 1 != 0 => {
            let run: Handler = if opcode >> 22 & 1 != 0 {
                swap::<BYTE>
            } else {
                swap::<WORD>
            };
            Op::new(run, third, first, low, 0)
        }
        0 if opcode >> 23 & 1 != 0 => {
            let mut imm = u32::from(third);
            imm |= (opcode >> 21 & 1) << 4 | (opcode >> 22 & 1) << 5 | (opcode >> 20 & 1) << 6;
            Op::new(multiply_long, first, second, low, imm)
        }
        0 => {
            let added = if opcode >> 21 & 1 != 0 {
                u32::from(third) + 1
            } else {
                0
            };
            let run: Handler = if flags {
                multiply::<true>
            } else {
                multiply::<false>
            };
            Op::new(run, first, second, low, added)
        }
        kind => {
            let up = opcode >> 23 & 1 != 0;
            let (form, imm) = if opcode >> 22 & 1 != 0 {
                let offset = opcode >> 4 & 0xF0 | opcode & 15;
                (NUMBER, if up { offset } else { offset.wrapping_neg() })
            } else {
                (REGISTER, u32::from(!up) << 8)
            };
            let size = match kind {
                2 if flags => SIGNED_BYTE,
                3 if flags => SIGNED_HALF,
                _ => HALF,
            };
            let run = transfer(flags, size, form, base_change(opcode));
            let mut bits = if flags && third == 15 { JUMPS } else { 0 };
            if first == 15 || third == 15 {
                bits |= NEEDS_PC;
            }
            Op::new(run, third, first, low, imm).with(bits)
        }
    }
}

/// Whether an ARM opcode in a loop leaves memory and the way of the program alone.
pub fn is_harmless(opcode: u32) -> bool {
    let to_pc = field(opcode, 12) == 15;
    let loads = opcode >> 20 & 1 != 0;
    let calculates = opcode >> 23 & 3 != 2 || loads;
    let harmless = match opcode >> 25 & 7 {
        // Multiplications and loads of halfwords; not SWP and the stores.
        0 if opcode & 0x90 == 0x90 => {
            let multiplies = opcode & 0x60 == 0;
            multiplies && opcode >> 24 & 1 == 0 || !multiplies && loads && !to_pc
        }
        0 | 1 => calculates && !to_pc,
        2 => loads && !to_pc,
        3 => opcode & 0x10 == 0 && loads && !to_pc,
        _ => false,
    };
    harmless && opcode >> 28 != 15
}
