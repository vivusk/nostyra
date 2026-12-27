//! The drive's lid: the user changes the disc.

use crate::console::Console;
use crate::disc::Disc;

pub const COVER: u32 = 0x6004;
const OPEN: u32 = 1;
const MASK: u32 = 1 << 1;
const MOVED: u32 = 1 << 2;
/// What the drive says about commands while it is open: the lid, and no disc.
pub const OPEN_ERROR: u32 = 0x0102_3A00;

impl Console {
    pub fn is_open(&self) -> bool {
        self.hw.get32(COVER) & OPEN != 0
    }

    pub fn open_lid(&mut self) {
        self.move_lid(OPEN);
    }

    /// Closes the drive with a disc inside, or without one.
    pub fn close_lid(&mut self, disc: Option<Disc>) {
        self.disc = disc;
        self.move_lid(0);
    }

    fn move_lid(&mut self, state: u32) {
        self.stream_command(0xE101_0000, 0, 0);
        let cover = self.hw.get32(COVER) & MASK;
        self.hw.set32(COVER, cover | MOVED | state);
        self.look_for_interrupts();
    }

    pub fn cover_calls(&self) -> bool {
        self.hw.get32(COVER) & (MASK | MOVED) == MASK | MOVED
    }

    /// A one takes the flag away.
    pub fn write_cover(&mut self, value: u32) {
        let old = self.hw.get32(COVER);
        let kept = old & OPEN | old & MOVED & !value;
        self.hw.set32(COVER, kept | value & MASK);
        self.look_for_interrupts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_hears_of_the_lid() {
        let mut console = Console::new();
        console.hw.set32(0x3004, 1 << 2);
        console.write_cover(MASK);
        console.open_lid();
        assert!(console.is_open() && console.interrupts() != 0);
        // A read fails, and the drive says why.
        for (command, flag) in [(0xA800_0000, 1 << 2), (0xE000_0000, 1 << 4)] {
            console.hw.set32(0x6000, 0x7E);
            console.hw.set32(0x6000, 0x2A);
            console.hw.set32(0x6008, command);
            console.disc_done();
            assert_eq!(console.hw.get32(0x6000) & 0x54, flag);
        }
        assert_eq!(console.hw.get32(0x6020), OPEN_ERROR);
        console.write_cover(MASK | MOVED);
        console.close_lid(None);
        assert!(!console.is_open() && console.cover_calls());
    }
}
