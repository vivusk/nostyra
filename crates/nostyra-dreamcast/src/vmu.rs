//! The memory card (Visual Memory) in the first controller: 256 blocks of 512 bytes, a small
//! screen and a clock. Only the blocks matter here; what is drawn on the screen is not shown.

use nostyra_core_kit::{StateCodec, StateItem};

pub const SIZE: usize = 128 << 10;
const BLOCK: usize = 512;
const BLOCKS: usize = SIZE / BLOCK;
/// A block is written in so many parts.
const PARTS: usize = 4;
const PART: usize = BLOCK / PARTS;

/// Where things are on a formatted card.
const ROOT: usize = 255;
const TABLE: usize = 254;
const LAST_OF_DIRECTORY: usize = 253;
const DIRECTORY_BLOCKS: usize = 13;
const ICON_BLOCKS: u16 = 200;
/// Marks in the table: a free block, and the last one of a file.
const FREE: u16 = 0xFFFC;
const LAST: u16 = 0xFFFA;

pub mod function {
    pub const STORAGE: u32 = 2;
    pub const SCREEN: u32 = 4;
    pub const CLOCK: u32 = 8;
}

pub struct Card {
    pub data: Box<[u8; SIZE]>,
}

impl StateItem for Card {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.data[..]);
    }
}

impl Card {
    /// A formatted, empty card.
    pub fn new() -> Self {
        let mut card = Self {
            data: crate::memory::zeroed!(u8, SIZE),
        };
        card.format();
        card
    }

    fn put(&mut self, block: usize, at: usize, bytes: &[u8]) {
        self.data[block * BLOCK + at..][..bytes.len()].copy_from_slice(bytes);
    }

    fn format(&mut self) {
        // This says that the card is formatted.
        self.put(ROOT, 0, &[0x55; 16]);
        // White, and the date in decimal digits: 1999-01-01, a Friday.
        self.put(ROOT, 0x10, &[1, 0xFF, 0xFF, 0xFF, 0x64]);
        self.put(ROOT, 0x30, &[0x19, 0x99, 0x01, 0x01, 0, 0, 0, 4]);
        // Sizes and places: the last block, the root, the table, the directory, the icon's
        // shape, and the blocks for files.
        let numbers = [
            ROOT as u16,
            0,
            ROOT as u16,
            TABLE as u16,
            1,
            LAST_OF_DIRECTORY as u16,
            DIRECTORY_BLOCKS as u16,
            0,
            ICON_BLOCKS,
            31,
            0,
            0x80,
        ];
        for (i, number) in numbers.into_iter().enumerate() {
            self.put(ROOT, 0x40 + 2 * i, &number.to_le_bytes());
        }
        for block in 0..BLOCKS {
            // The directory goes on downwards.
            let first = LAST_OF_DIRECTORY + 1 - DIRECTORY_BLOCKS;
            let next = match block {
                ROOT | TABLE => LAST,
                _ if block == first => LAST,
                _ if block > first => block as u16 - 1,
                _ => FREE,
            };
            self.put(TABLE, 2 * block, &next.to_le_bytes());
        }
    }

    /// What programs want to know before they use the card: a part of the root block. Without
    /// a format there is none, but the card is as large as ever.
    pub fn about(&self) -> [u8; 24] {
        let root = &self.data[ROOT * BLOCK..];
        if root[..16] == [0x55; 16] {
            std::array::from_fn(|i| root[0x40 + i])
        } else {
            Self::new().about()
        }
    }

    pub fn read(&self, block: usize) -> Option<&[u8]> {
        self.data
            .as_chunks::<BLOCK>()
            .0
            .get(block)
            .map(|block| &block[..])
    }

    /// False if there is no such place.
    pub fn write(&mut self, block: usize, part: usize, bytes: &[u8]) -> bool {
        let is_there = block < BLOCKS && part < PARTS && bytes.len() == PART;
        if is_there {
            self.put(block, part * PART, bytes);
        }
        is_there
    }
}

/// The name of the file with the card of a game, as Flycast has it: after the number of the
/// product, or after the game's file if there is none.
pub fn file_name(product: &str, game: &str) -> String {
    let is_empty = |c: char| c.is_control() || c.is_whitespace();
    let name = match product.trim() {
        product if product.chars().all(is_empty) => game.trim(),
        product => product,
    };
    let is_odd = |c: char| c.is_control() || " <>:\"/\\|?*".contains(c);
    format!("{}.A1.bin", name.replace(is_odd, "_"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_those_of_flycast() {
        assert_eq!(file_name("NSTY-00001", "x"), "NSTY-00001.A1.bin");
        assert_eq!(file_name("T1401N    ", "x"), "T1401N.A1.bin");
        assert_eq!(file_name("T 12/3:4  ", "x"), "T_12_3_4.A1.bin");
        assert_eq!(file_name("a_b.c&d'e ", "x"), "a_b.c&d'e.A1.bin");
        assert_eq!(file_name("  ", "a game"), "a_game.A1.bin");
        assert_eq!(file_name("\0\0\0", "a game"), "a_game.A1.bin");
    }

    #[test]
    fn a_new_card_is_formatted() {
        let card = Card::new();
        let word = |at: usize| u16::from_le_bytes([card.data[at], card.data[at + 1]]);
        let table = |block: usize| word(TABLE * BLOCK + 2 * block);
        assert!((0..241).all(|block| table(block) == FREE));
        // All blocks of the directory, one after the other.
        let mut block = LAST_OF_DIRECTORY;
        for _ in 1..DIRECTORY_BLOCKS {
            block = table(block).into();
        }
        assert_eq!((block, table(block)), (241, LAST));
        assert_eq!(card.about()[6..8], [254, 0]);
        let mut other = Card::new();
        other.data.fill(0xE5);
        assert_eq!(other.about(), card.about());
    }
}
