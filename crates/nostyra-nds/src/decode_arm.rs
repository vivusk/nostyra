//! From ARM opcodes to [`Op`]s.

use crate::op::{address, block, shift, Kind, Op, ALWAYS, LATE_PC};

fn field(opcode: u32, at: u32) -> u8 {
    (opcode >> at & 15) as u8
}

fn undefined() -> Op {
    Op::new(Kind::Undefined, [0; 4], 0).costs(1)
}

/// `at` is the opcode's address, `nine` whether it is for the ARM9. The cost is in the
/// processor's own cycles, without fetching.
pub fn decode_arm(opcode: u32, at: u32, nine: bool) -> Op {
    let cond = field(opcode, 28);
    let pc = at.wrapping_add(8);
    let offset = ((opcode << 8) as i32 >> 6) as u32;
    if cond == 15 {
        return match opcode >> 24 & 15 {
            _ if !nine => Op::new(Kind::Nop, [0; 4], 0).costs(1),
            10 | 11 => {
                let target = pc.wrapping_add(offset).wrapping_add(opcode >> 23 & 2);
                Op::new(Kind::BranchLinkExchange, [0; 4], target | 1).costs(3)
            }
            // PLD
            5 | 7 if opcode >> 20 & 7 == 5 => Op::new(Kind::Nop, [0; 4], 0).costs(1),
            _ => undefined(),
        };
    }
    if opcode >> 25 & 7 == 5 {
        let target = pc.wrapping_add(offset);
        if opcode >> 24 & 1 == 0 {
            return if cond == ALWAYS {
                Op::new(Kind::Branch, [0; 4], target).costs(3)
            } else {
                Op::new(Kind::BranchIf, [0, 0, 0, cond], target).costs(1)
            };
        }
        let op = Op::new(Kind::BranchLink, [0; 4], target).costs(3);
        return if cond == ALWAYS { op } else { op.careful(cond) };
    }
    let op = decode_rest(opcode, at, nine);
    if cond == ALWAYS {
        op
    } else if op.kind == Kind::Careful {
        Op {
            cond: cond | op.cond & LATE_PC,
            ..op
        }
    } else {
        op.careful(cond)
    }
}

fn decode_rest(opcode: u32, at: u32, nine: bool) -> Op {
    match opcode >> 25 & 7 {
        0 if opcode & 0x90 == 0x90 => multiply_or_halfword(opcode, nine),
        0 | 1 if opcode >> 23 & 3 == 2 && opcode >> 20 & 1 == 0 => status_and_more(opcode, nine),
        0 | 1 => calculate(opcode, at),
        3 if opcode & 0x10 != 0 => undefined(),
        2 | 3 => single_transfer(opcode, at, nine),
        4 => {
            let loads = opcode >> 20 & 1 != 0;
            let mut flags = 0;
            for (bit, flag) in [
                (21, block::WRITE_BACK),
                (22, block::USER),
                (23, block::UP),
                (24, block::BEFORE),
            ] {
                if opcode >> bit & 1 != 0 {
                    flags |= flag;
                }
            }
            let list = opcode & 0xFFFF;
            let kind = match (loads, list >> 15 != 0) {
                (true, true) => Kind::LoadManyJump,
                (true, false) => Kind::LoadMany,
                _ => Kind::StoreMany,
            };
            let count = list.count_ones();
            let cost = match (nine, loads) {
                (true, _) => count.max(2),
                (false, true) => count + 2,
                (false, false) => count + 1,
            };
            let jump = if kind == Kind::LoadManyJump { 4 } else { 0 };
            let op = Op::new(kind, [flags, field(opcode, 16), 0, 0], list).costs(cost + jump);
            if !loads && list >> 15 != 0 {
                op.careful(ALWAYS | LATE_PC)
            } else {
                op
            }
        }
        7 if opcode >> 24 & 1 != 0 => {
            Op::new(Kind::SoftwareInterrupt, [0; 4], opcode >> 16 & 0xFF).costs(3)
        }
        7 if opcode & 0x10 != 0 && nine => Op::new(Kind::Coprocessor, [0; 4], opcode).costs(2),
        _ => undefined(),
    }
}

/// A shift by a number: which, and how far.
fn shift_by_number(opcode: u32) -> (u8, u32) {
    let by = opcode >> 7 & 31;
    match (opcode >> 5 & 3, by) {
        (0, _) => (shift::LEFT, by),
        (1, 0) => (shift::RIGHT, 32),
        (1, _) => (shift::RIGHT, by),
        (2, 0) => (shift::SIGNED_RIGHT, 32),
        (2, _) => (shift::SIGNED_RIGHT, by),
        (_, 0) => (shift::ROTATE_CARRY, 1),
        _ => (shift::ROTATE, by),
    }
}

