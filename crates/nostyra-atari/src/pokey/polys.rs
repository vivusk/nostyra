//! POKEY's shift registers. They never stop, so each is a table that is looked up by time.

/// A shift register of `BITS` bits that goes through `LENGTH` states.
struct Poly<const LENGTH: usize, const WORDS: usize>([u64; WORDS]);

impl<const LENGTH: usize, const WORDS: usize> Poly<LENGTH, WORDS> {
    /// The output for each clock, a bit each. `tap` feeds back together with bit 0.
    const fn new(bits: u32, tap: u32) -> Self {
        let mut words = [0; WORDS];
        let mut state = (1 << bits) - 1;
        let mut at = 0;
        while at < LENGTH {
            words[at / 64] |= (state as u64 & 1) << (at % 64);
            state = state >> 1 | ((state ^ state >> tap) & 1) << (bits - 1);
            at += 1;
        }
        Self(words)
    }

    #[inline(always)]
    fn bit(&self, clock: u32) -> bool {
        let at = clock as usize % LENGTH;
        self.0[at / 64] >> (at % 64) & 1 != 0
    }

    /// Eight outputs in a row, the first lowest.
    fn byte(&self, clock: u32) -> u8 {
        (0..8).fold(0, |byte, i| byte | u8::from(self.bit(clock + i)) << i)
    }
}

static POLY_4: Poly<15, 1> = Poly::new(4, 1);
static POLY_5: Poly<31, 1> = Poly::new(5, 2);
static POLY_9: Poly<511, 8> = Poly::new(9, 5);
static POLY_17: Poly<131_071, 2048> = Poly::new(17, 5);

/// Outputs of the shift registers at a clock since they started.
#[derive(Clone, Copy)]
pub struct Polys {
    pub clock: i64,
    /// The long one has only 9 bits.
    pub short: bool,
}

impl Polys {
    #[inline(always)]
    fn at(self, length: i64) -> u32 {
        (self.clock % length) as u32
    }

    pub fn four(self) -> bool {
        POLY_4.bit(self.at(15))
    }

    pub fn five(self) -> bool {
        POLY_5.bit(self.at(31))
    }

    pub fn long(self) -> bool {
        if self.short {
            POLY_9.bit(self.at(511))
        } else {
            POLY_17.bit(self.at(131_071))
        }
    }

    /// What the program can read of the long one.
    pub fn random(self) -> u8 {
        if self.short {
            POLY_9.byte(self.at(511))
        } else {
            POLY_17.byte(self.at(131_071))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The longest sequence that this many bits can make has one 1 more than zeros.
    #[test]
    fn sequences_are_as_long_as_can_be() {
        let ones = |words: &[u64]| words.iter().map(|word| word.count_ones()).sum::<u32>();
        assert_eq!(ones(&POLY_4.0), 8);
        assert_eq!(ones(&POLY_5.0), 16);
        assert_eq!(ones(&POLY_9.0), 256);
        assert_eq!(ones(&POLY_17.0), 65_536);
    }
}
