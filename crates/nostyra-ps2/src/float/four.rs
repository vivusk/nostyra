//! The same arithmetic with the four fields of a vector at once. Every step is done with
//! all four before the next one, and nothing branches: so compilers make one instruction
//! out of four. The results are the ones of the functions for single numbers.

use super::{EXPONENT, LARGEST, MORE, SIGN};

pub type Four = [u32; 4];
type Wide = [f64; 4];

#[inline(always)]
pub fn each<T>(f: impl Fn(usize) -> T) -> [T; 4] {
    [f(0), f(1), f(2), f(3)]
}

/// All bits or none.
#[inline(always)]
fn all_if(condition: bool) -> u32 {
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
    add(a, &each(|i| b[i] ^ SIGN))
}

#[inline(always)]
pub fn multiply(a: &Four, b: &Four) -> Four {
    let (a, b) = (wide(a), wide(b));
    let product = each(|i| a[i] * b[i]);
    cut(&each(|i| product[i].to_bits()))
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