fn calculate(opcode: u32, at: u32) -> Op {
    let kind = field(opcode, 21);
    let sets_flags = opcode >> 20 & 1 != 0;
    let (rn, rd, rm) = (field(opcode, 16), field(opcode, 12), field(opcode, 0));
    let is_number = opcode >> 25 & 1 != 0;
    let by_register = !is_number && opcode & 0x10 != 0;
    let cost = if by_register { 2 } else { 1 };
    let tests = matches!(kind, 8..=11);
    if rd == 15 && !tests {
        if kind == 13 && !sets_flags && !is_number && opcode & 0xFF0 == 0 && rm != 15 {
            return Op::new(Kind::BranchRegister, [0, 0, rm, 0], 0).costs(3);
        }
        return Op::new(Kind::CalculatePc, [0; 4], opcode)
            .costs(3)
            .careful(ALWAYS);
    }
    let logic = matches!(kind, 0 | 1 | 8 | 9 | 12..);
    let (form, imm) = if is_number {
        let by = opcode >> 7 & 30;
        let value = (opcode & 0xFF).rotate_right(by);
        if by != 0 && sets_flags && logic {
            (Some(shift::ROTATED), value)
        } else {
            (None, value)
        }
    } else if by_register {
        let form = shift::LEFT_BY + (opcode >> 5 & 3) as u8;
        (Some(form), opcode >> 8 & 15)
    } else {
        let (form, by) = shift_by_number(opcode);
        (Some(form), by)
    };
    // The address of something close by.
    if is_number && rn == 15 && !sets_flags && matches!(kind, 2 | 4) {
        let pc = at.wrapping_add(8);
        let value = if kind == 4 {
            pc.wrapping_add(imm)
        } else {
            pc.wrapping_sub(imm)
        };
        return Op::new(Kind::MovNumber, [rd, 0, 0, 0], value).costs(1);
    }
    let op = pick(kind, sets_flags, form, [rd, rn, rm], imm).costs(cost);
    let uses_rn = !matches!(kind, 13 | 15);
    let uses_pc = uses_rn && rn == 15 || !is_number && rm == 15;
    if uses_pc {
        op.careful(ALWAYS | if by_register { LATE_PC } else { 0 })
    } else {
        op
    }
}

/// The `Op` of one of the sixteen calculations. `form` is a shift, or `None` for a number.
pub fn pick(kind: u8, sets_flags: bool, form: Option<u8>, [a, b, c]: [u8; 3], imm: u32) -> Op {
    use Kind::*;
    let plain = form == Some(shift::LEFT) && imm == 0;
    // Number, register, shifted; without a kind for plain registers `shifted` does it.
    let choose = |[number, register, shifted]: [Kind; 3]| match form {
        None => number,
        Some(_) if plain => register,
        _ => shifted,
    };
    let kinds = match (kind & 15, sets_flags) {
        (0, false) => [AndNumber, AndRegister, AndShifted],
        (0, true) => [AndsNumber, AndsRegister, AndsShifted],
        (1, false) => [EorNumber, EorRegister, EorShifted],
        (1, true) => [EorsNumber, EorsRegister, EorsShifted],
        (2, false) => [SubNumber, SubRegister, SubShifted],
        (2, true) => [SubsNumber, SubsRegister, SubsShifted],
        (3, false) => [RsbNumber, RsbShifted, RsbShifted],
        (3, true) => [RsbsNumber, RsbsShifted, RsbsShifted],
        (4, false) => [AddNumber, AddRegister, AddShifted],
        (4, true) => [AddsNumber, AddsRegister, AddsShifted],
        (5, false) => [AdcNumber, AdcShifted, AdcShifted],
        (5, true) => [AdcsNumber, AdcsShifted, AdcsShifted],
        (6, false) => [SbcNumber, SbcShifted, SbcShifted],
        (6, true) => [SbcsNumber, SbcsShifted, SbcsShifted],
        (7, false) => [RscNumber, RscShifted, RscShifted],
        (7, true) => [RscsNumber, RscsShifted, RscsShifted],
        (8, _) => [TstNumber, TstRegister, TstShifted],
        (9, _) => [TeqNumber, TeqShifted, TeqShifted],
        (10, _) => [CmpNumber, CmpRegister, CmpShifted],
        (11, _) => [CmnNumber, CmnShifted, CmnShifted],
        (12, false) => [OrrNumber, OrrRegister, OrrShifted],
        (12, true) => [OrrsNumber, OrrsRegister, OrrsShifted],
        (13, false) => [MovNumber, MovRegister, MovShifted],
        (13, true) => [MovsNumber, MovsRegister, MovsShifted],
        (14, false) => [BicNumber, BicRegister, BicShifted],
        (14, true) => [BicsNumber, BicsRegister, BicsShifted],
        (_, false) => [MovNumber, MvnRegister, MvnShifted],
        (_, true) => [MvnsNumber, MvnsRegister, MvnsShifted],
    };
    let chosen = choose(kinds);
    let imm = if chosen == MovNumber && kind == 15 {
        !imm
    } else {
        imm
    };
    let chosen = match (chosen, form) {
        (MovShifted, Some(shift::LEFT)) => LslNumber,
        (MovsShifted, Some(shift::LEFT)) => LslsNumber,
        (MovsShifted, Some(shift::RIGHT)) if imm < 32 => LsrsNumber,
        (MovsShifted, Some(shift::SIGNED_RIGHT)) if imm < 32 => AsrsNumber,
        _ => chosen,
    };
    Op::new(chosen, [a, b, c, form.unwrap_or(0)], imm)
}

