//! The queue of the picture decoder's input, read bit by bit, the upper bits first.

/// Quadwords that the queue holds, and those that the decoder holds besides.
const QUEUE: usize = 8;
const HELD: usize = 2;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Bits {
    data: Vec<u8>,
    /// The bit in the first quadword that is next.
    at: usize,
    /// Something was read since the queue was emptied.
    begun: bool,
}

kept!(Bits { data, at, begun });

impl Bits {
    pub fn clear(&mut self, at: u32) {
        self.data.clear();
        self.at = at as usize & 127;
        self.begun = false;
    }

    pub fn begin(&mut self) {
        self.begun = true;
    }

    fn held(&self) -> usize {
        if self.begun {
            HELD.min(self.data.len() / 16)
        } else {
            0
        }
    }

    pub fn is_possible(&self) -> bool {
        self.at < 128 && self.data.len() <= 16 * (QUEUE + HELD)
    }

    /// How many quadwords may come.
    pub fn room(&self) -> usize {
        (QUEUE + HELD * usize::from(self.begun)).saturating_sub(self.data.len() / 16)
    }

    pub fn push(&mut self, data: &[u8]) {
        self.data.extend_from_slice(data);
    }

    /// Where it is, how many quadwords wait and how many are held, as the register has it.
    pub fn place(&self) -> u32 {
        let queued = (self.data.len() / 16 - self.held()).min(15);
        self.at as u32 | (queued as u32) << 8 | (self.held() as u32) << 16
    }

    pub fn queued(&self) -> u32 {
        self.place() >> 8 & 15
    }

    pub fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.at)
    }

    /// The next 32 bits; what has not come yet is zero.
    #[inline(always)]
    pub fn peek(&self) -> u32 {
        let from = self.at / 8;
        let word = match self.data.get(from..from + 8) {
            Some(bytes) => u64::from_be_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            None => (0..8).fold(0, |word, i| {
                word << 8 | u64::from(self.data.get(from + i).copied().unwrap_or(0))
            }),
        };
        (word << (self.at % 8) >> 32) as u32
    }

    /// Goes on by some bits, unless there are not as many.
    #[inline(always)]
    pub fn skip(&mut self, count: usize) -> Option<()> {
        if self.left() < count {
            return None;
        }
        self.at += count;
        if self.at >= 128 {
            let whole = self.at / 128;
            self.data.drain(..whole * 16);
            self.at %= 128;
        }
        Some(())
    }

    /// Up to 32 bits.
    #[inline(always)]
    pub fn take(&mut self, count: usize) -> Option<u32> {
        let value = (u64::from(self.peek()) >> (32 - count)) as u32;
        self.skip(count)?;
        Some(value)
    }

    /// Whole bytes, as many as there are up to the length of `to`.
    pub fn take_bytes(&mut self, to: &mut [u8]) -> usize {
        let count = (self.left() / 8).min(to.len());
        for place in &mut to[..count] {
            *place = self.take(8).unwrap_or(0) as u8;
        }
        count
    }

    /// Bits up to the next whole byte.
    pub fn odd(&self) -> usize {
        self.at.wrapping_neg() % 8
    }
}
