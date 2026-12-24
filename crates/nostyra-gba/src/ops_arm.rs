//! ARM instructions that calculate.
//!
//! `a` is the destination, `b` the first operand; the second is `imm`, or register `c`
//! shifted by `imm`.

use crate::code::{Handler, Op};
use crate::console::Console;
use crate::cpu::Time;
use crate::ops_flow::restore_and_jump;
use crate::ops_thumb::{multiply_cycles, shift_by, ASR, LSL, LSR, ROR};

/// Forms of the second operand.
pub const NUMBER: u8 = 0;
/// A number that was rotated: the carry becomes its upper bit.
pub const ROTATED: u8 = 1;
pub const REGISTER: u8 = 2;
pub const LEFT: u8 = 3;
/// By 1 to 32.
pub const RIGHT: u8 = 4;
pub const SIGNED_RIGHT: u8 = 5;
pub const ROTATE: u8 = 6;
/// By one bit, through the carry.
pub const ROTATE_CARRY: u8 = 7;
/// By a register: `imm` has its number, and from bit 4 on the kind of shift.
pub const BY_REGISTER: u8 = 8;

/// The second operand and the carry it leaves.
#[inline(always)]
pub fn operand<const FORM: u8>(m: &Console, op: Op) -> (u32, u32) {
    let carry = m.cpu.c;
    let value = m.cpu.reg(op.c());
    let wide = u64::from(value);
    match FORM {
        NUMBER => (op.imm(), carry),
        ROTATED => (op.imm(), op.imm() >> 31),
        REGISTER => (value, carry),
        LEFT => (
            value << (op.imm() & 31),
            value >> (32 - (op.imm() & 31)).min(31) & 1,
        ),
        RIGHT => (
            (wide >> (op.imm() & 63)) as u32,
            (wide >> (op.imm().wrapping_sub(1) & 63)) as u32 & 1,
        ),
        SIGNED_RIGHT => {
            let value = i64::from(value as i32);
            (
                (value >> (op.imm() & 63)) as u32,
                (value >> (op.imm().wrapping_sub(1) & 63)) as u32 & 1,
            )
        }
        ROTATE => {
            let result = value.rotate_right(op.imm() & 31);
            (result, result >> 31)
        }
        ROTATE_CARRY => (value >> 1 | carry << 31, value & 1),
        _ => {
            // R15 has moved on by the time the shift is done.
            let value = value.wrapping_add(if op.c() == 15 { 4 } else { 0 });
            let by = m.cpu.reg(op.imm() as u8 & 15);
            match op.imm() >> 4 & 3 {
                0 => shift_by::<LSL>(value, by, carry),
                1 => shift_by::<LSR>(value, by, carry),
                2 => shift_by::<ASR>(value, by, carry),
                _ => shift_by::<ROR>(value, by, carry),
            }
        }
    }
}

/// The sixteen data instructions, numbered as in the opcode. TST to CMN always set flags.
fn calculate<const KIND: u8, const FLAGS: bool, const FORM: u8>(
    m: &mut Console,
    op: Op,
    time: Time,
) -> Time {
    let (second, carry) = operand::<FORM>(m, op);
    let mut first = m.cpu.reg(op.b());
    if FORM == BY_REGISTER && op.b() == 15 {
        first = first.wrapping_add(4);
    }
    let sum = |m: &mut Console, a: u32, b: u32, carry: u32| {
        if FLAGS {
            m.cpu.add(a, b, carry)
        } else {
            a.wrapping_add(b).wrapping_add(carry)
        }
    };
    let result = match KIND {
        0 | 8 => first & second,
        1 | 9 => first ^ second,
        2 | 10 => sum(m, first, !second, 1),
        3 => sum(m, second, !first, 1),
        4 | 11 => sum(m, first, second, 0),
        5 => sum(m, first, second, m.cpu.c),
        6 => sum(m, first, !second, m.cpu.c),
        7 => sum(m, second, !first, m.cpu.c),
        12 => first | second,
        13 => second,
        14 => first & !second,
        _ => !second,
    };
    if FLAGS && matches!(KIND, 0 | 1 | 8 | 9 | 12..) {
        m.cpu.set_nz(result);
        m.cpu.c = carry;
    }
    if !matches!(KIND, 8..=11) {
        m.cpu.set_reg(op.a(), result);
    }
    if FORM == BY_REGISTER {
        m.internal(time, 1)
    } else {
        time
    }
}

