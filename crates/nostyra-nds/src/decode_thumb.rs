//! From Thumb opcodes to [`Op`]s.

use crate::decode_arm::pick;
use crate::op::{address, block, shift, Kind, Op, ALWAYS};

/// Like [`crate::decode_arm::decode_arm`].
pub fn decode_thumb(opcode: u16, at: u32, nine: bool) -> Op {
    let opcode = u32::from(opcode);
    let low = |at: u32| (opcode >> at & 7) as u8;
    let byte = opcode & 0xFF;
    let pc = at.wrapping_add(4);
    let load = if nine { 1 } else { 3 };
    let store = if nine { 1 } else { 2 };
    match opcode >> 12 {
        0 | 1 if opcode >> 11 & 3 == 3 => {
            let kind = if opcode >> 9 & 1 != 0 { 2 } else { 4 };
            if opcode >> 10 & 1 != 0 {
                pick(kind, true, None, [low(0), low(3), 0], low(6).into())
            } else {
                let form = Some(shift::LEFT);
                pick(kind, true, form, [low(0), low(3), low(6)], 0)
            }
            .costs(1)
        }
        0 | 1 => {
            let by = opcode >> 6 & 31;
            let (form, by) = match opcode >> 11 & 3 {
                0 => (shift::LEFT, by),
                1 => (shift::RIGHT, if by == 0 { 32 } else { by }),
                _ => (shift::SIGNED_RIGHT, if by == 0 { 32 } else { by }),
            };
            pick(13, true, Some(form), [low(0), 0, low(3)], by).costs(1)
        }
        2 | 3 => {
            let register = low(8);
            let kind = [13, 10, 4, 2][(opcode >> 11 & 3) as usize];
            pick(kind, true, None, [register, register, 0], byte).costs(1)
        }
        4 if opcode >> 10 & 3 == 0 => calculate(opcode, nine),
        4 if opcode >> 10 & 3 == 1 => high_registers(opcode, nine),
        4 => {
            let from = (pc & !3).wrapping_add(byte * 4);
            Op::new(Kind::LoadWordAt, [low(8), 0, 0, 0], from).costs(load)
        }
        5 => {
            use Kind::*;
            let (kind, cost) = match opcode >> 9 & 7 {
                0 => (StoreWordIndexed, store),
                1 => (StoreHalfIndexed, store),
                2 => (StoreByteIndexed, store),
                3 => (LoadSignedByteAny, load),
                4 => (LoadWordIndexed, load),
                5 => (LoadHalfIndexed, load),
                6 => (LoadByteIndexed, load),
                _ => (LoadSignedHalfAny, load),
            };
            Op::new(kind, [low(0), low(3), low(6), address::REGISTER], 0).costs(cost)
        }
        6..=8 => {
            use Kind::*;
            let offset = opcode >> 6 & 31;
            let (kinds, size) = match opcode >> 12 {
                6 => ([StoreWord, LoadWord], 4),
                7 => ([StoreByte, LoadByte], 1),
                _ => ([StoreHalf, LoadHalf], 2),
            };
            let loads = opcode >> 11 & 1;
            let cost = if loads != 0 { load } else { store };
            Op::new(kinds[loads as usize], [low(0), low(3), 0, 0], offset * size).costs(cost)
        }
        9 => {
            let (kind, cost) = if opcode >> 11 & 1 != 0 {
                (Kind::LoadWord, load)
            } else {
                (Kind::StoreWord, store)
            };
            Op::new(kind, [low(8), 13, 0, 0], byte * 4).costs(cost)
        }
        10 if opcode >> 11 & 1 == 0 => {
            let value = (pc & !3).wrapping_add(byte * 4);
            Op::new(Kind::MovNumber, [low(8), 0, 0, 0], value).costs(1)
        }
        10 => Op::new(Kind::AddNumber, [low(8), 13, 0, 0], byte * 4).costs(1),
        11 => stack(opcode, nine),
        12 => {
            let loads = opcode >> 11 & 1 != 0;
            let count = byte.count_ones();
            let kind = if loads {
                Kind::LoadMany
            } else {
                Kind::StoreMany
            };
            // A loaded base wins over the new address.
            let flags = block::UP | block::WRITE_BACK;
            Op::new(kind, [flags, low(8), 0, 0], byte).costs(many(count, loads, nine))
        }
        13 => match opcode >> 8 & 15 {
            15 => Op::new(Kind::SoftwareInterrupt, [0; 4], byte).costs(3),
            14 => Op::new(Kind::Undefined, [0; 4], 0).costs(1),
            cond => {
                let target = pc.wrapping_add((i32::from(byte as u8 as i8) * 2) as u32);
                Op::new(Kind::BranchIf, [0, 0, 0, cond as u8], target).costs(1)
            }
        },
        14 if opcode >> 11 & 1 == 0 => {
            let target = pc.wrapping_add(((opcode << 21) as i32 >> 20) as u32);
            Op::new(Kind::Branch, [0; 4], target).costs(3)
        }
        14 if nine => Op::new(Kind::CallSuffixExchange, [0; 4], (opcode & 0x7FF) * 2).costs(3),
        14 => Op::new(Kind::Undefined, [0; 4], 0).costs(1),
        _ if opcode >> 11 & 1 == 0 => {
            // First half of BL: the upper part of the way, into R14.
            let part = pc.wrapping_add(((opcode << 21) as i32 >> 9) as u32);
            Op::new(Kind::MovNumber, [14, 0, 0, 0], part).costs(1)
        }
        _ => Op::new(Kind::CallSuffix, [0; 4], (opcode & 0x7FF) * 2).costs(3),
    }
}

