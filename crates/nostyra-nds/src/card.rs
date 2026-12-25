//! The slot for game cards: the bus for the game's data, and the serial one for its saves.

use nostyra_core_kit::state_fields;

use crate::backup::Backup;
use crate::console::{Console, ARM7, ARM9};
use crate::dma::Start;
use crate::interrupts::line;

const NEVER: u64 = u64::MAX;
/// Bits of ROMCTRL.
const READY: u32 = 1 << 23;
const RUNS: u32 = 1 << 31;
/// Bits of AUXSPICNT.
const HOLDS: u16 = 0x40;
const SERIAL: u16 = 0x2000;
const INTERRUPT: u16 = 0x4000;
const ENABLED: u16 = 0x8000;
/// EXMEMCNT: the slot belongs to the ARM7.
const OWNED_BY_ARM7: u16 = 1 << 11;
/// Cards answer reads of their protected beginning with this part instead.
const FIRST_FREE: u32 = 0x8000;

/// What the card sends.
const SENDS_NOTHING: u8 = 0;
const SENDS_DATA: u8 = 1;
const SENDS_NUMBER: u8 = 2;

pub struct Card {
    pub backup: Backup,
    /// The chip's number, which games compare with the one from the start.
    pub number: u32,
    /// A number for the game, made from its header.
    pub game: u64,
    pub bus: Bus,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Bus {
    /// AUXSPICNT.
    serial_control: u16,
    serial_data: u8,
    /// ROMCTRL without the two bits that show the state.
    control: u32,
    command: [u8; 8],
    sends: u8,
    /// Where the next word of the data is.
    address: u32,
    /// Bytes still to come.
    left: u32,
    /// When the next word is there.
    ready_at: u64,
    word: u32,
    /// When the whole block will have arrived. From then on no word has to be waited for.
    pub due: u64,
}

state_fields!(Bus: serial_control, serial_data, control, command, sends, address, left,
    ready_at, word, due);

impl Bus {
    /// Cycles between two words.
    fn pace(&self) -> u64 {
        2 * 4 * if self.control >> 27 & 1 != 0 { 8 } else { 5 }
    }

    fn is_ready(&self, now: u64) -> bool {
        self.due == NEVER || self.ready_at <= now
    }

    /// Brings values of a damaged state back into reach.
    pub fn repair(&mut self, latest: u64) {
        self.left = self.left.min(0x4000) & !3;
        self.ready_at = self.ready_at.min(latest + (1 << 20));
        if self.due != NEVER {
            self.due = self.due.min(latest + (1 << 20));
        }
    }
}

impl Card {
    pub fn new(rom: &[u8]) -> Self {
        // A maker, and the size in MiB less one. The header has it as a power of two of
        // 128 KiB, so files without the unused end give the same.
        let size = match rom.get(0x14) {
            Some(&capacity @ 3..=11) => (1u32 << (capacity - 3)) - 1,
            // 512 MiB count down from the end.
            Some(12..) => 0xFE,
            _ => 0,
        };
        let header = rom.iter().take(0x160);
        Self {
            backup: Backup::new(rom.get(0xC..0x10).unwrap_or(&[])),
            number: 0xC2 | size << 8,
            // FNV-1a.
            game: header.fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
            }),
            bus: Bus {
                serial_control: 0,
                serial_data: 0,
                control: 1 << 29,
                command: [0; 8],
                sends: SENDS_NOTHING,
                address: 0,
                left: 0,
                ready_at: 0,
                word: 0,
                due: NEVER,
            },
        }
    }
}

impl Console {
    pub(crate) fn owns_card(&self, side: usize) -> bool {
        (self.kept.external_memory[ARM9] & OWNED_BY_ARM7 != 0) == (side == ARM7)
    }

    /// Registers from 0x040001A0 to 0x040001AF.
    pub(crate) fn read_card(&self, side: usize, offset: u32, now: u64) -> u32 {
        if !self.owns_card(side) {
            return 0;
        }
        let bus = &self.card.bus;
        match offset {
            0x1A0 => u32::from(bus.serial_control) | u32::from(bus.serial_data) << 16,
            0x1A4 => {
                let ready = bus.left != 0 && bus.is_ready(now);
                let runs = bus.left != 0;
                bus.control | if ready { READY } else { 0 } | if runs { RUNS } else { 0 }
            }
            _ => 0,
        }
    }

