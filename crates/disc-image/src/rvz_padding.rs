//! The packing inside the chunks of `.rvz` files: padding that Nintendo's tools made with a
//! pseudorandom generator is kept as the generator's seed.

use crate::rvz_image::{be32, DAMAGED, SECTOR_BYTES, TOP_BIT};
use crate::DiscError;

/// Runs of plain bytes and of padding, each with its length before it. `at` is where the
/// chunk lies on the disc: the padding begins anew in every sector.
pub(crate) fn unpack_runs(mut packed: &[u8], at: u64, bytes: usize) -> Result<Vec<u8>, DiscError> {
    let mut out = Vec::with_capacity(bytes);
    while packed.len() >= 4 && out.len() < bytes {
        let word = be32(packed, 0);
        let count = (word & !TOP_BIT) as usize;
        packed = &packed[4..];
        if count > bytes - out.len() {
            return Err(DAMAGED);
        }
        if word & TOP_BIT == 0 {
            out.extend_from_slice(packed.get(..count).ok_or(DAMAGED)?);
            packed = &packed[count..];
        } else {
            let seed = packed.get(..Padding::SEED_BYTES).ok_or(DAMAGED)?;
            let skip = (at + out.len() as u64) % SECTOR_BYTES;
            Padding::new(seed).write(skip as usize, count, &mut out);
            packed = &packed[Padding::SEED_BYTES..];
        }
    }
    Ok(out)
}

/// The generator of the padding: a lagged Fibonacci generator with exclusive or, lags 32
/// and 521.
struct Padding {
    words: [u32; Self::WORDS],
}

impl Padding {
    const WORDS: usize = 521;
    const LAG: usize = 32;
    const SEED_WORDS: usize = 17;
    const SEED_BYTES: usize = Self::SEED_WORDS * 4;

    fn new(seed: &[u8]) -> Self {
        let mut words = [0; Self::WORDS];
        for (i, word) in words.iter_mut().take(Self::SEED_WORDS).enumerate() {
            *word = be32(seed, i * 4);
        }
        for i in Self::SEED_WORDS..Self::WORDS {
            words[i] = words[i - 17] << 23 ^ words[i - 16] >> 9 ^ words[i - 1];
        }
        let mut padding = Self { words };
        for _ in 0..4 {
            padding.advance();
        }
        padding
    }

    fn advance(&mut self) {
        for i in 0..Self::LAG {
            self.words[i] ^= self.words[i + Self::WORDS - Self::LAG];
        }
        for i in Self::LAG..Self::WORDS {
            self.words[i] ^= self.words[i - Self::LAG];
        }
    }

    fn write(&mut self, skip: usize, count: usize, out: &mut Vec<u8>) {
        let buffer = Self::WORDS * 4;
        for _ in 0..skip / buffer {
            self.advance();
        }
        let mut at = skip % buffer;
        for _ in 0..count {
            if at == buffer {
                self.advance();
                at = 0;
            }
            let word = self.words[at / 4];
            // The second byte really is shifted by 18.
            out.push((word >> [24, 18, 8, 0][at % 4]) as u8);
            at += 1;
        }
    }
}