macro_rules! by_form {
    ($kind:literal, $flags:ident, $form:expr) => {
        match $form {
            NUMBER => calculate::<{ $kind }, { $flags }, { NUMBER }>,
            ROTATED => calculate::<{ $kind }, { $flags }, { ROTATED }>,
            REGISTER => calculate::<{ $kind }, { $flags }, { REGISTER }>,
            LEFT => calculate::<{ $kind }, { $flags }, { LEFT }>,
            RIGHT => calculate::<{ $kind }, { $flags }, { RIGHT }>,
            SIGNED_RIGHT => calculate::<{ $kind }, { $flags }, { SIGNED_RIGHT }>,
            ROTATE => calculate::<{ $kind }, { $flags }, { ROTATE }>,
            ROTATE_CARRY => calculate::<{ $kind }, { $flags }, { ROTATE_CARRY }>,
            _ => calculate::<{ $kind }, { $flags }, { BY_REGISTER }>,
        }
    };
}

pub fn calculation(kind: u8, flags: bool, form: u8) -> Handler {
    macro_rules! table {
        ($($kind:literal)*) => {
            match (kind, flags) {
                $(($kind, true) => by_form!($kind, true, form),
                ($kind, false) => by_form!($kind, false, form),)*
                _ => by_form!(15, true, form),
            }
        };
    }
    table!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15)
}

/// A calculation whose result goes to R15: the handler is in the low bits of `imm`'s place,
/// so this one decodes the operand again. It is rare apart from `MOVS PC,LR` and the like.
pub fn calculate_pc(m: &mut Console, op: Op, time: Time) -> Time {
    let opcode = op.imm();
    let (kind, form, inner) = crate::decode_arm::split_calculation(opcode);
    if matches!(kind, 8..=11) {
        // A comparison "into" R15 only brings the saved status back.
        let time = calculation(kind, true, form)(m, inner, time);
        if m.cpu.has_spsr() {
            let status = m.cpu.spsr();
            m.cpu.set_cpsr(status);
            m.attention();
        }
        return time;
    }
    // Without flags: those come from the saved status.
    let time = calculation(kind, false, form)(m, inner, time);
    let target = m.cpu.r[15];
    if opcode >> 20 & 1 != 0 && m.cpu.has_spsr() {
        restore_and_jump(m, target, time)
    } else {
        m.jump(target, time)
    }
}

/// `a` = result, `b` and `c` the factors, `imm` the number of a register to add plus one.
pub fn multiply<const FLAGS: bool>(m: &mut Console, op: Op, time: Time) -> Time {
    let factor = m.cpu.reg(op.b());
    let mut result = factor.wrapping_mul(m.cpu.reg(op.c()));
    let mut cycles = multiply_cycles(factor, true);
    if op.imm() != 0 {
        result = result.wrapping_add(m.cpu.reg(op.imm() as u8 - 1));
        cycles += 1;
    }
    m.cpu.set_reg(op.a(), result);
    if FLAGS {
        m.cpu.set_nz(result);
    }
    m.internal(time, cycles)
}

/// `a` and `imm` = upper and lower half of the result; bit 4 of `imm` adds what is there,
/// bit 5 makes it signed, bit 6 sets flags.
pub fn multiply_long(m: &mut Console, op: Op, time: Time) -> Time {
    let (b, c) = (m.cpu.reg(op.b()), m.cpu.reg(op.c()));
    let low = op.imm() as u8 & 15;
    let signed = op.imm() & 0x20 != 0;
    let mut result = if signed {
        (i64::from(b as i32) * i64::from(c as i32)) as u64
    } else {
        u64::from(b) * u64::from(c)
    };
    let mut cycles = multiply_cycles(b, signed) + 1;
    if op.imm() & 0x10 != 0 {
        let old = u64::from(m.cpu.reg(op.a())) << 32 | u64::from(m.cpu.reg(low));
        result = result.wrapping_add(old);
        cycles += 1;
    }
    m.cpu.set_reg(low, result as u32);
    m.cpu.set_reg(op.a(), (result >> 32) as u32);
    if op.imm() & 0x40 != 0 {
        m.cpu.n = (result >> 32) as u32;
        m.cpu.z = (result | result >> 32) as u32;
    }
    m.internal(time, cycles)
}
