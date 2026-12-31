//! Writes the instructions of blocks and of the vector units' programs; see the shared
//! writer. What has a form of its own is in `vectors`.

use std::ops::{Deref, DerefMut};

use nostyra_jit_kit::arm64;

use crate::jit::translate::Way;

#[derive(Default)]
pub struct Asm(arm64::Asm);

impl Deref for Asm {
    type Target = arm64::Asm;

    fn deref(&self) -> &arm64::Asm {
        &self.0
    }
}

impl DerefMut for Asm {
    fn deref_mut(&mut self) -> &mut arm64::Asm {
        &mut self.0
    }
}

impl Asm {
    pub fn new(base: usize) -> Self {
        Self(arm64::Asm::new(base))
    }

    /// For a program of a vector unit; the names mean the same registers here.
    pub fn of_unit(base: usize) -> Self {
        Self::new(base)
    }

    pub fn into_code(self) -> Vec<u32> {
        self.0.code
    }

    pub fn jump_later(&mut self, way: Way) -> usize {
        self.0.jump_later(way.known)
    }
}
