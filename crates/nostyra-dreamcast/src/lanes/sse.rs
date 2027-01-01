//! x86. Only SSE2, which every computer with 64 bits has.

#![allow(unsafe_code)]

/// Uses instructions that not every processor of this kind has.
macro_rules! sure {
    ($instructions:block) => {
        // SAFETY: the program is built for processors that have them, and all of them
        // work on registers only.
        unsafe { $instructions }
    };
}

#[cfg(target_arch = "x86")]
use std::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

pub type F = __m128;
pub type I = __m128i;
pub type H = __m128i;

#[inline(always)]
pub fn reals([a, b, c, d]: [f32; 4]) -> F {
    sure!({ _mm_set_ps(d, c, b, a) })
}
#[inline(always)]
pub fn words([a, b, c, d]: [i32; 4]) -> I {
    sure!({ _mm_set_epi32(d, c, b, a) })
}
#[inline(always)]
pub fn pairs(a: u64, b: u64) -> I {
    sure!({ _mm_set_epi64x(b as i64, a as i64) })
}
#[inline(always)]
pub fn halves(values: [u16; 8]) -> H {
    sure!({
        let [a, b, c, d, e, f, g, h] = values.map(|half| half as i16);
        _mm_set_epi16(h, g, f, e, d, c, b, a)
    })
}
/// The same number in every lane.
#[inline(always)]
pub fn all_reals(value: f32) -> F {
    sure!({ _mm_set1_ps(value) })
}
#[inline(always)]
pub fn all_words(value: i32) -> I {
    sure!({ _mm_set1_epi32(value) })
}
#[inline(always)]
pub fn all_halves(value: u16) -> H {
    sure!({ _mm_set1_epi16(value as i16) })
}
#[inline(always)]
pub fn real_array(a: F) -> [f32; 4] {
    word_array(real_bits(a)).map(|word| f32::from_bits(word as u32))
}
#[inline(always)]
pub fn word_array(a: I) -> [i32; 4] {
    sure!({
        [
            _mm_cvtsi128_si32(a),
            _mm_cvtsi128_si32(_mm_shuffle_epi32::<0b01>(a)),
            _mm_cvtsi128_si32(_mm_shuffle_epi32::<0b10>(a)),
            _mm_cvtsi128_si32(_mm_shuffle_epi32::<0b11>(a)),
        ]
    })
}
#[inline(always)]
pub fn half_array(a: H) -> [u16; 8] {
    sure!({
        [
            _mm_extract_epi16::<0>(a) as u16,
            _mm_extract_epi16::<1>(a) as u16,
            _mm_extract_epi16::<2>(a) as u16,
            _mm_extract_epi16::<3>(a) as u16,
            _mm_extract_epi16::<4>(a) as u16,
            _mm_extract_epi16::<5>(a) as u16,
            _mm_extract_epi16::<6>(a) as u16,
            _mm_extract_epi16::<7>(a) as u16,
        ]
    })
}

#[inline(always)]
pub fn add_reals(a: F, b: F) -> F {
    sure!({ _mm_add_ps(a, b) })
}
#[inline(always)]
pub fn times_reals(a: F, b: F) -> F {
    sure!({ _mm_mul_ps(a, b) })
}
#[inline(always)]
pub fn one_over(a: F) -> F {
    sure!({ _mm_div_ps(_mm_set1_ps(1.0), a) })
}
#[inline(always)]
pub fn whole(a: F) -> I {
    sure!({
        // The instruction gives the least number for everything that does not fit.
        let is_too_large = _mm_castps_si128(_mm_cmpge_ps(a, _mm_set1_ps(2_147_483_648.0)));
        let is_number = _mm_castps_si128(_mm_cmpord_ps(a, a));
        _mm_and_si128(_mm_xor_si128(_mm_cvttps_epi32(a), is_too_large), is_number)
    })
}
#[inline(always)]
pub fn real_bits(a: F) -> I {
    sure!({ _mm_castps_si128(a) })
}
#[inline(always)]
pub fn reaches(a: F, b: F) -> I {
    sure!({ _mm_castps_si128(_mm_cmpge_ps(a, b)) })
}
#[inline(always)]
pub fn exceeds(a: F, b: F) -> I {
    sure!({ _mm_castps_si128(_mm_cmpgt_ps(a, b)) })
}
#[inline(always)]
pub fn real_equals(a: F, b: F) -> I {
    sure!({ _mm_castps_si128(_mm_cmpeq_ps(a, b)) })
}
#[inline(always)]
pub fn pick_reals(mask: I, a: F, b: F) -> F {
    sure!({ _mm_castsi128_ps(pick(mask, real_bits(a), real_bits(b))) })
}

