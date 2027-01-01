//! ARM64. Every such processor has these instructions.

#![allow(unsafe_code)]

/// Uses instructions that not every processor of this kind has.
macro_rules! sure {
    ($instructions:block) => {
        // SAFETY: every ARM64 processor that this is built for has them, and all of them
        // work on registers only.
        unsafe { $instructions }
    };
}

use std::arch::aarch64::*;

pub type F = float32x4_t;
pub type I = int32x4_t;
pub type H = uint16x8_t;

/// Two halves of a register from ordinary numbers; loads from memory where it can be.
macro_rules! join {
    ($a:expr, $b:expr) => {
        vcombine_u64(vcreate_u64($a), vcreate_u64($b))
    };
}

#[inline(always)]
fn low_first(a: u32, b: u32) -> u64 {
    u64::from(a) | u64::from(b) << 32
}

#[inline(always)]
pub fn reals([a, b, c, d]: [f32; 4]) -> F {
    sure!({
        vreinterpretq_f32_u64(join!(
            low_first(a.to_bits(), b.to_bits()),
            low_first(c.to_bits(), d.to_bits())
        ))
    })
}
#[inline(always)]
pub fn words([a, b, c, d]: [i32; 4]) -> I {
    sure!({
        vreinterpretq_s32_u64(join!(
            low_first(a as u32, b as u32),
            low_first(c as u32, d as u32)
        ))
    })
}
#[inline(always)]
pub fn pairs(a: u64, b: u64) -> I {
    sure!({ vreinterpretq_s32_u64(join!(a, b)) })
}
#[inline(always)]
pub fn halves([a, b, c, d, e, f, g, h]: [u16; 8]) -> H {
    sure!({
        let four = |four: [u16; 4]| {
            four.iter()
                .rev()
                .fold(0, |all, half| all << 16 | u64::from(*half))
        };
        vreinterpretq_u16_u64(join!(four([a, b, c, d]), four([e, f, g, h])))
    })
}
/// The same number in every lane.
#[inline(always)]
pub fn all_reals(value: f32) -> F {
    sure!({ vdupq_n_f32(value) })
}
#[inline(always)]
pub fn all_words(value: i32) -> I {
    sure!({ vdupq_n_s32(value) })
}
#[inline(always)]
pub fn all_halves(value: u16) -> H {
    sure!({ vdupq_n_u16(value) })
}
#[inline(always)]
pub fn real_array(a: F) -> [f32; 4] {
    word_array(real_bits(a)).map(|word| f32::from_bits(word as u32))
}
#[inline(always)]
pub fn word_array(a: I) -> [i32; 4] {
    sure!({
        [
            vgetq_lane_s32::<0>(a),
            vgetq_lane_s32::<1>(a),
            vgetq_lane_s32::<2>(a),
            vgetq_lane_s32::<3>(a),
        ]
    })
}
#[inline(always)]
pub fn half_array(a: H) -> [u16; 8] {
    sure!({
        [
            vgetq_lane_u16::<0>(a),
            vgetq_lane_u16::<1>(a),
            vgetq_lane_u16::<2>(a),
            vgetq_lane_u16::<3>(a),
            vgetq_lane_u16::<4>(a),
            vgetq_lane_u16::<5>(a),
            vgetq_lane_u16::<6>(a),
            vgetq_lane_u16::<7>(a),
        ]
    })
}

#[inline(always)]
pub fn add_reals(a: F, b: F) -> F {
    sure!({ vaddq_f32(a, b) })
}
#[inline(always)]
pub fn times_reals(a: F, b: F) -> F {
    sure!({ vmulq_f32(a, b) })
}
#[inline(always)]
pub fn one_over(a: F) -> F {
    sure!({ vdivq_f32(vdupq_n_f32(1.0), a) })
}
#[inline(always)]
pub fn whole(a: F) -> I {
    sure!({ vcvtq_s32_f32(a) })
}
#[inline(always)]
pub fn real_bits(a: F) -> I {
    sure!({ vreinterpretq_s32_f32(a) })
}
#[inline(always)]
pub fn reaches(a: F, b: F) -> I {
    sure!({ vreinterpretq_s32_u32(vcgeq_f32(a, b)) })
}
#[inline(always)]
pub fn exceeds(a: F, b: F) -> I {
    sure!({ vreinterpretq_s32_u32(vcgtq_f32(a, b)) })
}
#[inline(always)]
pub fn real_equals(a: F, b: F) -> I {
    sure!({ vreinterpretq_s32_u32(vceqq_f32(a, b)) })
}
#[inline(always)]
pub fn pick_reals(mask: I, a: F, b: F) -> F {
    sure!({ vbslq_f32(vreinterpretq_u32_s32(mask), a, b) })
}

