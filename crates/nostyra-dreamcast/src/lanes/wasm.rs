//! WebAssembly with its vector instructions, which the web edition asks for.

use std::arch::wasm32::*;

pub type F = v128;
pub type I = v128;
pub type H = v128;

#[inline(always)]
pub fn reals([a, b, c, d]: [f32; 4]) -> F {
    f32x4(a, b, c, d)
}
#[inline(always)]
pub fn words([a, b, c, d]: [i32; 4]) -> I {
    i32x4(a, b, c, d)
}
#[inline(always)]
pub fn pairs(a: u64, b: u64) -> I {
    u64x2(a, b)
}
#[inline(always)]
pub fn halves([a, b, c, d, e, f, g, h]: [u16; 8]) -> H {
    u16x8(a, b, c, d, e, f, g, h)
}
/// The same number in every lane.
#[inline(always)]
pub fn all_reals(value: f32) -> F {
    f32x4_splat(value)
}
#[inline(always)]
pub fn all_words(value: i32) -> I {
    i32x4_splat(value)
}
#[inline(always)]
pub fn all_halves(value: u16) -> H {
    u16x8_splat(value)
}
#[inline(always)]
pub fn real_array(a: F) -> [f32; 4] {
    word_array(a).map(|word| f32::from_bits(word as u32))
}
#[inline(always)]
pub fn word_array(a: I) -> [i32; 4] {
    [
        i32x4_extract_lane::<0>(a),
        i32x4_extract_lane::<1>(a),
        i32x4_extract_lane::<2>(a),
        i32x4_extract_lane::<3>(a),
    ]
}
#[inline(always)]
pub fn half_array(a: H) -> [u16; 8] {
    [
        u16x8_extract_lane::<0>(a),
        u16x8_extract_lane::<1>(a),
        u16x8_extract_lane::<2>(a),
        u16x8_extract_lane::<3>(a),
        u16x8_extract_lane::<4>(a),
        u16x8_extract_lane::<5>(a),
        u16x8_extract_lane::<6>(a),
        u16x8_extract_lane::<7>(a),
    ]
}

#[inline(always)]
pub fn add_reals(a: F, b: F) -> F {
    f32x4_add(a, b)
}
#[inline(always)]
pub fn times_reals(a: F, b: F) -> F {
    f32x4_mul(a, b)
}
#[inline(always)]
pub fn one_over(a: F) -> F {
    f32x4_div(f32x4_splat(1.0), a)
}
#[inline(always)]
pub fn whole(a: F) -> I {
    i32x4_trunc_sat_f32x4(a)
}
#[inline(always)]
pub fn real_bits(a: F) -> I {
    a
}
#[inline(always)]
pub fn reaches(a: F, b: F) -> I {
    f32x4_ge(a, b)
}
#[inline(always)]
pub fn exceeds(a: F, b: F) -> I {
    f32x4_gt(a, b)
}
#[inline(always)]
pub fn real_equals(a: F, b: F) -> I {
    f32x4_eq(a, b)
}
#[inline(always)]
pub fn pick_reals(mask: I, a: F, b: F) -> F {
    v128_bitselect(a, b, mask)
}

#[inline(always)]
pub fn add(a: I, b: I) -> I {
    i32x4_add(a, b)
}
#[inline(always)]
pub fn subtract(a: I, b: I) -> I {
    i32x4_sub(a, b)
}
#[inline(always)]
pub fn and(a: I, b: I) -> I {
    v128_and(a, b)
}
#[inline(always)]
pub fn or(a: I, b: I) -> I {
    v128_or(a, b)
}
#[inline(always)]
pub fn xor(a: I, b: I) -> I {
    v128_xor(a, b)
}
#[inline(always)]
pub fn shift_down(a: I, by: u32) -> I {
    i32x4_shr(a, by)
}
#[inline(always)]
pub fn times_small(a: I, b: I) -> I {
    i32x4_mul(a, b)
}
#[inline(always)]
pub fn least(a: I, b: I) -> I {
    i32x4_min(a, b)
}
#[inline(always)]
pub fn most(a: I, b: I) -> I {
    i32x4_max(a, b)
}
#[inline(always)]
pub fn equals(a: I, b: I) -> I {
    i32x4_eq(a, b)
}
#[inline(always)]
pub fn pick(mask: I, a: I, b: I) -> I {
    v128_bitselect(a, b, mask)
}
#[inline(always)]
pub fn unweave(a: I, b: I) -> (I, I) {
    (
        i32x4_shuffle::<0, 2, 4, 6>(a, b),
        i32x4_shuffle::<1, 3, 5, 7>(a, b),
    )
}

#[inline(always)]
pub fn narrow(a: I, b: I) -> H {
    i16x8_narrow_i32x4(a, b)
}
#[inline(always)]
pub fn widen(a: H) -> (I, I) {
    (u32x4_extend_low_u16x8(a), u32x4_extend_high_u16x8(a))
}
#[inline(always)]
pub fn as_halves(a: I) -> H {
    a
}
/// The lower half of each word in its upper half, too.
#[inline(always)]
pub fn twice(a: I) -> H {
    v128_or(a, i32x4_shl(a, 16))
}
/// For numbers up to 32767.
#[inline(always)]
pub fn unweave_halves(a: H, b: H) -> (H, H) {
    let lower = i32x4_splat(0xFFFF);
    (
        i16x8_narrow_i32x4(v128_and(a, lower), v128_and(b, lower)),
        i16x8_narrow_i32x4(u32x4_shr(a, 16), u32x4_shr(b, 16)),
    )
}
#[inline(always)]
pub fn lanes(mask: H) -> u32 {
    u32::from(i16x8_bitmask(mask))
}
#[inline(always)]
pub fn add_halves(a: H, b: H) -> H {
    i16x8_add(a, b)
}
#[inline(always)]
pub fn subtract_halves(a: H, b: H) -> H {
    i16x8_sub(a, b)
}
#[inline(always)]
pub fn times_halves(a: H, b: H) -> H {
    i16x8_mul(a, b)
}
#[inline(always)]
pub fn upper_bytes(a: H) -> H {
    u16x8_shr(a, 8)
}
#[inline(always)]
pub fn shift_halves_up(a: H, by: u32) -> H {
    u16x8_shl(a, by)
}
#[inline(always)]
pub fn shift_halves_down(a: H, by: u32) -> H {
    u16x8_shr(a, by)
}
#[inline(always)]
pub fn and_halves(a: H, b: H) -> H {
    v128_and(a, b)
}
#[inline(always)]
pub fn equal_halves(a: H, b: H) -> H {
    i16x8_eq(a, b)
}
#[inline(always)]
pub fn least_halves(a: H, b: H) -> H {
    i16x8_min(a, b)
}
#[inline(always)]
pub fn most_halves(a: H, b: H) -> H {
    i16x8_max(a, b)
}
#[inline(always)]
pub fn pick_halves(mask: H, a: H, b: H) -> H {
    v128_bitselect(a, b, mask)
}
