//! One bit for each of a line's 160 pixels.

pub const WIDTH: usize = 160;

/// Pixel x is bit `x % 64` of word `x / 64`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineBits(pub [u64; 3]);

impl LineBits {
    pub const NONE: Self = Self([0; 3]);

    /// The pixels in `from..to`.
    #[inline(always)]
    pub fn range(from: u32, to: u32) -> Self {
        let below = |x: u32, word: u32| {
            let x = x.saturating_sub(word * 64);
            if x >= 64 {
                !0
            } else {
                (1u64 << x) - 1
            }
        };
        Self(std::array::from_fn(|i| {
            below(to, i as u32) & !below(from, i as u32)
        }))
    }

    /// Sets the pixels from `x` on whose bits are set. Nothing may reach past the line.
    #[inline(always)]
    pub fn put(&mut self, x: u32, bits: u64) {
        let wide = u128::from(bits) << (x & 63);
        let word = (x >> 6) as usize;
        self.0[word] |= wide as u64;
        if word < 2 {
            self.0[word + 1] |= (wide >> 64) as u64;
        }
    }

    #[inline(always)]
    pub fn and(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & other.0[i]))
    }

    #[inline(always)]
    pub fn or(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] | other.0[i]))
    }

    #[inline(always)]
    pub fn without(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & !other.0[i]))
    }

    #[inline(always)]
    pub fn is_empty(self) -> bool {
        self.0[0] | self.0[1] | self.0[2] == 0
    }

    #[inline(always)]
    pub fn meets(self, other: Self) -> bool {
        !self.and(other).is_empty()
    }

    /// The eight pixels from `8 * group` on.
    #[inline(always)]
    pub fn group(self, group: usize) -> usize {
        (self.0[group >> 3] >> ((group & 7) * 8)) as usize & 0xFF
    }
}