#[inline(always)]
pub fn add(a: I, b: I) -> I {
    sure!({ _mm_add_epi32(a, b) })
}
#[inline(always)]
pub fn subtract(a: I, b: I) -> I {
    sure!({ _mm_sub_epi32(a, b) })
}
#[inline(always)]
pub fn and(a: I, b: I) -> I {
    sure!({ _mm_and_si128(a, b) })
}
#[inline(always)]
pub fn or(a: I, b: I) -> I {
    sure!({ _mm_or_si128(a, b) })
}
#[inline(always)]
pub fn xor(a: I, b: I) -> I {
    sure!({ _mm_xor_si128(a, b) })
}
#[inline(always)]
pub fn shift_down(a: I, by: u32) -> I {
    sure!({ _mm_sra_epi32(a, _mm_cvtsi32_si128(by as i32)) })
}
#[inline(always)]
pub fn times_small(a: I, b: I) -> I {
    sure!({
        // The upper halves are zero.
        _mm_madd_epi16(a, b)
    })
}
#[inline(always)]
pub fn least(a: I, b: I) -> I {
    sure!({ pick(_mm_cmpgt_epi32(a, b), b, a) })
}
#[inline(always)]
pub fn most(a: I, b: I) -> I {
    sure!({ pick(_mm_cmpgt_epi32(a, b), a, b) })
}
#[inline(always)]
pub fn equals(a: I, b: I) -> I {
    sure!({ _mm_cmpeq_epi32(a, b) })
}
#[inline(always)]
pub fn pick(mask: I, a: I, b: I) -> I {
    sure!({ _mm_or_si128(_mm_and_si128(mask, a), _mm_andnot_si128(mask, b)) })
}
#[inline(always)]
pub fn unweave(a: I, b: I) -> (I, I) {
    sure!({
        let (a, b) = (_mm_castsi128_ps(a), _mm_castsi128_ps(b));
        (
            _mm_castps_si128(_mm_shuffle_ps::<0b10_00_10_00>(a, b)),
            _mm_castps_si128(_mm_shuffle_ps::<0b11_01_11_01>(a, b)),
        )
    })
}

#[inline(always)]
pub fn narrow(a: I, b: I) -> H {
    sure!({ _mm_packs_epi32(a, b) })
}
#[inline(always)]
pub fn widen(a: H) -> (I, I) {
    sure!({
        {
            let zero = _mm_setzero_si128();
            (_mm_unpacklo_epi16(a, zero), _mm_unpackhi_epi16(a, zero))
        }
    })
}
#[inline(always)]
pub fn as_halves(a: I) -> H {
    a
}
/// The lower half of each word in its upper half, too.
#[inline(always)]
pub fn twice(a: I) -> H {
    sure!({ _mm_or_si128(a, _mm_slli_epi32::<16>(a)) })
}
/// For numbers up to 32767.
#[inline(always)]
pub fn unweave_halves(a: H, b: H) -> (H, H) {
    sure!({
        let lower = _mm_set1_epi32(0xFFFF);
        (
            _mm_packs_epi32(_mm_and_si128(a, lower), _mm_and_si128(b, lower)),
            _mm_packs_epi32(_mm_srli_epi32::<16>(a), _mm_srli_epi32::<16>(b)),
        )
    })
}
#[inline(always)]
pub fn lanes(mask: H) -> u32 {
    sure!({ _mm_movemask_epi8(_mm_packs_epi16(mask, _mm_setzero_si128())) as u32 })
}
#[inline(always)]
pub fn add_halves(a: H, b: H) -> H {
    sure!({ _mm_add_epi16(a, b) })
}
#[inline(always)]
pub fn subtract_halves(a: H, b: H) -> H {
    sure!({ _mm_sub_epi16(a, b) })
}
#[inline(always)]
pub fn times_halves(a: H, b: H) -> H {
    sure!({ _mm_mullo_epi16(a, b) })
}
#[inline(always)]
pub fn upper_bytes(a: H) -> H {
    sure!({ _mm_srli_epi16::<8>(a) })
}
#[inline(always)]
pub fn shift_halves_up(a: H, by: u32) -> H {
    sure!({ _mm_sll_epi16(a, _mm_cvtsi32_si128(by as i32)) })
}
#[inline(always)]
pub fn shift_halves_down(a: H, by: u32) -> H {
    sure!({ _mm_srl_epi16(a, _mm_cvtsi32_si128(by as i32)) })
}
#[inline(always)]
pub fn and_halves(a: H, b: H) -> H {
    sure!({ _mm_and_si128(a, b) })
}
#[inline(always)]
pub fn equal_halves(a: H, b: H) -> H {
    sure!({ _mm_cmpeq_epi16(a, b) })
}
#[inline(always)]
pub fn least_halves(a: H, b: H) -> H {
    sure!({ _mm_min_epi16(a, b) })
}
#[inline(always)]
pub fn most_halves(a: H, b: H) -> H {
    sure!({ _mm_max_epi16(a, b) })
}
#[inline(always)]
pub fn pick_halves(mask: H, a: H, b: H) -> H {
    pick(mask, a, b)
}
