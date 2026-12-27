//! The serial bus of the memory cards and of the chip with the clock and the settings.

use crate::card::Card;
use crate::console::{Console, Event};
use crate::model::Model;
use nostyra_core_kit::state_codec::StateCodec;
use nostyra_core_kit::state_fields;

/// Western letters that programs may read, in place of the console's own. They are made
/// from Noto Sans by `examples/letters.rs`.
const LETTERS: u32 = 0x1F_CF00;
static LETTERS_DATA: &[u8] = include_bytes!("../../../assets/fonts/system-letters.yay0");
/// Those of the consoles of Japan.
const JAPANESE: u32 = 0x1A_FF00;
static JAPANESE_DATA: &[u8] = include_bytes!("../../../assets/fonts/system-letters-japanese.yay0");
const CLOCK: u32 = 0x80_0000;
const SETTINGS: u32 = 0x80_0004;
const TEXT: u32 = 0x80_0400;

/// Bits of a channel's status.
mod status {
    pub const CHIP_CALLS: u32 = 1 << 1;
    pub const COPY_DONE: u32 = 1 << 3;
    pub const CHIP_SELECT: u32 = 7 << 7;
    pub const CARD_MOVED: u32 = 1 << 11;
    pub const CARD_THERE: u32 = 1 << 12;
    pub const FLAGS: u32 = CHIP_CALLS | COPY_DONE | CARD_MOVED;
}

/// Into how many parts of a second a card's writing fits: a guess, for the games only need
/// it to call some time after the command.
const CARD_WRITES: u64 = 10_000;

pub struct Exi {
    channels: [Channel; 3],
    settings: [u8; 64],
    pub cards: [Option<Card>; 2],
    /// Seconds from the start of the year 2000 to the machine's start, in local time. To
    /// be set before a game starts.
    pub clock: u32,
    pub text: String,
}

#[derive(Default, Clone, Copy)]
struct Channel {
    status: u32,
    address: u32,
    length: u32,
    control: u32,
    data: u32,
    /// The first four bytes since the chip was selected, and how many came.
    command: u32,
    position: u32,
}

impl Default for Exi {
    fn default() -> Self {
        let mut settings = [0u8; 64];
        // Stereo, and the first start is over.
        settings[0x13] = 0x2C;
        let (mut sum, mut inverse) = (0u16, 0u16);
        for pair in settings[0x0C..0x14].as_chunks::<2>().0 {
            let half = u16::from_be_bytes([pair[0], pair[1]]);
            sum = sum.wrapping_add(half);
            inverse = inverse.wrapping_add(!half);
        }
        settings[..2].copy_from_slice(&sum.to_be_bytes());
        settings[2..4].copy_from_slice(&inverse.to_be_bytes());
        // The sums of the cards' identities, which are all zero.
        settings[0x3A..0x3C].fill(0xFF);
        Self {
            channels: [Channel::default(); 3],
            settings,
            cards: [None, None],
            clock: 800_000_000,
            text: String::new(),
        }
    }
}

state_fields!(Channel: status, address, length, control, data, command, position);

impl Exi {
    /// Saves or loads everything; `cards` are the sizes of the cards in the state.
    pub fn sync(&mut self, codec: &mut StateCodec<'_>, cards: [u32; 2]) {
        codec.item(&mut self.channels);
        codec.item(&mut self.settings);
        codec.item(&mut self.clock);
        for (slot, bytes) in self.cards.iter_mut().zip(cards) {
            if codec.is_loading() {
                let same = slot
                    .as_ref()
                    .is_some_and(|c| c.data().len() == bytes as usize);
                if !same {
                    *slot = Card::new(vec![0; bytes as usize]);
                }
            }
            // An empty slot takes the room of a card without contents.
            match slot {
                Some(card) => codec.item(card),
                None => codec.item(&mut Card::nothing()),
            }
        }
    }

    pub fn interrupt(&self) -> bool {
        self.channels
            .iter()
            .any(|c| c.status & c.status << 1 & status::FLAGS != 0)
    }

    pub fn read(&self, at: u32) -> u32 {
        let number = ((at & 0x3F) / 0x14) as usize;
        let Some(c) = self.channels.get(number) else {
            return 0;
        };
        match (at & 0x3F) % 0x14 {
            0 => {
                let card = self.cards.get(number).is_some_and(Option::is_some);
                c.status | if card { status::CARD_THERE } else { 0 }
            }
            4 => c.address,
            8 => c.length,
            12 => c.control,
            _ => c.data,
        }
    }
}

impl Console {
    /// What the console's clock says: seconds from the start of the year 2000.
    pub fn clock_seconds(&self) -> u32 {
        let gone = (self.now() / self.hw.model.hz()) as u32;
        self.exi.clock.wrapping_add(gone)
    }

