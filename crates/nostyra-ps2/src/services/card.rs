//! Memory cards. For now there is none in either slot.

use super::{words, Answer};
use crate::console::Console;

/// What the library calls results.
const NO_CARD: u32 = -2i32 as u32;

/// Libraries only ask that the modules are not older than themselves.
const NEWEST: u32 = 0x0FFF;

impl Console {
    pub(super) fn serve_cards(&mut self, function: u32, at: u32) -> Answer {
        let word = |i: u32| self.side.word(at + i * 4);
        let (port, slot, back) = (word(1), word(2), word(7));
        match function {
            0xFE | 0x70 => (words(&[0, NEWEST, NEWEST]), Vec::new(), 0),
            // Nothing in the slot: no kind, no room, no format.
            0x01 | 0x78 => {
                let more = if back == 0 {
                    Vec::new()
                } else if function == 1 {
                    vec![(back, vec![0; 0x94])]
                } else {
                    vec![(back, vec![0; 0x30])]
                };
                (words(&[NO_CARD]), more, 0)
            }
            _ => {
                self.note(|| format!("card function {function:X} for {port}/{slot}"));
                (words(&[NO_CARD]), Vec::new(), 0)
            }
        }
    }
}
