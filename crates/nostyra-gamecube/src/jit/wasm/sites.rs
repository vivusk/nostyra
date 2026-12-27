//! Remembers which loads and stores reached the locked cache or the gather pipe while the
//! interpreter ran them. Only those get code for it: the others stay short.

use crate::jit::{entries, entry};
use crate::model::Model;

pub const CACHE: u8 = 1;
pub const PIPE: u8 = 2;

/// Bits for every instruction that memory can hold.
pub struct Sites(Vec<u8>);

impl Sites {
    pub fn of(model: Model) -> Self {
        Self(vec![0; entries(model)])
    }

    /// Something reached such a place just before `next`.
    pub fn note(&mut self, next: u32, what: u8) {
        let entry = entry(next, self.0.len());
        self.0[entry] |= what;
    }

    pub fn before(&self, next: u32) -> u8 {
        self.0[entry(next, self.0.len())]
    }
}
