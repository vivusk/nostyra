//! For processors whose vector instructions are not known here. It also says what the others
//! have to do.

pub type F = [f32; 4];
pub type I = [i32; 4];
pub type H = [u16; 8];

#[inline(always)]
fn each<T: Copy, U: Copy, R, const N: usize>(
    a: [T; N],
    b: [U; N],
    each: impl Fn(T, U) -> R,
) -> [R; N] {
    std::array::from_fn(|lane| each(a[lane], b[lane]))
}

fn mask(is_set: bool) -> i32 {
    -i32::from(is_set)
}

pub fn reals(values: [f32; 4]) -> F {
    values
}
pub fn words(values: [i32; 4]) -> I {
    values
}
pub fn pairs(a: u64, b: u64) -> I {
    [a as i32, (a >> 32) as i32, b as i32, (b >> 32) as i32]
}
pub fn halves(values: [u16; 8]) -> H {
    values
}
/// The same number in every lane.
pub fn all_reals(value: f32) -> F {
    [value; 4]
}
pub fn all_words(value: i32) -> I {
    [value; 4]
}
pub fn all_halves(value: u16) -> H {
    [value; 8]
}
pub fn real_array(a: F) -> [f32; 4] {
    a
}
pub fn word_array(a: I) -> [i32; 4] {
    a
}
pub fn half_array(a: H) -> [u16; 8] {
    a
}

pub fn add_reals(a: F, b: F) -> F {
    each(a, b, |a, b| a + b)
}
pub fn times_reals(a: F, b: F) -> F {
    each(a, b, |a, b| a * b)
}
pub fn one_over(a: F) -> F {
    a.map(|a| 1.0 / a)
}
pub fn whole(a: F) -> I {
    a.map(|a| a as i32)
}
pub fn real_bits(a: F) -> I {
    a.map(|a| a.to_bits() as i32)
}
pub fn reaches(a: F, b: F) -> I {
    each(a, b, |a, b| mask(a >= b))
}
pub fn exceeds(a: F, b: F) -> I {
    each(a, b, |a, b| mask(a > b))
}
pub fn real_equals(a: F, b: F) -> I {
    each(a, b, |a, b| mask(a == b))
}
pub fn pick_reals(mask: I, a: F, b: F) -> F {
    pick(mask, real_bits(a), real_bits(b)).map(|word| f32::from_bits(word as u32))
}

pub fn add(a: I, b: I) -> I {
    each(a, b, i32::wrapping_add)
}
pub fn subtract(a: I, b: I) -> I {
    each(a, b, i32::wrapping_sub)
}
pub fn and(a: I, b: I) -> I {
    each(a, b, |a, b| a & b)
}
pub fn or(a: I, b: I) -> I {
    each(a, b, |a, b| a | b)
}
pub fn xor(a: I, b: I) -> I {
    each(a, b, |a, b| a ^ b)
}
pub fn shift_down(a: I, by: u32) -> I {
    a.map(|a| a >> by)
}
pub fn times_small(a: I, b: I) -> I {
    each(a, b, i32::wrapping_mul)
}
pub fn least(a: I, b: I) -> I {
    each(a, b, i32::min)
}
pub fn most(a: I, b: I) -> I {
    each(a, b, i32::max)
}
pub fn equals(a: I, b: I) -> I {
    each(a, b, |a, b| mask(a == b))
}
pub fn pick(mask: I, a: I, b: I) -> I {
    std::array::from_fn(|lane| a[lane] & mask[lane] | b[lane] & !mask[lane])
}
pub fn unweave(a: I, b: I) -> (I, I) {
    ([a[0], a[2], b[0], b[2]], [a[1], a[3], b[1], b[3]])
}

pub fn narrow(a: I, b: I) -> H {
    std::array::from_fn(|lane| {
        if lane < 4 {
            a[lane] as u16
        } else {
            b[lane - 4] as u16
        }
    })
}
pub fn widen(a: H) -> (I, I) {
    let four = |first: usize| std::array::from_fn(|lane| i32::from(a[first + lane]));
    (four(0), four(4))
}
pub fn as_halves(a: I) -> H {
    std::array::from_fn(|lane| (a[lane / 2] >> (lane % 2 * 16)) as u16)
}
/// The lower half of each word in its upper half, too.
pub fn twice(a: I) -> H {
    std::array::from_fn(|lane| a[lane / 2] as u16)
}
pub fn unweave_halves(a: H, b: H) -> (H, H) {
    let at = |lane: usize| if lane < 8 { a[lane] } else { b[lane - 8] };
    (
        std::array::from_fn(|lane| at(lane * 2)),
        std::array::from_fn(|lane| at(lane * 2 + 1)),
    )
}
pub fn lanes(mask: H) -> u32 {
    (0..8).fold(0, |all, lane| all | u32::from(mask[lane] & 1) << lane)
}
pub fn add_halves(a: H, b: H) -> H {
    each(a, b, u16::wrapping_add)
}
pub fn subtract_halves(a: H, b: H) -> H {
    each(a, b, u16::wrapping_sub)
}
pub fn times_halves(a: H, b: H) -> H {
    each(a, b, u16::wrapping_mul)
}
pub fn upper_bytes(a: H) -> H {
    a.map(|a| a >> 8)
}
pub fn shift_halves_up(a: H, by: u32) -> H {
    a.map(|a| a << by)
}
pub fn shift_halves_down(a: H, by: u32) -> H {
    a.map(|a| a >> by)
}
pub fn and_halves(a: H, b: H) -> H {
    each(a, b, |a, b| a & b)
}
pub fn equal_halves(a: H, b: H) -> H {
    each(a, b, |a, b| if a == b { u16::MAX } else { 0 })
}
pub fn least_halves(a: H, b: H) -> H {
    each(a, b, u16::min)
}
pub fn most_halves(a: H, b: H) -> H {
    each(a, b, u16::max)
}
pub fn pick_halves(mask: H, a: H, b: H) -> H {
    std::array::from_fn(|lane| a[lane] & mask[lane] | b[lane] & !mask[lane])
}
