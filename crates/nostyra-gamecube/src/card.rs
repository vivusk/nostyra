//! A memory card: flash memory behind the serial bus, and an empty one's contents.

use nostyra_core_kit::state_codec::{StateCodec, StateItem};

/// Of a card with 251 blocks for games.
const BYTES: usize = 2 * 1024 * 1024;
pub(crate) const SECTOR: usize = 0x2000;
const PAGE: usize = 128;

mod command {
    pub const IDENTITY: u8 = 0x00;
    pub const READ: u8 = 0x52;
    pub const INTERRUPT: u8 = 0x81;
    pub const STATUS: u8 = 0x83;
    pub const ERASE_SECTOR: u8 = 0xF1;
    pub const PROGRAM: u8 = 0xF2;
    pub const ERASE_CARD: u8 = 0xF4;
}

/// Ready, and unlocked: the console need not go through the unlocking.
const READY: u8 = 0x41;

pub struct Card {
    data: Vec<u8>,
    /// Something was written since the last look.
    changed: bool,
    interrupts: bool,
    /// Bytes since the card was selected, and the first ones of them.
    position: usize,
    head: [u8; 5],
    page: [u8; PAGE],
}

impl Card {
    /// Takes the contents of a card. They must have a size that cards had.
    pub fn new(data: Vec<u8>) -> Option<Self> {
        Self::has_size(data.len()).then(|| Self::holding(data))
    }

    pub fn has_size(bytes: usize) -> bool {
        bytes.is_power_of_two() && (1 << 19..=1 << 24).contains(&bytes)
    }

    /// An empty card, ready for games. `number` tells cards apart.
    pub fn formatted(number: u16, japanese: bool) -> Self {
        let mut data = vec![0xFF; BYTES];
        let time = u64::from(number) + 0x1000;
        // The serial number: a row of random numbers from the time, plus the identity of
        // the flash chip, which is all zero here as in the console's settings.
        let next = |random: u64| (random * 0x41C6_4E6D + 0x3039) >> 16;
        let mut random = time;
        for byte in &mut data[..12] {
            random = next(random);
            *byte = random as u8;
            random = next(random) & 0x7FFF;
        }
        data[0x0C..0x14].copy_from_slice(&time.to_be_bytes());
        data[0x14..0x22].fill(0);
        put(&mut data, 0x22, (BYTES >> 17) as u16);
        put(&mut data, 0x24, japanese.into());
        seal(&mut data[..0x200], 0..0x1FC, 0x1FC);
        for (count, start) in [0x2000, 0x4000].into_iter().enumerate() {
            let directory = &mut data[start..start + SECTOR];
            put(directory, 0x1FFA, count as u16);
            seal(directory, 0..0x1FFC, 0x1FFC);
        }
        for (count, start) in [0x6000, 0x8000].into_iter().enumerate() {
            let table = &mut data[start..start + SECTOR];
            table.fill(0);
            put(table, 4, count as u16);
            put(table, 6, (BYTES / SECTOR - 5) as u16);
            put(table, 8, 4);
            seal(table, 4..SECTOR, 0);
        }
        Self {
            changed: true,
            ..Self::holding(data)
        }
    }

    /// Stands for an empty slot in a saved state.
    pub fn nothing() -> Self {
        Self::holding(Vec::new())
    }

    fn holding(data: Vec<u8>) -> Self {
        Self {
            data,
            changed: false,
            interrupts: false,
            position: 0,
            head: [0; 5],
            page: [0xFF; PAGE],
        }
    }

    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Whether something was written since this was asked the last time.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn select(&mut self) {
        self.position = 0;
        self.head = [0; 5];
    }

    /// The end of a command. True if the card will call when it is done.
    pub fn release(&mut self) -> bool {
        let written = self.position;
        self.position = 0;
        let mask = self.data.len() - 1;
        match self.head[0] {
            command::ERASE_SECTOR if written >= 3 => {
                let at = self.address() & mask & !(SECTOR - 1);
                self.data[at..at + SECTOR].fill(0xFF);
            }
            command::PROGRAM if written > 5 => {
                let count = (written - 5).min(PAGE);
                let at = self.address() & mask & !(PAGE - 1);
                // Flash memory: programming only clears bits.
                for (byte, new) in self.data[at..at + count].iter_mut().zip(&self.page) {
                    *byte &= new;
                }
            }
            command::ERASE_CARD if written >= 3 => self.data.fill(0xFF),
            _ => return false,
        }
        self.changed = true;
        self.interrupts
    }

    fn address(&self) -> usize {
        let [_, a, b, c, d] = self.head.map(usize::from);
        (a & 0x7F) << 17 | b << 9 | (c & 3) << 7 | d & 0x7F
    }