fn status_and_more(opcode: u32, nine: bool) -> Op {
    let saved = (opcode >> 22 & 1) as u8;
    let rm = field(opcode, 0);
    let is_number = opcode >> 25 & 1 != 0;
    let writes = opcode >> 21 & 1 != 0;
    if is_number || opcode & 0xF0 == 0 {
        if !writes {
            return Op::new(Kind::ReadStatus, [field(opcode, 12), 0, 0, saved], 0).costs(1);
        }
        let value = (opcode & 0xFF).rotate_right(opcode >> 7 & 30);
        let fields = [field(opcode, 16), u8::from(!is_number), rm, saved];
        return Op::new(Kind::WriteStatus, fields, value).costs(1);
    }
    let kind = opcode >> 21 & 3;
    match opcode >> 4 & 15 {
        1 if kind == 1 => {
            let op = Op::new(Kind::BranchExchange, [0, 0, rm, 0], 0).costs(3);
            if rm == 15 {
                op.careful(ALWAYS)
            } else {
                op
            }
        }
        _ if !nine => undefined(),
        1 if kind == 3 => Op::new(Kind::CountZeros, [field(opcode, 12), 0, rm, 0], 0).costs(1),
        3 if kind == 1 => Op::new(Kind::BranchLinkExchangeRegister, [0, 0, rm, 0], 0).costs(3),
        5 => Op::new(Kind::Saturate, [0; 4], opcode).costs(1),
        8 | 10 | 12 | 14 => Op::new(Kind::MultiplyHalves, [0; 4], opcode).costs(1),
        _ => undefined(),
    }
}

/// `address::BEFORE`, `AFTER` or none, from the opcode's bits P and W.
fn base_change(opcode: u32) -> u8 {
    match (opcode >> 24 & 1 != 0, opcode >> 21 & 1 != 0) {
        (true, false) => 0,
        (true, true) => address::BEFORE,
        (false, _) => address::AFTER,
    }
}

/// Costs of loads and stores without their memory access.
fn transfer_cost(nine: bool, loads: bool) -> u32 {
    match (nine, loads) {
        (true, _) => 1,
        (false, true) => 3,
        (false, false) => 2,
    }
}

