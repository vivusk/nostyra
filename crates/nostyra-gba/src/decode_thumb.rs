//! From Thumb opcodes to handlers.

use crate::code::{Handler, Op, JUMPS, NEEDS_PC};
use crate::console::Console;
use crate::idle_loop::is_waiting_loop;
use crate::ops_flow::*;
use crate::ops_memory::*;
use crate::ops_thumb::*;

pub fn decode_thumb(m: &mut Console, opcode: u16, address: u32) -> Op {
    let bits = |at: u32| (opcode >> at & 7) as u8;
    let (rd, rb, rn) = (bits(0), bits(3), bits(6));
    let imm5 = u32::from(opcode >> 6 & 31);
    let imm8 = u32::from(opcode & 0xFF);
    let high = bits(8);
    match opcode >> 11 {
        0 if imm5 == 0 => Op::new(shift_left::<true>, rd, rb, 0, 0),
        0 => Op::new(shift_left::<false>, rd, rb, 0, imm5),
        1 | 2 => {
            let by = if imm5 == 0 { 32 } else { imm5 };
            let run: Handler = if opcode >> 11 == 1 {
                shift_right::<false>
            } else {
                shift_right::<true>
            };
            Op::new(run, rd, rb, 0, by)
        }
        3 => {
            let run: Handler = match opcode >> 9 & 3 {
                0 => add_registers,
                1 => subtract_registers,
                2 => add_number,
                _ => subtract_number,
            };
            Op::new(run, rd, rb, rn, u32::from(rn))
        }
        4 => Op::new(move_number, high, high, 0, imm8),
        5 => Op::new(compare_number, high, high, 0, imm8),
        6 => Op::new(add_number, high, high, 0, imm8),
        7 => Op::new(subtract_number, high, high, 0, imm8),
        8 if opcode & 0x400 == 0 => calculate(opcode >> 6 & 15, rd, rb),
        8 => with_high_registers(opcode),
        9 => {
            let from = (address.wrapping_add(4) & !3).wrapping_add(imm8 * 4);
            constant(m, high, from)
        }
        10 | 11 => {
            let run: Handler = match opcode >> 9 & 7 {
                0 => store_indexed::<WORD>,
                1 => store_indexed::<HALF>,
                2 => store_indexed::<BYTE>,
                3 => load_indexed::<SIGNED_BYTE>,
                4 => load_indexed::<WORD>,
                5 => load_indexed::<HALF>,
                6 => load_indexed::<BYTE>,
                _ => load_indexed::<SIGNED_HALF>,
            };
            Op::new(run, rd, rb, rn, 0)
        }
        12 => Op::new(store::<WORD>, rd, rb, 0, 4 * imm5),
        13 => Op::new(load::<WORD>, rd, rb, 0, 4 * imm5),
        14 => Op::new(store::<BYTE>, rd, rb, 0, imm5),
        15 => Op::new(load::<BYTE>, rd, rb, 0, imm5),
        16 => Op::new(store::<HALF>, rd, rb, 0, 2 * imm5),
        17 => Op::new(load::<HALF>, rd, rb, 0, 2 * imm5),
        18 => Op::new(store::<WORD>, high, 13, 0, 4 * imm8),
        19 => Op::new(load::<WORD>, high, 13, 0, 4 * imm8),
        20 => Op::new(
            set_number,
            high,
            0,
            0,
            (address.wrapping_add(4) & !3).wrapping_add(4 * imm8),
        ),
        21 => Op::new(plain_add_number, high, 13, 0, 4 * imm8),
        22 | 23 => stack(opcode),
        24 | 25 => {
            let size = 4 * imm8.count_ones() as u8;
            match (opcode >> 11 & 1 != 0, imm8) {
                (false, 0) => Op::new(store_nothing, 0, high, 0, 0).with(NEEDS_PC),
                (true, 0) => Op::new(load_nothing, 0, high, 0, 0).with(JUMPS),
                (false, _) => Op::new(store_ascending, 0, high, size, imm8),
                (true, _) => Op::new(load_ascending, 0, high, size, imm8),
            }
        }
        26 | 27 => {
            let target = address
                .wrapping_add(4)
                .wrapping_add((imm8 as u8 as i8 as u32) << 1);
            match (opcode >> 8 & 15) as u8 {
                14 => Op::new(undefined, 0, 0, 0, 0).with(JUMPS),
                15 => Op::new(software_interrupt, 0, 0, 0, 0).with(JUMPS),
                condition => {
                    let waits = is_waiting_loop(m, target, address);
                    Op::new(branch_if(condition, waits), 0, 0, 0, target).with(JUMPS)
                }
            }
        }
        28 => {
            let offset = i32::from(opcode << 5) << 16 >> 20;
            let target = address.wrapping_add(4).wrapping_add(offset as u32);
            let run: Handler = if is_waiting_loop(m, target, address) {
                branch::<true>
            } else {
                branch::<false>
            };
            Op::new(run, 0, 0, 0, target).with(JUMPS)
        }
        30 => {
            let upper = (i32::from(opcode << 5) << 16 >> 21) << 12;
            let base = address.wrapping_add(4).wrapping_add(upper as u32);
            // Usually the second half follows. Both in one, if they lie in the same page.
            if address & 0x3FF < 0x3FE {
                let next = m.opcode16(address + 2);
                if next >> 11 == 31 {
                    let target = base.wrapping_add(u32::from(next & 0x7FF) << 1);
                    return Op::new(call, 0, 0, 0, target).with(JUMPS);
                }
            }
            Op::new(set_number, 14, 0, 0, base)
        }
        31 => Op::new(call_second_half, 0, 0, 0, u32::from(opcode & 0x7FF) << 1).with(JUMPS),
        _ => Op::new(undefined, 0, 0, 0, 0).with(JUMPS),
    }
}

