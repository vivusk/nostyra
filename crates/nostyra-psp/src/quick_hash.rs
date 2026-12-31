//! A hash for tables whose keys nobody chooses to do harm: the standard one is made to stand
//! that, and takes several times as long.

use std::hash::{BuildHasherDefault, Hasher};

pub type Quick = BuildHasherDefault<QuickHasher>;

#[derive(Default)]
pub struct QuickHasher(u64);

impl QuickHasher {
    #[inline(always)]
    fn add(&mut self, value: u64) {
        // 2^64 divided by the golden ratio: every bit reaches the upper ones.
        self.0 = (self.0.rotate_left(23) ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

impl Hasher for QuickHasher {
    fn finish(&self) -> u64 {
        // Tables look at the lowest bits, too.
        self.0 ^ self.0 >> 32
    }
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|byte| self.add(u64::from(*byte)));
    }
    fn write_u8(&mut self, value: u8) {
        self.add(value.into());
    }
    fn write_u32(&mut self, value: u32) {
        self.add(value.into());
    }
    fn write_u64(&mut self, value: u64) {
        self.add(value);
    }
    fn write_usize(&mut self, value: usize) {
        self.add(value as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::hash::Hash;

    #[test]
    fn neighbours_get_places_of_their_own() {
        let mut places = HashSet::new();
        for address in 0..64_u32 {
            for size in 0..64_u32 {
                let mut hasher = QuickHasher::default();
                [address * 0x1000, size, 9].hash(&mut hasher);
                places.insert(hasher.finish() % 0x1_0000);
            }
        }
        // By chance it would be 3970.
        assert!(places.len() > 3800, "{}", places.len());
    }
}
