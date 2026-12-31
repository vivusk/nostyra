//! Where addresses of the main processor lead, as a table: one look for each access.

use crate::cpu::msr;
use crate::model::{place_of, MORE_AT, RAM_BYTES};

/// Memory is mapped in pieces of 8 MB: the first memory has three of them.
pub const PIECE_BITS: u32 = 23;
const PIECES: usize = 1 << (32 - PIECE_BITS);
const _: () =
    assert!(RAM_BYTES.is_multiple_of(1 << PIECE_BITS) && MORE_AT.is_multiple_of(1 << PIECE_BITS));

/// What to add to an address of each piece to have its place in `Console::ram`. The sum lies
/// behind the end of memory where there is none.
pub struct Windows {
    add: Box<[u32; PIECES]>,
    /// The bits of MSR for which this and all of a block's functions are right.
    pub fits: u32,
}

pub const LOOKED_AT: u32 = msr::FP | msr::DR;

impl Default for Windows {
    fn default() -> Self {
        Self {
            add: Box::new([0; PIECES]),
            fits: 0,
        }
    }
}

impl Windows {
    /// Makes it right for a state of MSR.
    pub fn prepare(&mut self, msr: u32) {
        let fits = msr & msr::DR | msr::FP;
        if self.fits == fits {
            return;
        }
        self.fits = fits;
        for (piece, add) in self.add.iter_mut().enumerate() {
            let at = (piece as u32) << PIECE_BITS;
            // As `Console::read32` and `Console::physical` have it.
            let place = match (at >> 28, msr & msr::DR != 0) {
                (0xE, _) => place_of(u32::MAX),
                (_, true) => place_of(at & 0x3FFF_FFFF),
                (_, false) => place_of(at),
            };
            *add = (place as u32).wrapping_sub(at);
        }
    }

    #[inline(always)]
    pub fn place(&self, at: u32) -> usize {
        at.wrapping_add(self.add[(at >> PIECE_BITS) as usize]) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::Console;
    use crate::model::Model;

    #[test]
    fn the_table_leads_where_the_interpreter_goes() {
        for model in [Model::GameCube, Model::Wii] {
            for mode in [0, msr::DR] {
                let mut console = Console::of(model);
                console.cpu.msr = mode;
                console.windows.prepare(mode);
                let bytes = console.ram.len();
                for piece in 0..PIECES as u32 {
                    for at in [0, 0x12_3458, (1 << PIECE_BITS) - 8] {
                        let at = piece << PIECE_BITS | at;
                        let place = console.windows.place(at);
                        let wanted = match at >> 28 {
                            0xE => usize::MAX,
                            _ => place_of(console.physical(at)),
                        };
                        assert_eq!(place < bytes, wanted < bytes, "{at:08X}");
                        assert!(place >= bytes || place == wanted, "{at:08X}");
                    }
                }
            }
        }
    }
}
