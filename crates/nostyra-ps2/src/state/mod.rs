//! Saved states: the whole machine as it is between two fields, the same on every platform
//! and with or without translated code. What a program has on its way to or from the
//! graphics card is waited for first. A state is read into a new machine, which takes the
//! place of the running one only if everything about it is right.

#[macro_use]
pub mod codec;
mod checks;
#[cfg(test)]
mod tests;

use crate::console::Console;
use codec::{Codec, Kept};

/// Goes up when something else is saved. Never change what a released version has.
pub const VERSION: u32 = 2;
pub const TAG: [u8; 8] = *b"NOSTYPS2";
/// The tag, the version, the size of the rest, the game, and a sum over the rest.
pub const HEADER: usize = 32;

/// Tells one row of bytes from another; damage to a state shows.
pub fn sum(data: &[u8]) -> u64 {
    let (words, rest) = data.as_chunks::<8>();
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    let words = words.iter().chain([&last]).map(|w| u64::from_le_bytes(*w));
    words.fold(data.len() as u64, |sum, word| {
        let sum = (sum ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        sum ^ sum >> 32
    })
}

impl Console {
    /// How large a state is now; 0 while the graphics card still has to answer, as in a
    /// page.
    pub fn state_size(&mut self) -> usize {
        if !self.gs.gather() {
            return 0;
        }
        let mut codec = Codec::measure();
        self.sync(&mut codec);
        HEADER + codec.position()
    }

    /// Writes a state; false if there is no room, or the graphics card has yet to answer.
    pub fn save_state(&mut self, to: &mut [u8]) -> bool {
        let size = self.state_size();
        if size == 0 || to.len() < size {
            return false;
        }
        let (to, more) = to.split_at_mut(size);
        more.fill(0);
        let (header, body) = to.split_at_mut(HEADER);
        self.sync(&mut Codec::save(body));
        header[..8].copy_from_slice(&TAG);
        header[8..12].copy_from_slice(&VERSION.to_le_bytes());
        header[12..16].copy_from_slice(&(body.len() as u32).to_le_bytes());
        header[16..24].copy_from_slice(&self.game.to_le_bytes());
        header[24..].copy_from_slice(&sum(body).to_le_bytes());
        true
    }

    /// Goes on from a state. False, and no change, if it is not one of this game or if
    /// anything is wrong with it.
    pub fn load_state(&mut self, from: &[u8]) -> bool {
        let Some((header, rest)) = from.split_first_chunk::<HEADER>() else {
            return false;
        };
        let half = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| header[at + i]));
        let word = |at: usize| u64::from_le_bytes(std::array::from_fn(|i| header[at + i]));
        if header[..8] != TAG || half(8) != VERSION || word(16) != self.game {
            return false;
        }
        let Some(body) = rest.get(..half(12) as usize) else {
            return false;
        };
        if sum(body) != word(24) {
            return false;
        }
        let mut codec = Codec::load(body);
        let mut new = Self::new();
        new.sync(&mut codec);
        if !codec.is_whole() || new.game != self.game || !new.is_possible() {
            return false;
        }
        self.become_other(new);
        true
    }

    /// Goes on as another machine, with what is around this one: the disc, the graphics
    /// card, and whoever looks at its memory.
    fn become_other(&mut self, mut new: Self) {
        self.memory.copy_from_slice(&new.memory);
        std::mem::swap(&mut self.memory, &mut new.memory);
        new.way = self.way;
        new.jit = std::mem::take(&mut self.jit);
        new.plans = std::mem::take(&mut self.plans);
        new.notes = std::mem::take(&mut self.notes);
        new.said = std::mem::take(&mut self.said);
        new.counts = self.counts;
        new.gs.counts = self.gs.counts;
        new.gs.chip = self.gs.chip.take();
        new.gs.low.choose(self.gs.low.is_chosen());
        new.side.keep_surroundings(&mut self.side);
        *self = new;
        self.gs.restore_picture_memory();
        // Nothing that was made from the old programs counts any more.
        self.code_changed();
        self.programs_changed(0);
        self.programs_changed(1);
    }
}
