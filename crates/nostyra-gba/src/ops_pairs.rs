//! Two instructions in one step, for pairs that programs are full of: a comparison and the
//! branch that depends on it, and two shifts that cut out a bit field.
//!
//! Both still take their own time, and an event that falls between them is handled there:
//! then only the first one runs, and the second one is next, from its own place.

use crate::code::{Handler, Op, JUMPS};
use crate::console::Console;
use crate::cpu::Time;
use crate::decode_arm::decode_arm;
use crate::decode_thumb::decode_thumb;
use crate::idle_loop::is_waiting_loop;
use crate::ops_thumb::*;

const COMPARE_NUMBER: u8 = 0;
const COMPARE_REGISTERS: u8 = 1;
const SUBTRACT_NUMBER: u8 = 2;
const ADD_NUMBER: u8 = 3;
const TEST_REGISTERS: u8 = 4;

/// The opcode at `address`, and the pair it makes with the one that follows, if any.
/// The second instruction gets its own place, too.
pub fn pair(m: &mut Console, address: u32) -> Option<Op> {
    #[cfg(test)]
    if m.waiting.no_shortcuts {
        return None;
    }
    // Both have to be in the same page.
    if m.cpu.thumb {
        (address & 0x3FF < 0x3FE).then(|| thumb_pair(m, address))?
    } else {
        (address & 0x3FF < 0x3FC).then(|| arm_pair(m, address))?
    }
}

fn thumb_pair(m: &mut Console, address: u32) -> Option<Op> {
    let (opcode, next) = (m.opcode16(address), m.opcode16(address + 2));
    let bits = |at: u32| (opcode >> at & 7) as u8;
    let number = u32::from(opcode & 0xFF);
    let shift = |opcode: u16| u32::from(opcode >> 6 & 31);
    let left = opcode >> 11 == 0 && shift(opcode) != 0;
    if left && matches!(next >> 11, 1 | 2) && next >> 3 & 7 == opcode & 7 {
        let run: Handler = if next >> 11 == 1 {
            shift_twice::<false>
        } else {
            shift_twice::<true>
        };
        let back = match shift(next) {
            0 => 32,
            by => by,
        };
        let by = shift(opcode) | back << 8;
        return Some(Op::new(run, bits(0), bits(3), (next & 7) as u8, by).with(JUMPS));
    }
    let condition = (next >> 8 & 15) as u8;
    if next >> 12 != 13 || condition >= 14 {
        return None;
    }
    let (first, a, b, c, imm) = match opcode >> 11 {
        3 if opcode >> 9 & 3 == 2 => (ADD_NUMBER, bits(0), bits(3), 0, u32::from(bits(6))),
        3 if opcode >> 9 & 3 == 3 => (SUBTRACT_NUMBER, bits(0), bits(3), 0, u32::from(bits(6))),
        5 => (COMPARE_NUMBER, 0, bits(8), 0, number),
        6 => (ADD_NUMBER, bits(8), bits(8), 0, number),
        7 => (SUBTRACT_NUMBER, bits(8), bits(8), 0, number),
        8 if opcode >> 6 == 0x10A => (COMPARE_REGISTERS, 0, bits(0), bits(3), 0),
        8 if opcode >> 6 == 0x108 => (TEST_REGISTERS, 0, bits(0), bits(3), 0),
        _ => return None,
    };
    let target = (address + 6).wrapping_add((next as u8 as i8 as u32) << 1);
    if is_waiting_loop(m, target, address + 2) {
        return None;
    }
    let second = decode_thumb(m, next, address + 2);
    m.code.set_next(m.at, second);
    Some(Op::new(with_branch(first, condition), a, b, c, imm).with(JUMPS))
}

