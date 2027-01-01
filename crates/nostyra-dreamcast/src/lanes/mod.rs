//! Eight dots at once, in the vector registers of the computer.
//!
//! Compilers find vector instructions for simple loops, but not for the texels that eight dots
//! take from eight places, and every detour through memory makes a picture much slower. So the
//! instructions are named here, for each kind of processor, and [`plain`] does the same without
//! any. All of them give the same bits: nothing here may depend on how a processor rounds,
//! joins a multiplication with a sum, or treats what is no number.

#[cfg(target_arch = "aarch64")]
#[path = "neon.rs"]
mod machine;
#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
#[path = "wasm.rs"]
mod machine;
#[cfg(all(
    any(target_arch = "x86_64", target_arch = "x86"),
    target_feature = "sse2"
))]
#[path = "sse.rs"]
mod machine;
#[cfg(not(any(
    target_arch = "aarch64",
    all(target_arch = "wasm32", target_feature = "simd128"),
    all(
        any(target_arch = "x86_64", target_arch = "x86"),
        target_feature = "sse2"
    )
)))]
use plain as machine;
// Where there is a better way, only tests use it.
#[allow(dead_code)]
mod plain;
#[cfg(test)]
mod tests;

use machine::{F, H, I};

/// Dots that are worked on together.
pub const LANES: usize = 8;

/// Numbers with a point.
#[derive(Clone, Copy)]
pub struct Reals(F, F);

/// Whole numbers of 32 bits, or masks: all ones, or zero.
#[derive(Clone, Copy)]
pub struct Words(I, I);

/// Numbers from 0 to 65535, or masks.
#[derive(Clone, Copy)]
pub struct Halves(H);

impl Reals {
    #[inline(always)]
    pub fn all(value: f32) -> Self {
        let all = machine::all_reals(value);
        Self(all, all)
    }

    #[inline(always)]
    pub fn new([a, b, c, d, e, f, g, h]: [f32; LANES]) -> Self {
        Self(machine::reals([a, b, c, d]), machine::reals([e, f, g, h]))
    }

    /// `step` times the number of the lane.
    #[inline(always)]
    pub fn multiples(step: f32) -> Self {
        Self::new([0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]) * Self::all(step)
    }

    #[inline(always)]
    pub fn array(self) -> [f32; LANES] {
        join(machine::real_array(self.0), machine::real_array(self.1))
    }

    #[inline(always)]
    pub fn one_over(self) -> Self {
        Self(machine::one_over(self.0), machine::one_over(self.1))
    }

    /// Without what is behind the point; the nearest one that there is, and 0 for what is no
    /// number.
    #[inline(always)]
    pub fn whole(self) -> Words {
        Words(machine::whole(self.0), machine::whole(self.1))
    }

    #[inline(always)]
    pub fn bits(self) -> Words {
        Words(machine::real_bits(self.0), machine::real_bits(self.1))
    }

    /// At least as large. Never for what is no number, like the next two.
    #[inline(always)]
    pub fn reaches(self, other: Self) -> Words {
        Words(
            machine::reaches(self.0, other.0),
            machine::reaches(self.1, other.1),
        )
    }

    #[inline(always)]
    pub fn exceeds(self, other: Self) -> Words {
        Words(
            machine::exceeds(self.0, other.0),
            machine::exceeds(self.1, other.1),
        )
    }

    #[inline(always)]
    pub fn equals(self, other: Self) -> Words {
        Words(
            machine::real_equals(self.0, other.0),
            machine::real_equals(self.1, other.1),
        )
    }

    /// The new numbers where `mask` is set.
    #[inline(always)]
    pub fn replaced(self, new: Self, mask: Words) -> Self {
        Self(
            machine::pick_reals(mask.0, new.0, self.0),
            machine::pick_reals(mask.1, new.1, self.1),
        )
    }
}

impl std::ops::Add for Reals {
    type Output = Self;
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        Self(
            machine::add_reals(self.0, other.0),
            machine::add_reals(self.1, other.1),
        )
    }
}

impl std::ops::Mul for Reals {
    type Output = Self;
    #[inline(always)]
    fn mul(self, other: Self) -> Self {
        Self(
            machine::times_reals(self.0, other.0),
            machine::times_reals(self.1, other.1),
        )
    }
}

impl Words {
    #[inline(always)]
    pub fn all(value: i32) -> Self {
        let all = machine::all_words(value);
        Self(all, all)
    }

    #[inline(always)]
    pub fn new([a, b, c, d, e, f, g, h]: [u32; LANES]) -> Self {
        let words = |four: [u32; 4]| machine::words(four.map(|word| word as i32));
        Self(words([a, b, c, d]), words([e, f, g, h]))
    }

