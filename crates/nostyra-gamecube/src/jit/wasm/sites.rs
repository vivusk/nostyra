//! Remembers which loads and stores reached the locked cache or the gather pipe while the
//! interpreter ran them. Only those get code for it: the others stay short.

use crate::jit::{entry, ENTRIES};

pub const CACHE: u8 = 1;
pub const PIPE: u8 = 2;

/// Bits for every instruction that memory can hold.
pub struct Sites(Vec<u8>);

impl Default for Sites {
    fn default() -> Self {
        Self(vec![0; ENTRIES])
    }
}

impl Sites {
    /// Something reached such a place just before `next`.
    pub fn note(&mut self, next: u32, what: u8) {
        self.0[entry(next)] |= what;
    }

    pub fn before(&self, next: u32) -> u8 {
        self.0[entry(next)]
    }
}
