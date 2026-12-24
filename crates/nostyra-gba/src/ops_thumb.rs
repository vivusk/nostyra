//! Thumb instructions that calculate. `a` is the destination, `b` and `c` are operands.

use crate::code::Op;
use crate::console::Console;
use crate::cpu::Time;

pub fn shift_left<const NONE: bool>(m: &mut Console, op: Op, time: Time) -> Time {
    let value = m.cpu.reg(op.b());
    let result = if NONE {
        value
    } else {
        m.cpu.c = value >> (32 - (op.imm() & 31)) & 1;
        value << (op.imm() & 31)
    };
    m.cpu.set_reg(op.a(), result);
    m.cpu.set_nz(result);
    time
}

/// By 1 to 32 bits.
pub fn shift_right<const SIGNED: bool>(m: &mut Console, op: Op, time: Time) -> Time {
    let value = m.cpu.reg(op.b());
    let wide = if SIGNED {
        i64::from(value as i32)
    } else {
        i64::from(value)
    };
    let result = (wide >> (op.imm() & 63)) as u32;
    m.cpu.c = (wide >> (op.imm().wrapping_sub(1) & 63)) as u32 & 1;
    m.cpu.set_reg(op.a(), result);
    m.cpu.set_nz(result);
    time
}

pub fn add_registers(m: &mut Console, op: Op, time: Time) -> Time {
    let result = m.cpu.add(m.cpu.reg(op.b()), m.cpu.reg(op.c()), 0);
    m.cpu.set_reg(op.a(), result);
    time
}

pub fn subtract_registers(m: &mut Console, op: Op, time: Time) -> Time {
    let result = m.cpu.add(m.cpu.reg(op.b()), !m.cpu.reg(op.c()), 1);
    m.cpu.set_reg(op.a(), result);
    time
}

pub fn add_number(m: &mut Console, op: Op, time: Time) -> Time {
    let result = m.cpu.add(m.cpu.reg(op.b()), op.imm(), 0);
    m.cpu.set_reg(op.a(), result);
    time
}

pub fn subtract_number(m: &mut Console, op: Op, time: Time) -> Time {
    let result = m.cpu.add(m.cpu.reg(op.b()), !op.imm(), 1);
    m.cpu.set_reg(op.a(), result);
    time
}

pub fn move_number(m: &mut Console, op: Op, time: Time) -> Time {
    m.cpu.set_reg(op.a(), op.imm());
    m.cpu.set_nz(op.imm());
    time
}

pub fn compare_number(m: &mut Console, op: Op, time: Time) -> Time {
    m.cpu.add(m.cpu.reg(op.b()), !op.imm(), 1);
    time
}

pub fn compare_registers(m: &mut Console, op: Op, time: Time) -> Time {
    m.cpu.add(m.cpu.reg(op.b()), !m.cpu.reg(op.c()), 1);
    time
}

pub fn compare_negative(m: &mut Console, op: Op, time: Time) -> Time {
    m.cpu.add(m.cpu.reg(op.b()), m.cpu.reg(op.c()), 0);
    time
}

pub const AND: u8 = 0;
pub const XOR: u8 = 1;
pub const OR: u8 = 2;
pub const CLEAR: u8 = 3;
pub const NOT: u8 = 4;
pub const TEST: u8 = 5;

/// `a = b <op> c` with the flags N and Z.
pub fn logic<const KIND: u8>(m: &mut Console, op: Op, time: Time) -> Time {
    let (b, c) = (m.cpu.reg(op.b()), m.cpu.reg(op.c()));
    let result = match KIND {
        AND | TEST => b & c,
        XOR => b ^ c,
        OR => b | c,
        CLEAR => b & !c,
        _ => !c,
    };
    if KIND != TEST {
        m.cpu.set_reg(op.a(), result);
    }
    m.cpu.set_nz(result);
    time
}

pub fn add_with_carry(m: &mut Console, op: Op, time: Time) -> Time {
    let result = m.cpu.add(m.cpu.reg(op.b()), m.cpu.reg(op.c()), m.cpu.c);
    m.cpu.set_reg(op.a(), result);
    time
}

