//! Remembers which loads and stores reached the locked cache or the gather pipe while the
//! interpreter ran them. Only those get code for it: the others stay short.

use super::pages::Pages;

pub const CACHE: u8 = 1;
pub const PIPE: u8 = 2;

/// Bits for every instruction.
pub struct Sites(Pages<u8>);

impl Default for Sites {
    fn default() -> Self {
        Self(Pages::new())
    }
}

impl Sites {
    /// Something reached such a place just before `next`.
    pub fn note(&mut self, next: u32, what: u8) {
        let known = self.before(next);
        if known & what == 0 {
            self.0.set(next, known | what);
        }
    }

    pub fn before(&self, next: u32) -> u8 {
        self.0.get(next)
    }
}
