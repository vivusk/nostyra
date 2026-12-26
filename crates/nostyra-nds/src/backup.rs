//! The memory for saved games on the game card: EEPROM, FRAM or flash, on a serial bus.
//!
//! Nothing in a game file says which chip its card had. How a game sends addresses tells how
//! long they are (see `backup_width`), and the rest follows from the commands and places it
//! uses. Until a game has written something, the memory counts as the largest there is: so
//! a save file of any size can be loaded, and stays as it is if nothing changes.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::backup_width::Beginning;

/// Larger chips (flash of 8 MiB, in one or two games) are not there: nothing is written to them,
/// see [`Backup::is_too_large`].
pub const MOST: usize = 1 << 20;

/// Programs may look for the end of a chip with some bytes behind it. Whoever reads as many as
/// this there keeps something in them.
const BLOCK: usize = 16;

/// Commands.
pub const WRITE_STATUS: u8 = 1;
pub const PROGRAM: u8 = 2;
pub const READ: u8 = 3;
const DISABLE_WRITES: u8 = 4;
pub const READ_STATUS: u8 = 5;
pub const ENABLE_WRITES: u8 = 6;
/// Writes a page of flash, or the upper half of the smallest EEPROM.
pub const WRITE_PAGE: u8 = 0x0A;
pub const READ_FAST: u8 = 0x0B;
pub const ERASE_SECTOR: u8 = 0xD8;
pub const ERASE_PAGE: u8 = 0xDB;

const WRITES_ENABLED: u8 = 2;

/// What a write tells about the chips with addresses of two bytes: they have pages of 32
/// bytes (8 KiB), 128 bytes (64 KiB) or none at all (FRAM). Writes stay in their page.
const PAGES_OF_128: u8 = 1;
const NO_PAGES: u8 = 2;

/// For whom a byte is on cards with an infrared port, which share the bus.
const FOR_NOBODY: u8 = 0;
const FOR_MEMORY: u8 = 1;
const FOR_INFRARED: u8 = 2;
/// The command of the infrared port that asks for its version, and the answer.
const VERSION: u8 = 8;
const VERSION_IS: u8 = 0xAA;

#[derive(Clone, PartialEq, Debug)]
pub struct Backup {
    data: Box<[u8]>,
    /// Bytes in an address: 1, 2 or 3, 0 while unknown.
    width: u8,
    /// The end of the places that the game has used.
    reach: u32,
    pages: u8,
    /// It has got commands that only flash knows.
    is_flash: bool,
    /// The game has changed something.
    is_written: bool,
    status: u8,
    pub command: u8,
    /// Bytes since the chip was selected, the command included.
    pub received: u32,
    address: u32,
    /// Where the block of data begins.
    first: u32,
    /// The command as it came while the length of addresses is unknown.
    beginning: Beginning,
    /// Not in the state: it belongs to the game.
    has_infrared: bool,
    talks_to: u8,
    /// The command for the infrared port.
    infrared: u8,
    /// A write was ignored because the chip is too large. Not in the state.
    has_refused: bool,
    /// The user knows about that.
    is_known: bool,
}

state_fields!(Backup: width, reach, pages, is_flash, is_written, status, command, received, address,
    first, beginning, talks_to, infrared);

impl Backup {
    /// `code` is the game code.
    pub fn new(code: &[u8]) -> Self {
        Self {
            data: vec![0xFF; MOST].into_boxed_slice(),
            width: 0,
            reach: 0,
            pages: 0,
            is_flash: false,
            is_written: false,
            status: 0,
            command: 0,
            received: 0,
            address: 0,
            first: 0,
            beginning: Beginning::default(),
            has_infrared: code.starts_with(b"I"),
            talks_to: FOR_NOBODY,
            infrared: 0,
            has_refused: false,
            is_known: false,
        }
    }

    /// The console starts again. The memory stays.
    pub fn reset(&mut self) {
        (self.status, self.command, self.received) = (0, 0, 0);
        self.beginning.close();
        self.talks_to = FOR_NOBODY;
    }

    /// The size of the chip, as far as it is known.
    fn chip_size(&self) -> usize {
        const KIB: usize = 1 << 10;
        let reach = self.reach as usize;
        match self.width {
            0 => MOST,
            1 => 512,
            2 => match self.pages {
                _ if reach > 32 * KIB => 64 * KIB,
                NO_PAGES => 32 * KIB,
                PAGES_OF_128 => 64 * KIB,
                // There are none with 16 KiB.
                _ if reach > 8 * KIB => 32 * KIB,
                _ => 8 * KIB,
            },
            // Only one EEPROM has such addresses. It is written like the others.
            _ if self.is_written && !self.is_flash && reach <= 128 * KIB => 128 * KIB,
            _ => reach.next_power_of_two().clamp(256 * KIB, MOST),
        }
    }