fn single_transfer(opcode: u32, at: u32, nine: bool) -> Op {
    let (rd, rn, rm) = (field(opcode, 12), field(opcode, 16), field(opcode, 0));
    let loads = opcode >> 20 & 1 != 0;
    let up = opcode >> 23 & 1 != 0;
    let byte = opcode >> 22 & 1 != 0;
    let change = base_change(opcode);
    let cost = transfer_cost(nine, loads);
    let by_register = opcode >> 25 & 1 != 0;
    let (d, imm) = if by_register {
        let (form, by) = shift_by_number(opcode);
        let down = if up { 0 } else { address::DOWN };
        (form | address::REGISTER | down | change, by)
    } else {
        let offset = opcode & 0xFFF;
        (change, if up { offset } else { offset.wrapping_neg() })
    };
    if loads && rd == 15 {
        let op = Op::new(Kind::LoadWordPc, [rd, rn, rm, d], imm).costs(cost + 4);
        return op.careful(ALWAYS);
    }
    if loads && !byte && rn == 15 && !by_register && change == 0 {
        let from = at.wrapping_add(8).wrapping_add(imm);
        return Op::new(Kind::LoadWordAt, [rd, 0, 0, 0], from).costs(cost);
    }
    let kinds = match (loads, byte) {
        (true, false) => [Kind::LoadWord, Kind::LoadWordIndexed, Kind::LoadWordAny],
        (true, true) => [Kind::LoadByte, Kind::LoadByteIndexed, Kind::LoadByteAny],
        (false, false) => [Kind::StoreWord, Kind::StoreWordIndexed, Kind::StoreWordAny],
        (false, true) => [Kind::StoreByte, Kind::StoreByteIndexed, Kind::StoreByteAny],
    };
    let kind = match d {
        0 => kinds[0],
        address::REGISTER if imm == 0 => kinds[1],
        _ => kinds[2],
    };
    let op = Op::new(kind, [rd, rn, rm, d], imm).costs(cost);
    if !loads && rd == 15 {
        // The value is late, but not the address.
        let op = match (rn == 15 || by_register && rm == 15, by_register) {
            (false, _) => op,
            (true, false) => Op {
                imm: op.imm.wrapping_sub(4),
                ..op
            },
            (true, true) if byte => Op {
                kind: Kind::StorePcByteAny,
                ..op
            },
            (true, true) => Op {
                kind: Kind::StorePcAny,
                ..op
            },
        };
        op.careful(ALWAYS | LATE_PC)
    } else if rn == 15 || by_register && rm == 15 {
        op.careful(ALWAYS)
    } else {
        op
    }
}

fn multiply_or_halfword(opcode: u32, nine: bool) -> Op {
    let [low, second, third, first] = [0, 8, 12, 16].map(|at| field(opcode, at));
    let flags = opcode >> 20 & 1 != 0;
    match opcode >> 5 & 3 {
        0 if opcode >> 24 & 1 != 0 => {
            let kind = if opcode >> 22 & 1 != 0 {
                Kind::SwapByte
            } else {
                Kind::Swap
            };
            Op::new(kind, [third, first, low, 0], 0).costs(if nine { 2 } else { 4 })
        }
        0 if opcode >> 23 & 1 != 0 => {
            // Bits 0 to 2: accumulates, signed, flags.
            let how = opcode >> 21 & 1 | (opcode >> 22 & 1) << 1 | u32::from(flags) << 2;
            Op::new(Kind::MultiplyLong, [first, low, second, third], how).costs(match nine {
                true if flags => 5,
                true => 3,
                false => 4,
            })
        }
        0 => {
            let added = if opcode >> 21 & 1 != 0 { third } else { 16 };
            let kind = if flags {
                Kind::Multiplys
            } else {
                Kind::Multiply
            };
            Op::new(kind, [first, low, second, added], 0).costs(match nine {
                true if flags => 4,
                true => 2,
                false => 3,
            })
        }
        kind => {
            let up = opcode >> 23 & 1 != 0;
            let change = base_change(opcode);
            let by_register = opcode >> 22 & 1 == 0;
            let (d, imm) = if by_register {
                let down = if up { 0 } else { address::DOWN };
                (address::REGISTER | down | change, 0)
            } else {
                let offset = opcode >> 4 & 0xF0 | opcode & 15;
                (change, if up { offset } else { offset.wrapping_neg() })
            };
            use Kind::*;
            let kinds = match (flags, kind) {
                (true, 1) => [LoadHalf, LoadHalfIndexed, LoadHalfAny],
                (true, 2) => [LoadSignedByte, LoadSignedByteAny, LoadSignedByteAny],
                (true, _) => [LoadSignedHalf, LoadSignedHalfAny, LoadSignedHalfAny],
                (false, 1) => [StoreHalf, StoreHalfIndexed, StoreHalfAny],
                _ if !nine => return undefined(),
                (false, 2) => [LoadDouble; 3],
                (false, _) => [StoreDouble; 3],
            };
            let chosen = match d {
                0 => kinds[0],
                address::REGISTER => kinds[1],
                _ => kinds[2],
            };
            let double = matches!(chosen, LoadDouble | StoreDouble);
            let cost = transfer_cost(nine, flags) + u32::from(double);
            let op = Op::new(chosen, [third, first, low, d], imm).costs(cost);
            if first == 15 || third == 15 {
                op.careful(ALWAYS)
            } else {
                op
            }
        }
    }
}