    /// `step` times the number of the lane.
    #[inline(always)]
    pub fn multiples(step: i32) -> Self {
        let first = machine::words([0, step, step * 2, step * 3]);
        Self(first, machine::add(first, machine::all_words(step * 4)))
    }

    /// The first two lanes, the next two, and so on.
    #[inline(always)]
    pub fn pairs([a, b, c, d]: [u64; LANES / 2]) -> Self {
        Self(machine::pairs(a, b), machine::pairs(c, d))
    }

    #[inline(always)]
    pub fn array(self) -> [u32; LANES] {
        join(machine::word_array(self.0), machine::word_array(self.1)).map(|word| word as u32)
    }

    /// The sign counts.
    #[inline(always)]
    pub fn shifted_down(self, by: u32) -> Self {
        Self(
            machine::shift_down(self.0, by),
            machine::shift_down(self.1, by),
        )
    }

    /// Times numbers that, like these, lie between 0 and 32767.
    #[inline(always)]
    pub fn times_small(self, by: Self) -> Self {
        Self(
            machine::times_small(self.0, by.0),
            machine::times_small(self.1, by.1),
        )
    }

    #[inline(always)]
    pub fn at_most(self, other: Self) -> Self {
        Self(
            machine::least(self.0, other.0),
            machine::least(self.1, other.1),
        )
    }

    #[inline(always)]
    pub fn at_least(self, other: Self) -> Self {
        Self(
            machine::most(self.0, other.0),
            machine::most(self.1, other.1),
        )
    }

    #[inline(always)]
    pub fn equals(self, other: Self) -> Self {
        Self(
            machine::equals(self.0, other.0),
            machine::equals(self.1, other.1),
        )
    }

    /// Set where a number is not below zero.
    #[inline(always)]
    pub fn is_positive(self) -> Self {
        !self.shifted_down(31)
    }

    /// The new numbers where `mask` is set.
    #[inline(always)]
    pub fn replaced(self, new: Self, mask: Self) -> Self {
        Self(
            machine::pick(mask.0, new.0, self.0),
            machine::pick(mask.1, new.1, self.1),
        )
    }

    /// A bit for each lane of a mask.
    #[inline(always)]
    pub fn lanes(self) -> u32 {
        machine::lanes(machine::narrow(self.0, self.1))
    }

    /// The lower halves of numbers up to 32767, or of a mask.
    #[inline(always)]
    pub fn halves(self) -> Halves {
        Halves(machine::narrow(self.0, self.1))
    }

    /// The even lanes of both, and the odd ones.
    #[inline(always)]
    pub fn unwoven(self, other: Self) -> (Self, Self) {
        let (a, b) = machine::unweave(self.0, self.1);
        let (c, d) = machine::unweave(other.0, other.1);
        (Self(a, c), Self(b, d))
    }
}

macro_rules! words_operator {
    ($name:ident, $function:ident, $machine:ident) => {
        impl std::ops::$name for Words {
            type Output = Self;
            #[inline(always)]
            fn $function(self, other: Self) -> Self {
                Self(
                    machine::$machine(self.0, other.0),
                    machine::$machine(self.1, other.1),
                )
            }
        }
    };
}
words_operator!(Add, add, add);
words_operator!(Sub, sub, subtract);
words_operator!(BitAnd, bitand, and);
words_operator!(BitOr, bitor, or);

impl std::ops::Not for Words {
    type Output = Self;
    #[inline(always)]
    fn not(self) -> Self {
        let ones = machine::all_words(-1);
        Self(machine::xor(self.0, ones), machine::xor(self.1, ones))
    }
}

impl Halves {
    #[inline(always)]
    pub fn all(value: u16) -> Self {
        Self(machine::all_halves(value))
    }

    #[inline(always)]
    pub fn new(values: [u16; LANES]) -> Self {
        Self(machine::halves(values))
    }

    /// Set where the lane's bit is.
    #[inline(always)]
    pub fn from_lanes(lanes: u32) -> Self {
        let places = machine::halves([1, 2, 4, 8, 16, 32, 64, 128]);
        let mine = machine::and_halves(machine::all_halves(lanes as u16), places);
        Self(machine::equal_halves(mine, places))
    }

    #[inline(always)]
    pub fn words(self) -> Words {
        let (first, second) = machine::widen(self.0);
        Words(first, second)
    }

    #[inline(always)]
    pub fn array(self) -> [u16; LANES] {
        machine::half_array(self.0)
    }

    /// The lower 16 bits.
    #[inline(always)]
    pub fn wrapping_mul(self, by: Self) -> Self {
        Self(machine::times_halves(self.0, by.0))
    }

    #[inline(always)]
    pub fn upper_bytes(self) -> Self {
        Self(machine::upper_bytes(self.0))
    }