    pub fn exi_write(&mut self, at: u32, value: u32) {
        let number = ((at & 0x3F) / 0x14) as usize;
        let address_bits = match self.hw.model {
            Model::GameCube => 0x03FF_FFE0,
            Model::Wii => 0x1FFF_FFE0,
        };
        let Some(c) = self.exi.channels.get_mut(number) else {
            return;
        };
        match (at & 0x3F) % 0x14 {
            0 => {
                let flags = c.status & status::FLAGS & !value;
                let old = c.status & status::CHIP_SELECT;
                c.status = value & !(status::FLAGS | status::CARD_THERE) | flags;
                if old != value & status::CHIP_SELECT {
                    self.exi_select(number, old);
                }
                self.look_for_interrupts();
            }
            4 => c.address = value & address_bits,
            8 => c.length = value & 0x03FF_FFE0,
            12 => {
                c.control = value & !1;
                if value & 1 != 0 {
                    self.exi_transfer(number, value);
                    self.exi.channels[number].status |= status::COPY_DONE;
                    self.look_for_interrupts();
                }
            }
            _ => c.data = value,
        }
    }

    /// Another chip of a channel is selected, or none.
    fn exi_select(&mut self, number: usize, old: u32) {
        let c = &mut self.exi.channels[number];
        (c.command, c.position) = (0, 0);
        let selected = c.status & status::CHIP_SELECT;
        let Some(Some(card)) = self.exi.cards.get_mut(number) else {
            return;
        };
        let first = 1 << 7;
        if old == first && card.release() {
            let busy = self.hw.model.hz() / CARD_WRITES;
            self.schedule([Event::CardA, Event::CardB][number], busy);
        }
        if selected == first {
            if let Some(Some(card)) = self.exi.cards.get_mut(number) {
                card.select();
            }
        }
    }

    pub fn card_done(&mut self, number: usize) {
        self.exi.channels[number].status |= status::CHIP_CALLS;
        self.look_for_interrupts();
    }

    fn exi_transfer(&mut self, number: usize, control: u32) {
        let c = self.exi.channels[number];
        let write = control >> 2 & 3 == 1;
        let chip = c.status >> 7 & 7;
        if control & 2 != 0 {
            let bytes = c.length as usize;
            let mut data = vec![0; bytes];
            if write {
                if let Some(block) = self.ram_block(c.address, bytes) {
                    data.copy_from_slice(block);
                }
            }
            for byte in &mut data {
                *byte = self.exi_byte(number, chip, *byte);
            }
            if !write {
                if let Some(block) = self.ram_block(c.address, bytes) {
                    block.copy_from_slice(&data);
                }
            }
            return;
        }
        let mut data = 0;
        for i in 0..(control >> 4 & 3) + 1 {
            let shift = 24 - 8 * i;
            let out = if control >> 2 & 3 == 0 {
                0
            } else {
                (c.data >> shift) as u8
            };
            data |= u32::from(self.exi_byte(number, chip, out)) << shift;
        }
        if !write {
            self.exi.channels[number].data = data;
        }
    }

    /// One byte each way.
    fn exi_byte(&mut self, number: usize, chip: u32, value: u8) -> u8 {
        if chip == 1 {
            return match self.exi.cards.get_mut(number) {
                Some(Some(card)) => card.exchange(value),
                _ => 0,
            };
        }
        if number != 0 || chip != 2 {
            return 0;
        }
        let c = &mut self.exi.channels[0];
        if c.position < 4 {
            c.command = c.command << 8 | u32::from(value);
            c.position += 1;
            return 0;
        }
        let position = c.position - 4;
        c.position += 1;
        let at = (c.command & 0x7FFF_FFFF) >> 6;
        let setting = at.checked_sub(SETTINGS).map(|at| (at + position) as usize);
        if c.command >> 31 != 0 {
            if at == TEXT {
                let letter = if value == b'\r' { '\n' } else { value as char };
                self.exi.text.push(letter);
            } else if let Some(byte) = setting.and_then(|at| self.exi.settings.get_mut(at)) {
                *byte = value;
            }
            return 0;
        }
        if at == CLOCK {
            return self.clock_seconds().to_be_bytes()[(position & 3) as usize];
        }
        if (JAPANESE..SETTINGS).contains(&at) {
            let (from, data) = if at < LETTERS {
                (JAPANESE, JAPANESE_DATA)
            } else {
                (LETTERS, LETTERS_DATA)
            };
            let at = (at - from + position) as usize;
            return data.get(at).copied().unwrap_or(0);
        }
        setting
            .and_then(|at| self.exi.settings.get(at).copied())
            .unwrap_or(0)
    }
}