pub fn subtract_with_carry(m: &mut Console, op: Op, time: Time) -> Time {
    let result = m.cpu.add(m.cpu.reg(op.b()), !m.cpu.reg(op.c()), m.cpu.c);
    m.cpu.set_reg(op.a(), result);
    time
}

pub fn negate(m: &mut Console, op: Op, time: Time) -> Time {
    let result = m.cpu.add(0, !m.cpu.reg(op.c()), 1);
    m.cpu.set_reg(op.a(), result);
    time
}

pub const LSL: u8 = 0;
pub const LSR: u8 = 1;
pub const ASR: u8 = 2;
pub const ROR: u8 = 3;

/// A shift by a register's lowest byte: result and carry.
#[inline(always)]
pub fn shift_by<const KIND: u8>(value: u32, by: u32, carry: u32) -> (u32, u32) {
    let by = by & 0xFF;
    if by == 0 {
        return (value, carry);
    }
    let wide = u64::from(value);
    match KIND {
        LSL if by > 32 => (0, 0),
        LSL => {
            let shifted = wide << by;
            (shifted as u32, (shifted >> 32) as u32 & 1)
        }
        LSR if by > 32 => (0, 0),
        LSR => ((wide >> by) as u32, (wide >> (by - 1)) as u32 & 1),
        ASR => {
            let (value, by) = (i64::from(value as i32), by.min(32));
            ((value >> by) as u32, (value >> (by - 1)) as u32 & 1)
        }
        _ => {
            let result = value.rotate_right(by & 31);
            (result, result >> 31)
        }
    }
}

pub fn shift_register<const KIND: u8>(m: &mut Console, op: Op, time: Time) -> Time {
    let (result, carry) = shift_by::<KIND>(m.cpu.reg(op.b()), m.cpu.reg(op.c()), m.cpu.c);
    m.cpu.c = carry;
    m.cpu.set_reg(op.a(), result);
    m.cpu.set_nz(result);
    m.internal(time, 1)
}

/// How long the multiplier works on a factor: it stops when only the sign is left.
#[inline(always)]
pub fn multiply_cycles(factor: u32, signed: bool) -> u64 {
    let rest = if signed {
        factor ^ ((factor as i32) >> 31) as u32
    } else {
        factor
    };
    let bits = 32 - (rest | 1).leading_zeros();
    u64::from(bits.div_ceil(8))
}

pub fn multiply(m: &mut Console, op: Op, time: Time) -> Time {
    let factor = m.cpu.reg(op.b());
    let result = factor.wrapping_mul(m.cpu.reg(op.c()));
    m.cpu.set_reg(op.a(), result);
    m.cpu.set_nz(result);
    m.internal(time, multiply_cycles(factor, true))
}

// The rest leaves the flags alone.

pub fn set_number(m: &mut Console, op: Op, time: Time) -> Time {
    m.cpu.set_reg(op.a(), op.imm());
    time
}

pub fn plain_add_number(m: &mut Console, op: Op, time: Time) -> Time {
    m.cpu
        .set_reg(op.a(), m.cpu.reg(op.b()).wrapping_add(op.imm()));
    time
}

pub fn plain_add(m: &mut Console, op: Op, time: Time) -> Time {
    let result = m.cpu.reg(op.b()).wrapping_add(m.cpu.reg(op.c()));
    m.cpu.set_reg(op.a(), result);
    time
}

pub fn plain_move(m: &mut Console, op: Op, time: Time) -> Time {
    m.cpu.set_reg(op.a(), m.cpu.reg(op.c()));
    time
}

pub fn add_to_pc(m: &mut Console, op: Op, time: Time) -> Time {
    m.jump(m.cpu.reg(op.b()).wrapping_add(m.cpu.reg(op.c())), time)
}

pub fn move_to_pc(m: &mut Console, op: Op, time: Time) -> Time {
    m.jump(m.cpu.reg(op.c()), time)
}