    /// The game has used a place that the largest chip we know does not have. What it writes from
    /// now on is ignored, as a part of it would end up on top of another one: so a save file
    /// from elsewhere stays as it is.
    fn is_too_large(&self) -> bool {
        self.width == 3 && self.reach as usize > MOST
    }

    /// Whether the game has tried to write to a chip that is too large. Says so once.
    pub fn refuses_now(&mut self) -> bool {
        self.has_refused && !std::mem::replace(&mut self.is_known, true)
    }

    /// Something is about to be written.
    fn may_write(&mut self) -> bool {
        let may = self.status & WRITES_ENABLED != 0;
        self.has_refused |= may && self.is_too_large();
        may && !self.is_too_large()
    }

    /// Never less than what holds something: the file may be the only copy.
    pub fn len(&self) -> usize {
        if !self.is_written {
            return MOST;
        }
        let used = self.used().next_power_of_two();
        self.chip_size().max(used)
    }

    /// Without the untouched rest.
    pub fn used(&self) -> usize {
        // The file may have been put in from outside, so this has to look.
        let (blocks, _) = self.data.as_chunks::<64>();
        let last = blocks.iter().rposition(|block| *block != [0xFF; 64]);
        last.map_or(0, |last| 64 * (last + 1))
    }

    pub fn memory(&mut self) -> &mut [u8] {
        let size = self.len();
        &mut self.data[..size]
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, saved: usize) {
        codec.battery_ram(&mut self.data, saved);
        StateItem::sync(self, codec);
        if codec.is_loading() {
            self.width = self.width.min(3);
            self.reach = self.reach.min(1 << 24);
            self.beginning.repair();
        }
    }

    /// The chip is not selected any more: a write begins or a command takes effect.
    pub fn deselect(&mut self) {
        self.talks_to = FOR_NOBODY;
        if self.received == 0 {
            return;
        }
        if self.beginning.is_open() {
            let known = Some(self.width).filter(|&width| width != 0);
            let by_size = || self.beginning.width_of_whole(self.command, self.received);
            let width = known.or_else(by_size);
            // A read has been answered already, but a write has to go somewhere.
            let is_read = matches!(self.command, READ | READ_FAST);
            let likely = || self.beginning.guess(self.command, self.used());
            if let Some(width) = width.or_else(|| (!is_read).then(likely)) {
                self.settle(width);
            }
        }
        let writes = matches!(
            self.command,
            WRITE_STATUS | PROGRAM | WRITE_PAGE | ERASE_PAGE | ERASE_SECTOR
        );
        if writes {
            self.status &= !WRITES_ENABLED;
        }
        self.beginning.close();
        self.received = 0;
    }

    /// One byte goes out, one comes back. `sender` is where the program is.
    pub fn exchange(&mut self, value: u8, sender: u32) -> u8 {
        if self.has_infrared && self.talks_to != FOR_MEMORY {
            return self.exchange_infrared(value);
        }
        let at = self.received;
        self.received = at.saturating_add(1);
        if at == 0 {
            self.command = value;
            self.address = 0;
            match value {
                ENABLE_WRITES => self.status |= WRITES_ENABLED,
                DISABLE_WRITES => self.status &= !WRITES_ENABLED,
                READ | PROGRAM | READ_FAST | WRITE_PAGE | ERASE_PAGE | ERASE_SECTOR => {
                    self.beginning.open(sender);
                }
                _ => {}
            }
            return 0xFF;
        }
        match self.command {
            READ_STATUS => {
                // The smallest chips show the unused bits set.
                return self.status | if self.width == 1 { 0xF0 } else { 0 };
            }
            WRITE_STATUS => {
                if at == 1 && self.status & WRITES_ENABLED != 0 {
                    self.status = self.status & 3 | value & 0x8C;
                }
                return 0xFF;
            }
            READ | PROGRAM | READ_FAST | WRITE_PAGE | ERASE_PAGE | ERASE_SECTOR => {}
            _ => return 0xFF,
        }
        if self.beginning.is_open() {
            return self.exchange_beginning(at, value, sender);
        }
        self.take(at, value)
    }

    /// The first byte tells whether the others go to the memory or to the infrared port,
    /// which hears nobody.
    fn exchange_infrared(&mut self, value: u8) -> u8 {
        if self.talks_to == FOR_NOBODY {
            self.talks_to = if value == 0 { FOR_MEMORY } else { FOR_INFRARED };
            self.infrared = value;
            return 0xFF;
        }
        match self.infrared {
            VERSION => VERSION_IS,
            _ => 0,
        }
    }

