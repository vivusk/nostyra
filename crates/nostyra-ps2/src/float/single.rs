//! Sums and products of four numbers in single precision, for processors that multiply and
//! add in one step. The processor rounds to the nearest number. What that added or took
//! away is known exactly, so a result that lies too far from zero goes back by one: the
//! same bits as with twice the precision, in about half the instructions.
//!
//! `CLEAN`: the operands are surely numbers in range already, as all results are.

use super::four::{all_if, each, Four};
use super::{EXPONENT, LARGEST, SIGN};

type Numbers = [f32; 4];

/// Products below this size (2 to the power of -100) are left to `four`: what rounding
/// changed in them may be too small for a number.
const TINY: u32 = 27 << 23;

/// What an operand counts as, and what a result becomes: see `super::operand`.
#[inline(always)]
pub(super) fn held(bits: &Four) -> Four {
    let size = each(|i| (bits[i] & !SIGN).min(LARGEST));
    let there = each(|i| all_if(size[i] > !EXPONENT & !SIGN));
    each(|i| bits[i] & SIGN | size[i] & there[i])
}

#[inline(always)]
fn numbers<const CLEAN: bool>(bits: &Four) -> Numbers {
    let bits = if CLEAN { *bits } else { held(bits) };
    each(|i| f32::from_bits(bits[i]))
}

/// `lost` is the exact result without `near`. What is too large was rounded to infinity:
/// one less is the largest number.
#[inline(always)]
fn cut(near: &Numbers, lost: &Numbers) -> Four {
    let any = each(|i| all_if(lost[i] != 0.0));
    let apart = each(|i| lost[i].to_bits() ^ near[i].to_bits());
    let back = each(|i| (apart[i] & any[i]) >> 31);
    each(|i| near[i].to_bits().wrapping_sub(back[i]))
}

#[inline(always)]
pub fn add<const CLEAN_A: bool, const CLEAN_B: bool>(a: &Four, b: &Four) -> Four {
    let (a, b) = (numbers::<CLEAN_A>(a), numbers::<CLEAN_B>(b));
    let sum = each(|i| a[i] + b[i]);
    // Without the larger one the sum is exact, and so is what the smaller one lost.
    let first = each(|i| a[i].abs() >= b[i].abs());
    let large = each(|i| if first[i] { a[i] } else { b[i] });
    let small = each(|i| if first[i] { b[i] } else { a[i] });
    let lost = each(|i| small[i] - (sum[i] - large[i]));
    let there = each(|i| all_if(sum[i].abs() >= f32::MIN_POSITIVE));
    let sum = cut(&sum, &lost);
    each(|i| sum[i] & (there[i] | SIGN))
}

/// `None`: one of them is too small to tell.
#[inline(always)]
pub fn multiply<const CLEAN: bool>(a: &Four, b: &Four) -> Option<Four> {
    let (a, b) = (numbers::<CLEAN>(a), numbers::<CLEAN>(b));
    let product = each(|i| a[i] * b[i]);
    // Zero itself is exact, or so little that it counts as zero.
    let tiny = each(|i| all_if((product[i].to_bits() & !SIGN).wrapping_sub(1) < TINY - 1));
    if tiny[0] | tiny[1] | tiny[2] | tiny[3] != 0 {
        return None;
    }
    let lost = each(|i| a[i].mul_add(b[i], -product[i]));
    Some(cut(&product, &lost))
}