#[inline(always)]
pub fn add(a: I, b: I) -> I {
    sure!({ vaddq_s32(a, b) })
}
#[inline(always)]
pub fn subtract(a: I, b: I) -> I {
    sure!({ vsubq_s32(a, b) })
}
#[inline(always)]
pub fn and(a: I, b: I) -> I {
    sure!({ vandq_s32(a, b) })
}
#[inline(always)]
pub fn or(a: I, b: I) -> I {
    sure!({ vorrq_s32(a, b) })
}
#[inline(always)]
pub fn xor(a: I, b: I) -> I {
    sure!({ veorq_s32(a, b) })
}
#[inline(always)]
pub fn shift_down(a: I, by: u32) -> I {
    sure!({ vshlq_s32(a, vdupq_n_s32(-(by as i32))) })
}
#[inline(always)]
pub fn times_small(a: I, b: I) -> I {
    sure!({ vmulq_s32(a, b) })
}
#[inline(always)]
pub fn least(a: I, b: I) -> I {
    sure!({ vminq_s32(a, b) })
}
#[inline(always)]
pub fn most(a: I, b: I) -> I {
    sure!({ vmaxq_s32(a, b) })
}
#[inline(always)]
pub fn equals(a: I, b: I) -> I {
    sure!({ vreinterpretq_s32_u32(vceqq_s32(a, b)) })
}
#[inline(always)]
pub fn pick(mask: I, a: I, b: I) -> I {
    sure!({ vbslq_s32(vreinterpretq_u32_s32(mask), a, b) })
}
#[inline(always)]
pub fn unweave(a: I, b: I) -> (I, I) {
    sure!({ (vuzp1q_s32(a, b), vuzp2q_s32(a, b)) })
}

#[inline(always)]
pub fn narrow(a: I, b: I) -> H {
    sure!({ vuzp1q_u16(as_halves(a), as_halves(b)) })
}
#[inline(always)]
pub fn widen(a: H) -> (I, I) {
    sure!({
        (
            vreinterpretq_s32_u32(vmovl_u16(vget_low_u16(a))),
            vreinterpretq_s32_u32(vmovl_high_u16(a)),
        )
    })
}
#[inline(always)]
pub fn as_halves(a: I) -> H {
    sure!({ vreinterpretq_u16_s32(a) })
}
/// The lower half of each word in its upper half, too.
#[inline(always)]
pub fn twice(a: I) -> H {
    sure!({ vtrn1q_u16(as_halves(a), as_halves(a)) })
}
#[inline(always)]
pub fn unweave_halves(a: H, b: H) -> (H, H) {
    sure!({ (vuzp1q_u16(a, b), vuzp2q_u16(a, b)) })
}
#[inline(always)]
pub fn lanes(mask: H) -> u32 {
    sure!({
        let places = halves([1, 2, 4, 8, 16, 32, 64, 128]);
        u32::from(vaddvq_u16(vandq_u16(mask, places)))
    })
}
#[inline(always)]
pub fn add_halves(a: H, b: H) -> H {
    sure!({ vaddq_u16(a, b) })
}
#[inline(always)]
pub fn subtract_halves(a: H, b: H) -> H {
    sure!({ vsubq_u16(a, b) })
}
#[inline(always)]
pub fn times_halves(a: H, b: H) -> H {
    sure!({ vmulq_u16(a, b) })
}
#[inline(always)]
pub fn upper_bytes(a: H) -> H {
    sure!({ vshrq_n_u16::<8>(a) })
}
#[inline(always)]
pub fn shift_halves_up(a: H, by: u32) -> H {
    sure!({ vshlq_u16(a, vdupq_n_s16(by as i16)) })
}
#[inline(always)]
pub fn shift_halves_down(a: H, by: u32) -> H {
    sure!({ vshlq_u16(a, vdupq_n_s16(-(by as i16))) })
}
#[inline(always)]
pub fn and_halves(a: H, b: H) -> H {
    sure!({ vandq_u16(a, b) })
}
#[inline(always)]
pub fn equal_halves(a: H, b: H) -> H {
    sure!({ vceqq_u16(a, b) })
}
#[inline(always)]
pub fn least_halves(a: H, b: H) -> H {
    sure!({ vminq_u16(a, b) })
}
#[inline(always)]
pub fn most_halves(a: H, b: H) -> H {
    sure!({ vmaxq_u16(a, b) })
}
#[inline(always)]
pub fn pick_halves(mask: H, a: H, b: H) -> H {
    sure!({ vbslq_u16(mask, a, b) })
}