    /// One byte each way.
    pub fn exchange(&mut self, value: u8) -> u8 {
        let position = self.position;
        self.position += 1;
        if let Some(byte) = self.head.get_mut(position) {
            *byte = value;
        }
        match self.head[0] {
            command::IDENTITY if (2..6).contains(&position) => {
                // The size in megabits. The other bits mean sectors of 8 KiB, and four
                // bytes of waiting before data.
                let identity = (self.data.len() >> 17) as u32;
                identity.to_be_bytes()[position - 2]
            }
            command::READ if position >= 9 => {
                self.data[(self.address() + position - 9) & (self.data.len() - 1)]
            }
            command::PROGRAM if position >= 5 => {
                self.page[(position - 5) % PAGE] = value;
                0
            }
            command::INTERRUPT if position == 1 => {
                self.interrupts = value & 1 != 0;
                0
            }
            command::STATUS if position >= 2 => READY,
            // Nothing ever fails, so there is no status to clear.
            _ => 0,
        }
    }
}

impl StateItem for Card {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.data);
        codec.item(&mut self.interrupts);
        let mut position = self.position as u32;
        codec.item(&mut position);
        self.position = position as usize & 0xFFFF;
        codec.item(&mut self.head);
        codec.item(&mut self.page);
        self.changed |= codec.is_loading();
    }
}

pub(crate) fn put(block: &mut [u8], at: usize, value: u16) {
    block[at..at + 2].copy_from_slice(&value.to_be_bytes());
}

/// The two sums that a block carries.
pub(crate) fn seal(block: &mut [u8], covered: std::ops::Range<usize>, at: usize) {
    let (mut sum, mut inverse) = (0u16, 0u16);
    for word in block[covered].as_chunks::<2>().0 {
        let word = u16::from_be_bytes(*word);
        sum = sum.wrapping_add(word);
        inverse = inverse.wrapping_add(!word);
    }
    let whole = |sum| if sum == 0xFFFF { 0 } else { sum };
    put(block, at, whole(sum));
    put(block, at + 2, whole(inverse));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(card: &mut Card, bytes: &[u8]) -> Vec<u8> {
        card.select();
        bytes.iter().map(|&byte| card.exchange(byte)).collect()
    }

    fn at(code: u8, address: usize) -> [u8; 5] {
        [
            code,
            (address >> 17) as u8,
            (address >> 9) as u8,
            (address >> 7 & 3) as u8,
            (address & 0x7F) as u8,
        ]
    }

    fn word(card: &Card, at: usize) -> u16 {
        u16::from_be_bytes([card.data[at], card.data[at + 1]])
    }

    #[test]
    fn it_tells_its_size_and_that_it_is_ready() {
        let mut card = Card::formatted(0, false);
        assert_eq!(command(&mut card, &[0; 6]), [0, 0, 0, 0, 0, 0x10]);
        assert_eq!(command(&mut card, &[0x83, 0, 0]), [0, 0, READY]);
        assert!(!card.release());
    }

    #[test]
    fn a_page_is_erased_written_and_read() {
        let mut card = Card::formatted(0, false);
        card.take_changed();
        command(&mut card, &[0x81, 1]);
        assert!(!card.release());
        let place = 0x1F_C280;
        // Programming only clears bits.
        for (byte, expected) in [(0x3C, 0x3C), (0x0F, 0x0C)] {
            let mut program = at(0xF2, place).to_vec();
            program.extend([byte; PAGE]);
            command(&mut card, &program);
            assert!(card.release(), "it calls when it is done");
            let mut read = at(0x52, place).to_vec();
            read.extend([0; 4 + 512]);
            let got = command(&mut card, &read);
            assert!(got[9..9 + PAGE].iter().all(|&b| b == expected));
            assert!(got[9 + PAGE..].iter().all(|&b| b == 0xFF));
            card.release();
        }
        assert!(card.take_changed() && !card.take_changed());
        command(&mut card, &at(0xF1, place)[..3]);
        assert!(card.release());
        assert_eq!(card.data[place], 0xFF);
    }

    #[test]
    fn a_new_card_has_whole_blocks_and_nothing_on_it() {
        let card = Card::formatted(1, true);
        for (covered, sums) in [
            (0..0x1FC, 0x1FC),
            (0x2000..0x3FFC, 0x3FFC),
            (0x4000..0x5FFC, 0x5FFC),
            (0x6004..0x8000, 0x6000),
            (0x8004..0xA000, 0x8000),
        ] {
            let sum = covered
                .step_by(2)
                .fold(0u16, |sum, at| sum.wrapping_add(word(&card, at)));
            assert_eq!(word(&card, sums), if sum == 0xFFFF { 0 } else { sum });
        }
        assert_eq!((word(&card, 0x22), word(&card, 0x24)), (16, 1));
        assert_eq!(word(&card, 0x6006), 251);
        assert!(Card::new(card.data().to_vec()).is_some());
        assert!(Card::new(vec![0; 1000]).is_none());
    }
}
