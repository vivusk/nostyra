//! The cartridge's memory for saved games: SRAM, flash or EEPROM.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::cartridge::MAX_BACKUP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sram,
    Flash64,
    Flash128,
    /// 512 bytes or 8 KiB: only the length of the program's commands tells which.
    Eeprom,
}

const SMALL_EEPROM: usize = 512;
const LARGE_EEPROM: usize = 8192;
const BANK: usize = 0x1_0000;
const SECTOR: usize = 0x1000;

/// Maker and device numbers: Panasonic with 64 KiB, Sanyo with 128 KiB.
const FLASH_64_ID: [u8; 2] = [0x32, 0x1B];
const FLASH_128_ID: [u8; 2] = [0x62, 0x13];

/// What the next write to flash means.
const READY: u8 = 0;
const FIRST_KEY: u8 = 1;
const SECOND_KEY: u8 = 2;
const WRITE_BYTE: u8 = 3;
const CHOOSE_BANK: u8 = 4;

/// Bits of a command to an EEPROM: two for its kind, an address, the data, and a stop bit.
const DATA_BITS: u32 = 64;
/// Clocks an EEPROM needs to write a block: about 6.5 ms.
const WRITE_TIME: u64 = 108_368;

#[derive(Default)]
struct Flash {
    step: u8,
    shows_id: bool,
    erases: bool,
    bank: u8,
}

state_fields!(Flash: step, shows_id, erases, bank);

#[derive(Default)]
struct Eeprom {
    /// 6 or 14 address bits; 0 while unknown.
    address_bits: u8,
    /// Bits received so far.
    received: u8,
    command: u8,
    address: u16,
    data: u64,
    /// Bits still to send: four empty ones, then the data.
    sending: u8,
    /// It is busy writing until then.
    ready_at: u64,
}

state_fields!(Eeprom: address_bits, received, command, address, data, sending, ready_at);

pub struct Backup {
    pub kind: Kind,
    /// Of the largest size, so that it never moves.
    data: Box<[u8]>,
    flash: Flash,
    eeprom: Eeprom,
}