    #[inline(always)]
    pub fn shifted_up(self, by: u32) -> Self {
        Self(machine::shift_halves_up(self.0, by))
    }

    #[inline(always)]
    pub fn shifted_down(self, by: u32) -> Self {
        Self(machine::shift_halves_down(self.0, by))
    }

    #[inline(always)]
    pub fn equals(self, other: Self) -> Self {
        Self(machine::equal_halves(self.0, other.0))
    }

    /// The bytes as they go to memory, the lower one first.
    #[inline(always)]
    pub fn bytes(self) -> [u8; 2 * LANES] {
        let mut bytes = [0; 2 * LANES];
        for (bytes, half) in bytes.as_chunks_mut().0.iter_mut().zip(self.array()) {
            *bytes = half.to_le_bytes();
        }
        bytes
    }

    /// For numbers up to 32767.
    #[inline(always)]
    pub fn at_most(self, other: Self) -> Self {
        Self(machine::least_halves(self.0, other.0))
    }

    /// For numbers up to 32767.
    #[inline(always)]
    pub fn at_least(self, other: Self) -> Self {
        Self(machine::most_halves(self.0, other.0))
    }

    /// The new numbers where `mask` is set.
    #[inline(always)]
    pub fn replaced(self, new: Self, mask: Self) -> Self {
        Self(machine::pick_halves(mask.0, new.0, self.0))
    }
}

impl Default for Halves {
    fn default() -> Self {
        Self::all(0)
    }
}

impl std::ops::Add for Halves {
    type Output = Self;
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        Self(machine::add_halves(self.0, other.0))
    }
}

impl std::ops::Sub for Halves {
    type Output = Self;
    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        Self(machine::subtract_halves(self.0, other.0))
    }
}

#[inline(always)]
fn join<T: Copy>([a, b, c, d]: [T; 4], [e, f, g, h]: [T; 4]) -> [T; LANES] {
    [a, b, c, d, e, f, g, h]
}

/// The bytes of eight texels, each with a lane of its own: the highest byte first.
#[inline(always)]
pub fn bytes_of(texels: Words) -> [Halves; 4] {
    let (even, odd) = (
        [texels.0, texels.1].map(even_bytes),
        [texels.0, texels.1].map(odd_bytes),
    );
    spread(even, odd)
}

#[inline(always)]
fn even_bytes(texels: I) -> H {
    machine::and_halves(machine::as_halves(texels), machine::all_halves(0xFF))
}

#[inline(always)]
fn odd_bytes(texels: I) -> H {
    machine::upper_bytes(machine::as_halves(texels))
}

/// Two channels are side by side in each half: these are four dots and the other four.
#[inline(always)]
fn spread(even: [H; 2], odd: [H; 2]) -> [Halves; 4] {
    let (blue, red) = machine::unweave_halves(even[0], even[1]);
    let (green, alpha) = machine::unweave_halves(odd[0], odd[1]);
    [alpha, red, green, blue].map(Halves)
}

/// Mixes the bytes of four texels for each dot: the one that is meant, its right neighbour,
/// and the two below. `parts` say in 256ths how far to go across and down.
#[inline(always)]
pub fn mix(corners: [Words; 4], parts: [Words; 2]) -> [Halves; 4] {
    #[inline(always)]
    fn four(corners: [I; 4], [x, y]: [I; 2]) -> [H; 2] {
        // Each weight counts for two channels that lie side by side.
        let (x, y) = (machine::twice(x), machine::twice(y));
        let both = machine::upper_bytes(machine::times_halves(x, y));
        // They add up to 256, so that no sum needs more than 16 bits.
        let weights = [
            machine::subtract_halves(
                machine::subtract_halves(machine::add_halves(machine::all_halves(256), both), x),
                y,
            ),
            machine::subtract_halves(x, both),
            machine::subtract_halves(y, both),
            both,
        ];
        let [a, b, c, d] = corners;
        let [p, q, r, s] = weights;
        let sum = |of: fn(I) -> H| {
            let above = machine::add_halves(
                machine::times_halves(of(a), p),
                machine::times_halves(of(b), q),
            );
            let below = machine::add_halves(
                machine::times_halves(of(c), r),
                machine::times_halves(of(d), s),
            );
            machine::upper_bytes(machine::add_halves(above, below))
        };
        [sum(even_bytes), sum(odd_bytes)]
    }
    let [a, b, c, d] = corners;
    let [x, y] = parts;
    let first = four([a.0, b.0, c.0, d.0], [x.0, y.0]);
    let second = four([a.1, b.1, c.1, d.1], [x.1, y.1]);
    spread([first[0], second[0]], [first[1], second[1]])
}
