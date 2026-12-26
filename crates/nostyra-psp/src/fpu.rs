//! The floating-point unit, with the same bits on every computer.
//!
//! Only what IEEE 754 defines exactly is used. The bits of what is no number differ between
//! computers and are settled here. Not there: other ways to round than to the nearest number,
//! but for conversions to integers, and the flags for exceptions in the control register.

use crate::cpu::Cpu;

pub const NAN: u32 = 0x7FC0_0000;
/// The result of a comparison in the control register.
pub const CONDITION: u32 = 1 << 23;

#[inline(always)]
pub fn number(bits: u32) -> f32 {
    f32::from_bits(bits)
}

#[inline(always)]
pub fn register(value: f32) -> u32 {
    if value.is_nan() {
        NAN
    } else {
        value.to_bits()
    }
}

/// To an integer that is as near as possible; `value` is a whole number.
#[inline(always)]
fn whole(value: f32) -> u32 {
    if value.is_nan() {
        0x7FFF_FFFF
    } else {
        value as i32 as u32
    }
}

pub fn round(bits: u32) -> u32 {
    whole(number(bits).round_ties_even())
}
#[inline(always)]
pub fn truncate(bits: u32) -> u32 {
    whole(number(bits))
}
pub fn ceil(bits: u32) -> u32 {
    whole(number(bits).ceil())
}
pub fn floor(bits: u32) -> u32 {
    whole(number(bits).floor())
}

/// To an integer in the way that the control register says.
pub fn convert(bits: u32, control: u32) -> u32 {
    match control & 3 {
        0 => round(bits),
        1 => truncate(bits),
        2 => ceil(bits),
        _ => floor(bits),
    }
}

/// One of the 16 comparisons.
#[inline(always)]
pub fn compare(cpu: &mut Cpu, a: u32, b: u32, how: u32) {
    let (a, b) = (number(a), number(b));
    let result = how & 4 != 0 && a < b
        || how & 2 != 0 && a == b
        || how & 1 != 0 && (a.is_nan() || b.is_nan());
    cpu.fcr31 = cpu.fcr31 & !CONDITION | if result { CONDITION } else { 0 };
}