impl Backup {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            data: vec![0xFF; MAX_BACKUP].into_boxed_slice(),
            flash: Flash::default(),
            eeprom: Eeprom::default(),
        }
    }

    /// The memory stays, and what is known about its size.
    pub fn reset(&mut self) {
        self.flash = Flash::default();
        self.eeprom = Eeprom {
            address_bits: self.eeprom.address_bits,
            ..Eeprom::default()
        };
    }

    pub fn size(&self) -> usize {
        match self.kind {
            Kind::Sram => 0x8000,
            Kind::Flash64 => BANK,
            Kind::Flash128 => 2 * BANK,
            Kind::Eeprom if self.eeprom.address_bits == 6 => SMALL_EEPROM,
            Kind::Eeprom => LARGE_EEPROM,
        }
    }

    pub fn memory(&mut self) -> &mut [u8] {
        let size = self.size();
        &mut self.data[..size]
    }

    // The eight-bit bus of SRAM and flash.

    pub fn read(&self, address: u32) -> u8 {
        let offset = address as usize & 0xFFFF;
        match self.kind {
            Kind::Sram => self.data[offset & 0x7FFF],
            Kind::Flash64 | Kind::Flash128 => {
                if self.flash.shows_id && offset < 2 {
                    let id = if self.kind == Kind::Flash64 {
                        FLASH_64_ID
                    } else {
                        FLASH_128_ID
                    };
                    id[offset]
                } else {
                    self.data[self.bank() + offset]
                }
            }
            Kind::Eeprom => 0xFF,
        }
    }

    fn bank(&self) -> usize {
        if self.kind == Kind::Flash128 {
            usize::from(self.flash.bank & 1) * BANK
        } else {
            0
        }
    }

    pub fn write(&mut self, address: u32, value: u8) {
        let offset = address as usize & 0xFFFF;
        match self.kind {
            Kind::Sram => self.data[offset & 0x7FFF] = value,
            Kind::Flash64 | Kind::Flash128 => self.command_flash(offset, value),
            _ => {}
        }
    }

    fn command_flash(&mut self, offset: usize, value: u8) {
        let bank = self.bank();
        let flash = &mut self.flash;
        match (std::mem::take(&mut flash.step), offset, value) {
            // Flash can only clear bits; erasing sets them.
            (WRITE_BYTE, ..) => self.data[bank + offset] &= value,
            (CHOOSE_BANK, 0, _) => flash.bank = value & 1,
            (READY, 0x5555, 0xAA) => flash.step = FIRST_KEY,
            (READY, _, 0xF0) => flash.shows_id = false,
            (FIRST_KEY, 0x2AAA, 0x55) => flash.step = SECOND_KEY,
            (SECOND_KEY, sector, 0x30) if flash.erases => {
                flash.erases = false;
                let start = bank + (sector & !(SECTOR - 1));
                self.data[start..start + SECTOR].fill(0xFF);
            }
            (SECOND_KEY, 0x5555, command) => {
                let erases = std::mem::take(&mut flash.erases);
                match command {
                    0x10 if erases => {
                        let size = self.size();
                        self.data[..size].fill(0xFF);
                    }
                    0x80 => flash.erases = true,
                    0x90 => flash.shows_id = true,
                    0xF0 => flash.shows_id = false,
                    0xA0 => flash.step = WRITE_BYTE,
                    0xB0 if self.kind == Kind::Flash128 => flash.step = CHOOSE_BANK,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // EEPROM: one bit at a time.

    /// Large cartridges leave it only the last 256 bytes of the region.
    pub fn is_eeprom_at(&self, address: u32, rom_size: u32) -> bool {
        self.kind == Kind::Eeprom
            && address >> 24 == 0xD
            && (rom_size <= 0x100_0000 || address & 0xFF_FF00 == 0xFF_FF00)
    }

    /// A DMA is about to write this many bits: a whole command.
    pub fn expect_bits(&mut self, count: u32) {
        if self.kind == Kind::Eeprom && self.eeprom.address_bits == 0 {
            self.eeprom.address_bits = match count {
                9 | 73 => 6,
                17 | 81 => 14,
                _ => return,
            };
        }
    }

    /// An EEPROM that is ready shows a one.
    pub fn read_bit(&mut self, clock: u64) -> u16 {
        let eeprom = &mut self.eeprom;
        if eeprom.sending == 0 {
            return u16::from(clock >= eeprom.ready_at);
        }
        eeprom.sending -= 1;
        let left = u32::from(eeprom.sending);
        if left >= DATA_BITS {
            0
        } else {
            (eeprom.data >> left & 1) as u16
        }
    }

    pub fn write_bit(&mut self, bit: bool, clock: u64) {
        let bits = match self.eeprom.address_bits {
            6 => 6,
            _ => 14,
        };
        let eeprom = &mut self.eeprom;
        let bit = u8::from(bit);
        // Every command starts with a one.
        if eeprom.received == 0 && bit == 0 {
            return;
        }
        let place = u32::from(eeprom.received);
        eeprom.received += 1;
        eeprom.sending = 0;
        let reads = eeprom.command == 3;
        if place < 2 {
            eeprom.command = eeprom.command << 1 & 2 | bit;
            eeprom.address = 0;
        } else if place < 2 + bits {
            eeprom.address = eeprom.address << 1 | u16::from(bit);
        } else if !reads && place < 2 + bits + DATA_BITS {
            eeprom.data = eeprom.data << 1 | u64::from(bit);
        } else {
            self.run_command(reads, clock);
        }
    }

    fn run_command(&mut self, reads: bool, clock: u64) {
        // The large one has 1024 blocks and ignores the upper address bits.
        let blocks = self.size() / 8;
        let start = usize::from(self.eeprom.address) % blocks * 8;
        let block = &mut self.data[start..start + 8];
        // The first bit is the upper one of the first byte, in mGBA's files, too.
        if reads {
            self.eeprom.data = block
                .iter()
                .fold(0, |data, &byte| data << 8 | u64::from(byte));
            self.eeprom.sending = 4 + DATA_BITS as u8;
        } else {
            block.copy_from_slice(&self.eeprom.data.to_be_bytes());
            self.eeprom.ready_at = clock + WRITE_TIME;
        }
        self.eeprom.received = 0;
        self.eeprom.command = 0;
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, saved: usize, clock: u64) {
        codec.battery_ram(&mut self.data, saved);
        self.flash.sync(codec);
        let known = self.eeprom.address_bits;
        self.eeprom.sync(codec);
        if codec.is_loading() {
            let eeprom = &mut self.eeprom;
            // The cartridge does not change, even if the state is older than what is known.
            // And frontends rely on states that never get larger.
            if known != 0 || !matches!(eeprom.address_bits, 6 | 14) {
                eeprom.address_bits = known;
            }
            eeprom.received = eeprom.received.min(2 + 14 + DATA_BITS as u8);
            eeprom.sending = eeprom.sending.min(4 + DATA_BITS as u8);
            eeprom.ready_at = eeprom.ready_at.min(clock.saturating_add(WRITE_TIME));
        }
    }
}