/// A word near the instruction. In the cartridge it never changes.
pub fn constant(m: &mut Console, register: u8, from: u32) -> Op {
    let in_rom = (8..14).contains(&(from >> 24)) && (from & 0x1FF_FFFF) + 4 <= m.rom_size;
    if in_rom {
        let value = m.opcode32(from);
        Op::new(load_constant, register, 0, (from >> 24) as u8, value)
    } else {
        Op::new(load_at, register, 0, 0, from)
    }
}

fn calculate(kind: u16, rd: u8, rs: u8) -> Op {
    let run: Handler = match kind {
        0 => logic::<AND>,
        1 => logic::<XOR>,
        2 => shift_register::<LSL>,
        3 => shift_register::<LSR>,
        4 => shift_register::<ASR>,
        5 => add_with_carry,
        6 => subtract_with_carry,
        7 => shift_register::<ROR>,
        8 => logic::<TEST>,
        9 => negate,
        10 => compare_registers,
        11 => compare_negative,
        12 => logic::<OR>,
        13 => multiply,
        14 => logic::<CLEAR>,
        _ => logic::<NOT>,
    };
    Op::new(run, rd, rd, rs, 0)
}

fn with_high_registers(opcode: u16) -> Op {
    let rd = (opcode & 7 | opcode >> 4 & 8) as u8;
    let rs = (opcode >> 3 & 15) as u8;
    let to_pc = rd == 15;
    let run: Handler = match opcode >> 8 & 3 {
        0 if to_pc => add_to_pc,
        0 => plain_add,
        1 => compare_registers,
        2 if to_pc => move_to_pc,
        2 => plain_move,
        _ => branch_exchange,
    };
    let is_exchange = opcode >> 8 & 3 == 3;
    let jumps = is_exchange || to_pc && opcode >> 8 & 3 != 1;
    let mut flags = if jumps { JUMPS } else { 0 };
    if rs == 15 || to_pc && !is_exchange {
        flags |= NEEDS_PC;
    }
    Op::new(run, rd, rd, rs, 0).with(flags)
}

fn stack(opcode: u16) -> Op {
    let list = u32::from(opcode & 0xFF);
    let extra = opcode >> 8 & 1 != 0;
    let bytes = |list: u32| 4 * list.count_ones() as u8;
    match opcode >> 9 & 7 {
        0 if !extra => {
            let by = u32::from(opcode & 0x7F) * 4;
            let by = if opcode & 0x80 != 0 {
                by.wrapping_neg()
            } else {
                by
            };
            Op::new(plain_add_number, 13, 13, 0, by)
        }
        2 => {
            let list = list | u32::from(extra) << 14;
            Op::new(push, 0, 0, bytes(list), list)
        }
        6 if extra => {
            let list = list | 1 << 15;
            Op::new(pop_with_pc, 0, 0, bytes(list), list).with(JUMPS)
        }
        6 => Op::new(pop, 0, 0, bytes(list), list),
        _ => Op::new(undefined, 0, 0, 0, 0).with(JUMPS),
    }
}
