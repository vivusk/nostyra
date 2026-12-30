//! The same arithmetic with the four fields of a vector at once. Every step is done with
//! all four before the next one, and nothing branches: so compilers make one instruction
//! out of four. The results are the ones of the functions for single numbers.

use super::{single, EXPONENT, LARGEST, MORE, SIGN};

pub type Four = [u32; 4];
type Wide = [f64; 4];

#[inline(always)]
pub fn each<T>(f: impl Fn(usize) -> T) -> [T; 4] {
    [f(0), f(1), f(2), f(3)]
}

/// All bits or none.
#[inline(always)]
pub(super) fn all_if(condition: bool) -> u32 {
    u32::from(condition).wrapping_neg()
}

#[inline(always)]
fn choose(mask: &Four, yes: &Four, no: &Four) -> Four {
    each(|i| yes[i] & mask[i] | no[i] & !mask[i])
}

/// The operands with twice the precision.
#[inline(always)]
fn wide(bits: &Four) -> Wide {
    let zero = each(|i| all_if(bits[i] & EXPONENT == 0));
    let high = each(|i| all_if(bits[i] & EXPONENT == EXPONENT));
    let size = each(|i| bits[i] & !SIGN & !zero[i] & !high[i]);
    let bits = each(|i| bits[i] & SIGN | size[i] | LARGEST & high[i]);
    let single = each(|i| f32::from_bits(bits[i]));
    each(|i| f64::from(single[i]))
}

/// Cuts numbers off, which come as their bits.
#[inline(always)]
fn cut(bits: &[u64; 4]) -> Four {
    // The first exponents that are in the range and behind it.
    const FIRST: u32 = (1023 - 126) << 20;
    const BEHIND: u32 = (1023 + 128) << 20;
    let short = each(|i| f64::from_bits(bits[i] & !MORE));
    let single = each(|i| short[i] as f32);
    let result = each(|i| single[i].to_bits());
    let upper = each(|i| (bits[i] >> 32) as u32);
    let small = each(|i| all_if(upper[i] & !SIGN < FIRST));
    let large = each(|i| all_if(upper[i] & !SIGN >= BEHIND));
    let size = each(|i| result[i] & !SIGN & !small[i] & !large[i]);
    each(|i| upper[i] & SIGN | size[i] | LARGEST & large[i])
}

#[inline(always)]
pub fn add(a: &Four, b: &Four) -> Four {
    add_known::<false, false>(a, b)
}

/// The same where operands are known to be numbers in range, see `single`.
#[inline(always)]
pub fn add_known<const CLEAN_A: bool, const CLEAN_B: bool>(a: &Four, b: &Four) -> Four {
    if cfg!(fused) {
        single::add::<CLEAN_A, CLEAN_B>(a, b)
    } else {
        add_wide(a, b)
    }
}

#[inline(always)]
pub(super) fn add_wide(a: &Four, b: &Four) -> Four {
    let (a, b) = (wide(a), wide(b));
    let sum = each(|i| a[i] + b[i]);
    // See `super::add`.
    let part = each(|i| sum[i] - a[i]);
    let lost = each(|i| (a[i] - (sum[i] - part[i])) + (b[i] - part[i]));
    let any = each(|i| u64::from(lost[i] != 0.0));
    let nearer = each(|i| (lost[i].to_bits() ^ sum[i].to_bits()) >> 63 & any[i]);
    cut(&each(|i| sum[i].to_bits() - nearer[i]))
}

#[inline(always)]
pub fn subtract(a: &Four, b: &Four) -> Four {
    subtract_known::<false, false>(a, b)
}

#[inline(always)]
pub fn subtract_known<const CLEAN_A: bool, const CLEAN_B: bool>(a: &Four, b: &Four) -> Four {
    add_known::<CLEAN_A, CLEAN_B>(a, &each(|i| b[i] ^ SIGN))
}

#[inline(always)]
pub fn multiply(a: &Four, b: &Four) -> Four {
    multiply_known::<false>(a, b)
}

#[inline(always)]
pub fn multiply_known<const CLEAN: bool>(a: &Four, b: &Four) -> Four {
    if cfg!(fused) {
        single::multiply::<CLEAN>(a, b).unwrap_or_else(|| multiply_tiny(a, b))
    } else {
        multiply_wide(a, b)
    }
}

/// Hardly ever needed: not to be copied to every place that multiplies.
#[cold]
#[inline(never)]
fn multiply_tiny(a: &Four, b: &Four) -> Four {
    multiply_wide(a, b)
}

#[inline(always)]
pub(super) fn multiply_wide(a: &Four, b: &Four) -> Four {
    let (a, b) = (wide(a), wide(b));
    let product = each(|i| a[i] * b[i]);
    cut(&each(|i| product[i].to_bits()))
}

/// See `super::to_integer`. A power of two changes no digit of a number, and what gets too
/// large by it is held to the range all the same.
#[inline(always)]
pub fn to_integers(bits: &Four, shift: u32) -> Four {
    let bits = single::held(bits);
    let factor = (1u32 << shift) as f32;
    let value = each(|i| f32::from_bits(bits[i]) * factor);
    each(|i| value[i] as i32 as u32)
}

/// See `super::from_integer`. The digits that a number has no room for go first.
#[inline(always)]
pub fn from_integers(values: &Four, shift: u32) -> Four {
    let factor = 1.0 / (1u32 << shift) as f32;
    let size = each(|i| (values[i] as i32).unsigned_abs());
    let digits = each(|i| u32::MAX >> size[i].leading_zeros().min(31));
    let kept = each(|i| size[i] & !(digits[i] >> 24));
    let value = each(|i| kept[i] as f32 * factor);
    each(|i| value[i].to_bits() | values[i] & SIGN)
}

/// For each number, all bits or none: whether it is above `limit`, and whether it is below
/// its negative counterpart. Both zeros are one, as `super::order_of_value` has it.
#[inline(always)]
pub fn outside(numbers: &Four, limit: u32) -> (Four, Four) {
    let bits = single::held(numbers);
    let value = each(|i| f32::from_bits(bits[i]));
    let limit = f32::from_bits(super::operand(limit));
    (
        each(|i| all_if(value[i] > limit)),
        each(|i| all_if(value[i] < -limit)),
    )
}

/// The keys by which numbers compare, see `super::order`.
#[inline(always)]
fn order(bits: &Four) -> [i32; 4] {
    let turned = each(|i| all_if(bits[i] >> 31 != 0) >> 1);
    each(|i| (bits[i] ^ turned[i]) as i32)
}

#[inline(always)]
pub fn larger(a: &Four, b: &Four) -> Four {
    let (first, second) = (order(a), order(b));
    choose(&each(|i| all_if(first[i] > second[i])), a, b)
}

#[inline(always)]
pub fn smaller(a: &Four, b: &Four) -> Four {
    let (first, second) = (order(a), order(b));
    choose(&each(|i| all_if(first[i] < second[i])), a, b)
}
