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
    /// Not of the card, but of what is in the slot next to it.
    pub const VIBRATION: u32 = 0x100;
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
///
/// `port` is the controller's: 0 to 3 are called A to D.
pub fn file_name(product: &str, game: &str, port: usize) -> String {
    let is_empty = |c: char| c.is_control() || c.is_whitespace();
    let name = match product.trim() {
        product if product.chars().all(is_empty) => game.trim(),
        product => product,
    };
    let is_odd = |c: char| c.is_control() || " <>:\"/\\|?*".contains(c);
    let letter = ["A", "B", "C", "D"][port % 4];
    format!("{}.{letter}1.bin", name.replace(is_odd, "_"))
}

/// The date and the time as the card gives them, from the seconds since 1950.
pub fn date(seconds: u32) -> [u8; 8] {
    let (mut days, rest) = (seconds / 86_400, seconds % 86_400);
    let mut year = 1950;
    let is_long = |year: u32| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    while days >= 365 + u32::from(is_long(year)) {
        days -= 365 + u32::from(is_long(year));
        year += 1;
    }
    let february = 28 + u32::from(is_long(year));
    let mut month = 0;
    let lengths = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    while days >= lengths[month] {
        days -= lengths[month];
        month += 1;
    }
    let [low, high, ..] = year.to_le_bytes();
    let [day, hour, minute, second] = [days + 1, rest / 3600, rest / 60 % 60, rest % 60];
    [
        low,
        high,
        month as u8 + 1,
        day as u8,
        hour as u8,
        minute as u8,
        second as u8,
        0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_those_of_flycast() {
        assert_eq!(file_name("NSTY-00001", "x", 0), "NSTY-00001.A1.bin");
        assert_eq!(file_name("T1401N    ", "x", 1), "T1401N.B1.bin");
        assert_eq!(file_name("T 12/3:4  ", "x", 2), "T_12_3_4.C1.bin");
        assert_eq!(file_name("a_b.c&d'e ", "x", 3), "a_b.c&d'e.D1.bin");
        assert_eq!(file_name("  ", "a game", 0), "a_game.A1.bin");
        assert_eq!(file_name("\0\0\0", "a game", 0), "a_game.A1.bin");
    }

    #[test]
    fn dates_come_from_seconds() {
        assert_eq!(date(0), [0x9E, 7, 1, 1, 0, 0, 0, 0]);
        // Leap days, and the last seconds of a year.
        let day = 86_400;
        assert_eq!(date(789 * day)[2..4], [2, 29]);
        assert_eq!(date(790 * day)[2..4], [3, 1]);
        assert_eq!(date(1096 * day - 1), [0xA0, 7, 12, 31, 23, 59, 59, 0]);
        // 2026-12-26 12:34:56, as other calendars count from 1970.
        let seconds = 1_798_288_496 + 631_152_000;
        assert_eq!(date(seconds), [0xEA, 7, 12, 26, 12, 34, 56, 0]);
        assert_eq!(date(u32::MAX)[..2], [0x26, 8]);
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