fn many(count: u32, loads: bool, nine: bool) -> u32 {
    match (nine, loads) {
        (true, _) => count.max(2),
        (false, true) => count + 2,
        (false, false) => count + 1,
    }
}

fn calculate(opcode: u32, nine: bool) -> Op {
    let (rd, rs) = ((opcode & 7) as u8, (opcode >> 3 & 7) as u8);
    let registers = [rd, rd, rs];
    let plain = Some(shift::LEFT);
    let by = |form| pick(13, true, Some(form), [rd, 0, rd], rs.into()).costs(2);
    let kind = match opcode >> 6 & 15 {
        2 => return by(shift::LEFT_BY),
        3 => return by(shift::RIGHT_BY),
        4 => return by(shift::SIGNED_RIGHT_BY),
        7 => return by(shift::ROTATE_BY),
        9 => return pick(3, true, None, [rd, rs, 0], 0).costs(1),
        13 => {
            let cost = if nine { 4 } else { 3 };
            return Op::new(Kind::Multiplys, [rd, rd, rs, 16], 0).costs(cost);
        }
        0 => 0,
        1 => 1,
        5 => 5,
        6 => 6,
        8 => 8,
        10 => 10,
        11 => 11,
        12 => 12,
        14 => 14,
        _ => 15,
    };
    pick(kind, true, plain, registers, 0).costs(1)
}

fn high_registers(opcode: u32, nine: bool) -> Op {
    let rd = (opcode & 7 | opcode >> 4 & 8) as u8;
    let rs = (opcode >> 3 & 15) as u8;
    let plain = Some(shift::LEFT);
    let op = match opcode >> 8 & 3 {
        3 => {
            let kind = if opcode & 0x80 != 0 && nine {
                Kind::BranchLinkExchangeRegister
            } else {
                Kind::BranchExchange
            };
            Op::new(kind, [0, 0, rs, 0], 0).costs(3)
        }
        1 => pick(10, true, plain, [0, rd, rs], 0).costs(1),
        // Into R15: ARM opcodes that do the same.
        2 if rd == 15 => match rs {
            15 => Op::new(Kind::CalculatePc, [0; 4], 0xE1A0_F00F).costs(3),
            _ => Op::new(Kind::BranchRegister, [0, 0, rs, 0], 0).costs(3),
        },
        0 if rd == 15 => Op::new(Kind::CalculatePc, [0; 4], 0xE08F_F000 | u32::from(rs)).costs(3),
        0 => pick(4, false, plain, [rd, rd, rs], 0).costs(1),
        _ => pick(13, false, plain, [rd, 0, rs], 0).costs(1),
    };
    if rs == 15 || rd == 15 {
        op.careful(ALWAYS)
    } else {
        op
    }
}

fn stack(opcode: u32, nine: bool) -> Op {
    let list = opcode & 0xFF;
    let count = (opcode & 0x1FF).count_ones();
    match opcode >> 8 & 15 {
        0 => {
            let offset = (opcode & 0x7F) * 4;
            let offset = if opcode & 0x80 != 0 {
                offset.wrapping_neg()
            } else {
                offset
            };
            Op::new(Kind::AddNumber, [13, 13, 0, 0], offset).costs(1)
        }
        4 | 5 => {
            let list = list | (opcode >> 8 & 1) << 14;
            let flags = block::BEFORE | block::WRITE_BACK;
            Op::new(Kind::StoreMany, [flags, 13, 0, 0], list).costs(many(count, false, nine))
        }
        12 | 13 => {
            let to_pc = opcode >> 8 & 1;
            let kind = if to_pc != 0 {
                Kind::LoadManyJump
            } else {
                Kind::LoadMany
            };
            let flags = block::UP | block::WRITE_BACK;
            let cost = many(count, true, nine) + 4 * to_pc;
            Op::new(kind, [flags, 13, 0, 0], list | to_pc << 15).costs(cost)
        }
        _ => Op::new(Kind::Undefined, [0; 4], 0).costs(1),
    }
}