    /// While the program still sends the address, it can be seen how long that is.
    fn exchange_beginning(&mut self, at: u32, value: u8, sender: u32) -> u8 {
        self.beginning.push(value, sender);
        // Once something has been written, the chip is known for good.
        let seen = self.beginning.width_of_senders();
        let known = Some(self.width).filter(|&width| width != 0);
        let width = if self.is_written {
            known.or(seen)
        } else {
            seen.or(known.filter(|_| self.beginning.is_long()))
        };
        if let Some(width) = width {
            return self.settle(width);
        }
        if !matches!(self.command, READ | READ_FAST) {
            if self.beginning.is_full() {
                // Longer than a page: only chips without pages allow that.
                return self.settle(2);
            }
            return 0xFF;
        }
        // Whoever still sends the address does not look at the answer: so it can be the
        // right one for whoever does not.
        let width = match known {
            Some(width) => width,
            None if at < 4 => at as u8 - 1,
            None if at == 4 => {
                let width = self.beginning.guess(self.command, self.used());
                self.beginning.remember_guess(width)
            }
            None => self.beginning.guessed(),
        };
        // A fast read has a byte without meaning after a long address, and means the upper
        // half with a short one.
        let is_fast = self.command == READ_FAST;
        let skipped = u32::from(width) + u32::from(is_fast && width == 3) + 1;
        let first = self.beginning.address(width) | u32::from(is_fast && width == 1) << 8;
        match at.checked_sub(skipped) {
            Some(ahead) if width != 0 => {
                let at = first.saturating_add(ahead) as usize;
                self.data.get(at).copied().unwrap_or(0xFF)
            }
            _ => 0xFF,
        }
    }

    /// The length of addresses is known now: what has come so far takes effect. Gives the
    /// answer to the last byte.
    fn settle(&mut self, width: u8) -> u8 {
        if width != self.width {
            (self.width, self.reach, self.pages) = (width, 0, 0);
        }
        let mut answer = 0xFF;
        let beginning = std::mem::take(&mut self.beginning);
        for (at, value) in (1..).zip(beginning.sent()) {
            answer = self.take(at, value);
        }
        answer
    }

    /// A byte behind the command, with addresses of a known length.
    fn take(&mut self, at: u32, value: u8) -> u8 {
        let width = u32::from(self.width);
        if at <= width {
            self.address = self.address << 8 | u32::from(value);
            if at == width {
                self.begin();
            }
            return 0xFF;
        }
        // A fast read has a byte without meaning after the address.
        if self.command == READ_FAST && width == 3 && at == width + 1 {
            return 0xFF;
        }
        self.pass(value)
    }

    /// The address is complete.
    fn begin(&mut self) {
        let has_upper_half = self.width == 1;
        if has_upper_half && matches!(self.command, READ_FAST | WRITE_PAGE) {
            self.address |= 0x100;
        }
        self.first = self.address;
        if self.width != 3 {
            return;
        }
        self.is_flash |= !matches!(self.command, READ | PROGRAM);
        let size = match self.command {
            ERASE_PAGE => 0x100,
            ERASE_SECTOR => 0x1_0000,
            _ => return,
        };
        if self.status & WRITES_ENABLED != 0 {
            self.touch();
        }
        if self.may_write() {
            self.is_written = true;
            let first = self.address as usize & (self.chip_size() - 1) & !(size - 1);
            self.data[first..first + size].fill(0xFF);
        }
    }

    /// The game uses this place: so the chip has it.
    fn touch(&mut self) {
        let is_read = matches!(self.command, READ | READ_FAST);
        let behind = (self.address as usize).checked_sub(MOST.max(self.first as usize));
        if is_read && behind.is_some_and(|behind| behind + 1 < BLOCK) {
            return;
        }
        self.reach = self.reach.max(self.address.saturating_add(1));
    }

    /// A byte of the data itself.
    fn pass(&mut self, value: u8) -> u8 {
        self.touch();
        let reads = matches!(self.command, READ | READ_FAST);
        if !reads {
            if !self.may_write() {
                return 0xFF;
            }
            self.is_written = true;
            self.learn_pages();
        }
        let at = self.address as usize & (self.chip_size() - 1);
        if reads {
            let is_there = self.address as usize & 0xFF_FFFF < MOST;
            self.address = self.address.wrapping_add(1) & 0xFF_FFFF;
            return if is_there { self.data[at] } else { 0xFF };
        }
        // Flash can only clear bits, unless it writes the whole page anew.
        self.data[at] = if self.is_flash && self.command == PROGRAM {
            self.data[at] & value
        } else {
            value
        };
        let page = match self.width {
            1 => 0x10,
            // No game means to come out at the other end of a page.
            2 => 0x1_0000,
            _ => 0x100,
        };
        let next = self.address.wrapping_add(1) & (page - 1);
        self.address = self.address & !(page - 1) | next;
        0xFF
    }

    /// A write that goes on behind a page shows that the chip has larger ones.
    fn learn_pages(&mut self) {
        if self.width != 2 || self.address <= self.first {
            return;
        }
        if self.address.is_multiple_of(128) {
            self.pages = NO_PAGES;
        } else if self.address.is_multiple_of(32) {
            self.pages = self.pages.max(PAGES_OF_128);
        }
    }
}
