//! How long the addresses are that a game sends to the chip for its saves.
//!
//! Programs send the command and the address in one loop and fetch the data in another one,
//! or have a piece of program for each byte of the address: where in the program a byte
//! comes from shows where the address ends. If everything goes through one function, the
//! number of bytes tells something, because blocks of data have round sizes.

use nostyra_core_kit::state_fields;

use crate::backup::{ERASE_PAGE, ERASE_SECTOR, READ, READ_FAST, WRITE_PAGE};

/// The command, the longest address, and two bytes of data to compare with.
const SENDERS: usize = 6;
/// The longest address, the largest page, and one byte more: only that one shows that a block of
/// data goes on behind the page.
const ROOM: usize = 3 + 256 + 1;

/// What has come since the chip was selected.
#[derive(Clone, PartialEq, Debug)]
pub struct Beginning {
    is_open: bool,
    /// Where in the program the command and the bytes behind it come from.
    senders: [u32; SENDERS],
    /// The bytes behind the command.
    sent: [u8; ROOM],
    count: u16,
    guessed: u8,
}

state_fields!(Beginning: is_open, senders, sent, count, guessed);

impl Default for Beginning {
    fn default() -> Self {
        Self {
            is_open: false,
            senders: [0; SENDERS],
            sent: [0; ROOM],
            count: 0,
            guessed: 2,
        }
    }
}

/// These have different meanings on the smallest and on the largest chips, and none on others.
fn is_split(command: u8) -> bool {
    matches!(command, WRITE_PAGE | READ_FAST)
}

impl Beginning {
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn open(&mut self, sender: u32) {
        *self = Self::default();
        self.is_open = true;
        self.senders[0] = sender;
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn repair(&mut self) {
        self.count = self.count.min(ROOM as u16);
        self.guessed = self.guessed.clamp(1, 3);
    }

    pub fn push(&mut self, value: u8, sender: u32) {
        let at = usize::from(self.count);
        if let Some(known) = self.senders.get_mut(at + 1) {
            *known = sender;
        }
        if let Some(sent) = self.sent.get_mut(at) {
            *sent = value;
            self.count += 1;
        }
    }

    pub fn sent(&self) -> impl Iterator<Item = u8> + '_ {
        self.sent[..usize::from(self.count)].iter().copied()
    }

    pub fn is_full(&self) -> bool {
        usize::from(self.count) == ROOM
    }

    /// Every sender that tells something has been seen.
    pub fn is_long(&self) -> bool {
        usize::from(self.count) + 1 >= SENDERS
    }

    /// The first bytes as an address.
    pub fn address(&self, width: u8) -> u32 {
        let bytes = self.sent().take(width.into());
        bytes.fold(0, |address, byte| address << 8 | u32::from(byte))
    }

    /// The length of the address if the last byte that came shows it.
    pub fn width_of_senders(&self) -> Option<u8> {
        let last = usize::from(self.count);
        if !(2..SENDERS).contains(&last) {
            return None;
        }
        let from = &self.senders[..=last];
        // Where the first loop begins, with the command or with the address.
        let start = usize::from(from[0] != from[1]);
        let is_loop = start == 0 || from[1] == from[2];
        if is_loop {
            // It has just ended.
            let ends = from[last] != from[last - 1];
            let was_whole = from[start..last]
                .iter()
                .all(|&sender| sender == from[start]);
            return (ends && was_whole && last <= 4).then_some(last as u8 - 1);
        }
        // A piece of program for each byte: a loop has begun with the byte before.
        let begins = last >= 3 && from[last] == from[last - 1];
        begins.then_some(last as u8 - 2)
    }

    /// The length that leaves a block of data with a round size, now that all bytes are there.
    pub fn width_of_whole(&self, command: u8, received: u32) -> Option<u8> {
        if matches!(command, ERASE_PAGE | ERASE_SECTOR) {
            return (received == 4).then_some(3);
        }
        // Games look for a chip by reading one byte. A byte more may be a second one.
        if command == READ && matches!(received, 3..=4) {
            return Some(received as u8 - 2);
        }
        let is_split = is_split(command);
        (1..=3u8).find(|&width| {
            let skipped = u32::from(command == READ_FAST && width == 3);
            let size = received.saturating_sub(1 + u32::from(width) + skipped);
            size != 0 && size.is_multiple_of(8) && !(width == 2 && is_split)
        })
    }

    /// The most likely length if nothing shows it. `used` is how much of the memory a save file
    /// has filled.
    pub fn guess(&self, command: u8, used: usize) -> u8 {
        let is_erase = matches!(command, ERASE_PAGE | ERASE_SECTOR);
        // While data is fetched, programs send zeros.
        let is_address = command == READ && self.count > 2 && self.sent[2] != 0;
        if is_erase || is_split(command) || is_address || used > 0x1_0000 {
            3
        } else {
            2
        }
    }

    pub fn remember_guess(&mut self, width: u8) -> u8 {
        self.guessed = width;
        width
    }

    pub fn guessed(&self) -> u8 {
        self.guessed
    }
}