    pub(crate) fn write_card(&mut self, side: usize, offset: u32, value: u32, mask: u32, now: u64) {
        if !self.owns_card(side) {
            return;
        }
        let bus = &mut self.card.bus;
        match offset {
            0x1A0 => {
                let control = bus.serial_control & !(mask as u16) | value as u16 & mask as u16;
                bus.serial_control = control & 0xE043;
                if control & (SERIAL | ENABLED) != SERIAL | ENABLED {
                    // Without the slot, nothing holds the chip.
                    self.card.backup.deselect();
                }
                if mask >> 16 & 0xFF != 0 {
                    self.send_serial(side, (value >> 16) as u8);
                }
            }
            0x1A4 => {
                let control = bus.control & !mask | value & mask;
                // The card's reset cannot be taken back.
                bus.control = control & !(READY | RUNS | 1 << 15) | bus.control & 1 << 29;
                if value & mask & RUNS != 0 && bus.left == 0 {
                    self.start_transfer(side, now);
                }
            }
            0x1A8 | 0x1AC => {
                let first = (offset - 0x1A8) as usize;
                for i in 0..4 {
                    if mask >> (8 * i) & 0xFF != 0 {
                        bus.command[first + i] = (value >> (8 * i)) as u8;
                    }
                }
            }
            _ => {}
        }
    }

    fn send_serial(&mut self, side: usize, value: u8) {
        let control = self.card.bus.serial_control;
        if control & (SERIAL | ENABLED) != SERIAL | ENABLED {
            return;
        }
        let sender = self.cores[side].pc;
        self.card.bus.serial_data = self.card.backup.exchange(value, sender);
        if control & HOLDS == 0 {
            self.card.backup.deselect();
        }
    }

    fn start_transfer(&mut self, side: usize, now: u64) {
        let bus = &mut self.card.bus;
        let command = bus.command;
        let size = match bus.control >> 24 & 7 {
            0 => 0,
            7 => 4,
            n => 0x100 << n,
        };
        bus.address = u32::from_be_bytes([command[1], command[2], command[3], command[4]]);
        bus.sends = match command[0] {
            0xB7 => SENDS_DATA,
            0xB8 | 0x90 => SENDS_NUMBER,
            _ => SENDS_NOTHING,
        };
        if bus.sends == SENDS_DATA && bus.address < FIRST_FREE {
            bus.address = FIRST_FREE + (bus.address & 0x1FF);
        }
        bus.left = size;
        if size == 0 {
            self.transfer_ends(side);
            return;
        }
        // The command itself has eight bytes.
        let gap = u64::from(bus.control & 0x1FFF) * bus.pace() / 4;
        bus.ready_at = now + gap + 3 * bus.pace();
        bus.due = bus.ready_at + u64::from(size / 4 - 1) * bus.pace();
        let due = bus.due;
        self.expect(side, due);
    }

    fn transfer_ends(&mut self, side: usize) {
        self.card.bus.due = NEVER;
        if self.card.bus.serial_control & INTERRUPT != 0 {
            self.request(side, line::CARD);
        }
    }

    /// The register 0x04100010: takes the word that is there.
    pub(crate) fn take_card_word(&mut self, side: usize, now: u64) -> u32 {
        if !self.owns_card(side) {
            return 0;
        }
        let bus = &mut self.card.bus;
        if bus.left == 0 || !bus.is_ready(now) {
            return bus.word;
        }
        let number = self.card.number;
        bus.word = match bus.sends {
            SENDS_DATA => {
                // Cards stay within 4 KiB.
                let at = bus.address as usize;
                bus.address = bus.address & !0xFFF | bus.address.wrapping_add(4) & 0xFFF;
                let bytes = self.rom.get(at..).and_then(|rest| rest.first_chunk::<4>());
                bytes.map_or(u32::MAX, |&bytes| u32::from_le_bytes(bytes))
            }
            SENDS_NUMBER => number,
            _ => u32::MAX,
        };
        let word = bus.word;
        bus.left -= 4;
        bus.ready_at = (bus.ready_at + bus.pace()).max(now);
        if bus.left == 0 {
            self.transfer_ends(side);
        }
        word
    }

    pub(crate) fn has_card_block(&self) -> bool {
        self.card.bus.left != 0 && self.card.bus.due == NEVER
    }

    /// The whole block has arrived. If a DMA channel waits for it, it gets it now; if the
    /// program fetches it word by word nothing happens.
    pub(crate) fn card_event(&mut self, now: u64) {
        self.card.bus.due = NEVER;
        let side = if self.owns_card(ARM9) { ARM9 } else { ARM7 };
        while self.card.bus.left != 0 {
            let before = self.card.bus.left;
            self.trigger_dma(side, Start::Card, now);
            if self.card.bus.left == before {
                break;
            }
        }
    }
}
