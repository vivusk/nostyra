//! Writes the instructions of blocks and of the vector units' programs; see the shared
//! writer. `vectors` and `numbers` have those with vectors.

use std::ops::{Deref, DerefMut};

use nostyra_jit_kit::x64;

use super::registers::{OF_BLOCKS, OF_UNITS};
use crate::jit::translate::names::{Reg, RAM};
use crate::jit::translate::Way;

pub struct Asm(x64::Asm);

impl Deref for Asm {
    type Target = x64::Asm;

    fn deref(&self) -> &x64::Asm {
        &self.0
    }
}

impl DerefMut for Asm {
    fn deref_mut(&mut self) -> &mut x64::Asm {
        &mut self.0
    }
}

impl Asm {
    /// For a block of the main processor.
    pub fn new(base: usize) -> Self {
        Self(x64::Asm::new(base, &OF_BLOCKS))
    }

    /// For a program of a vector unit.
    pub fn of_unit(base: usize) -> Self {
        Self(x64::Asm::new(base, &OF_UNITS))
    }

    pub fn into_code(self) -> Vec<u8> {
        self.0.out.code
    }

    /// Moves of `1 << size` bytes of main memory, `at` from its start.
    pub fn load(&mut self, size: usize, to: Reg, at: Reg) {
        if size == 4 {
            self.ldr_q_at(to, RAM, at);
        } else {
            self.0.load(size, to, at);
        }
    }

    pub fn store(&mut self, size: usize, from: Reg, at: Reg) {
        if size == 4 {
            self.str_q_at(from, RAM, at);
        } else {
            self.0.store(size, from, at);
        }
    }

    pub fn jump_later(&mut self, way: Way) -> usize {
        self.0.jump_later(way.known)
    }
}