fn arm_pair(m: &mut Console, address: u32) -> Option<Op> {
    let (opcode, next) = (m.opcode32(address), m.opcode32(address + 4));
    let condition = (next >> 28) as u8;
    if opcode >> 28 != 14 || next >> 24 & 15 != 10 || condition >= 14 {
        return None;
    }
    let field = |at: u32| (opcode >> at & 15) as u8;
    let (a, b) = (field(12), field(16));
    // With a number as the operand, and the flags set.
    let first = match opcode >> 20 & 0xFF {
        0x35 => COMPARE_NUMBER,
        0x25 if a != 15 => SUBTRACT_NUMBER,
        0x29 if a != 15 => ADD_NUMBER,
        _ => return None,
    };
    let target = (address + 12).wrapping_add((((next << 8) as i32) >> 6) as u32);
    if b == 15 || is_waiting_loop(m, target, address + 4) {
        return None;
    }
    let second = decode_arm(m, next, address + 4);
    m.code.set_next(m.at, second);
    let number = (opcode & 0xFF).rotate_right(opcode >> 7 & 30);
    Some(Op::new(with_branch(first, condition), a, b, 0, number).with(JUMPS))
}

/// Pays for the fetch of the second instruction, unless an event comes first.
#[inline(always)]
fn second(m: &mut Console, time: &mut Time) -> bool {
    if time.clock >= m.next_event {
        return false;
    }
    time.clock = (time.clock + m.fetch.base).max(time.ready);
    time.ready += m.fetch.step;
    m.at += 1;
    true
}

fn compare_and_branch<const FIRST: u8, const CONDITION: u8>(
    m: &mut Console,
    op: Op,
    time: Time,
) -> Time {
    let mut time = match FIRST {
        COMPARE_NUMBER => compare_number(m, op, time),
        COMPARE_REGISTERS => compare_registers(m, op, time),
        SUBTRACT_NUMBER => subtract_number(m, op, time),
        ADD_NUMBER => add_number(m, op, time),
        _ => logic::<TEST>(m, op, time),
    };
    // The branch keeps its target in its own place.
    let target = m.code.ops[m.at as usize].imm();
    if second(m, &mut time) && m.cpu.passes(CONDITION) {
        return m.jump(target, time);
    }
    time
}

/// `a` = `b` shifted left, `c` = `a` shifted right.
fn shift_twice<const SIGNED: bool>(m: &mut Console, op: Op, mut time: Time) -> Time {
    let value = m.cpu.reg(op.b());
    let left = op.imm() & 31;
    let middle = value << left;
    m.cpu.set_reg(op.a(), middle);
    if !second(m, &mut time) {
        m.cpu.c = value >> (32 - left) & 1;
        m.cpu.set_nz(middle);
        return time;
    }
    let back = op.imm() >> 8;
    let wide = if SIGNED {
        i64::from(middle as i32)
    } else {
        i64::from(middle)
    };
    let result = (wide >> (back & 63)) as u32;
    m.cpu.c = (wide >> (back.wrapping_sub(1) & 63)) as u32 & 1;
    m.cpu.set_reg(op.c(), result);
    m.cpu.set_nz(result);
    time
}

fn with_branch(first: u8, condition: u8) -> Handler {
    macro_rules! table {
        ($first:ident: $($condition:literal)*) => {
            match condition {
                $($condition => compare_and_branch::<{ $first }, $condition>,)*
                _ => compare_and_branch::<{ $first }, 14>,
            }
        };
    }
    match first {
        COMPARE_NUMBER => table!(COMPARE_NUMBER: 0 1 2 3 4 5 6 7 8 9 10 11 12 13),
        COMPARE_REGISTERS => table!(COMPARE_REGISTERS: 0 1 2 3 4 5 6 7 8 9 10 11 12 13),
        SUBTRACT_NUMBER => table!(SUBTRACT_NUMBER: 0 1 2 3 4 5 6 7 8 9 10 11 12 13),
        ADD_NUMBER => table!(ADD_NUMBER: 0 1 2 3 4 5 6 7 8 9 10 11 12 13),
        _ => table!(TEST_REGISTERS: 0 1 2 3 4 5 6 7 8 9 10 11 12 13),
    }
}
