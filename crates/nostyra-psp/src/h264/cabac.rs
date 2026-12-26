//! The arithmetic decoder (9.3.1, 9.3.3.2). Decisions are taken by contexts that learn how
//! probable each value is.

use super::cabac_tables::{CONTEXTS, LESS, RANGES, STARTS};

pub struct Cabac<'a> {
    bytes: &'a [u8],
    at: usize,
    /// As in the standard, 9 bits.
    range: u32,
    /// The offset of the standard, with `more` bits behind it that are not in use yet.
    offset: u64,
    more: u32,
    /// Of each context: how sure it is, and in the lowest bit the more probable value.
    contexts: [u8; CONTEXTS],
}

impl<'a> Cabac<'a> {
    pub fn new(bytes: &'a [u8], starts: usize, quantizer: i32) -> Self {
        let contexts = STARTS[starts].map(|(m, n)| {
            let start = ((i32::from(m) * quantizer) >> 4) + i32::from(n);
            let start = start.clamp(1, 126) as u8;
            if start <= 63 {
                (63 - start) << 1
            } else {
                (start - 64) << 1 | 1
            }
        });
        let mut cabac = Self {
            bytes,
            at: 0,
            range: 0,
            offset: 0,
            more: 0,
            contexts,
        };
        cabac.begin(0);
        cabac
    }

    fn begin(&mut self, at: usize) {
        self.at = at;
        (self.offset, self.more, self.range) = (0, 0, 510);
        // The first nine bits are in use from the start.
        for _ in 0..2 {
            self.offset = self.offset << 8 | self.next_byte();
        }
        self.more = 7;
        self.fill();
    }

    /// Zeros behind the end.
    #[inline]
    fn next_byte(&mut self) -> u64 {
        let byte = self.bytes.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        byte.into()
    }

    #[inline]
    fn fill(&mut self) {
        while self.more <= 40 {
            self.offset = self.offset << 8 | self.next_byte();
            self.more += 8;
        }
    }

    /// Whether more was used than there is. A good stream ends with the last bit in use.
    pub fn is_past_end(&self) -> bool {
        self.used_bits() > 8 * self.bytes.len()
    }

    fn used_bits(&self) -> usize {
        8 * self.at - self.more as usize
    }

    #[inline]
    pub fn decide(&mut self, context: usize) -> bool {
        let state = &mut self.contexts[context];
        let less = u32::from(RANGES[usize::from(*state >> 1)][self.range as usize >> 6 & 3]);
        self.range -= less;
        let border = u64::from(self.range) << self.more;
        let mut value = *state & 1;
        if self.offset < border {
            if *state < 62 << 1 {
                *state += 2;
            }
            if self.range < 256 {
                self.range <<= 1;
                self.more -= 1;
            }
        } else {
            self.offset -= border;
            value ^= 1;
            // The most uncertain ones change their mind.
            let probable = if *state < 2 { value } else { value ^ 1 };
            *state = LESS[usize::from(*state >> 1)] << 1 | probable;
            let shift = less.leading_zeros() - 23;
            self.range = less << shift;
            self.more -= shift;
        }
        if self.more < 8 {
            self.fill();
        }
        value != 0
    }

    /// One with both values equally probable.
    #[inline]
    pub fn even(&mut self) -> bool {
        self.more -= 1;
        let border = u64::from(self.range) << self.more;
        let value = self.offset >= border;
        if value {
            self.offset -= border;
        }
        if self.more < 8 {
            self.fill();
        }
        value
    }

    /// Whether something ends here: the slice, or the use of this decoder for a macroblock.
    pub fn ends(&mut self) -> bool {
        self.range -= 2;
        if self.offset >= u64::from(self.range) << self.more {
            return true;
        }
        if self.range < 256 {
            self.range <<= 1;
            self.more -= 1;
        }
        if self.more < 8 {
            self.fill();
        }
        false
    }

    /// Bytes that stand as they are, after `ends`.
    pub fn plain(&mut self, count: usize) -> Option<&'a [u8]> {
        let start = self.used_bits().div_ceil(8);
        let bytes = self.bytes.get(start..start + count)?;
        self.begin(start + count);
        Some(bytes)
    }

    /// As many ones as `context` gives, up to `most`.
    #[inline]
    pub fn count(&mut self, most: u32, context: impl Fn(u32) -> usize) -> u32 {
        let mut count = 0;
        while count < most && self.decide(context(count)) {
            count += 1;
        }
        count
    }

    /// The part of a large number behind its first one (9.3.2.3). Numbers that no good stream
    /// has end somewhere.
    pub fn golomb(&mut self, mut bits: u32) -> u32 {
        let mut number = 0;
        while bits < 16 && self.even() {
            number += 1 << bits;
            bits += 1;
        }
        for bit in (0..bits).rev() {
            number += u32::from(self.even()) << bit;
        }
        number
    }
}
