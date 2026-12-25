//! The game file, and the state in which the console's own start-up leaves the machine.

use crate::bios;
use crate::console::{Console, ARM7, ARM9};
use crate::cpu::{IRQ, SUPERVISOR, SYSTEM};
use crate::firmware::SETTINGS_SIZE;
use crate::memory::{MAIN, MAIN_SIZE};

const HEADER_SIZE: usize = 0x170;
const NOT_A_GAME: &str = "This is not a Nintendo DS game.";
const ENCRYPTED: &str =
    "This Nintendo DS game file is encrypted. Nostyra can only play decrypted ones: dump the game \
again with a tool that decrypts it.";
/// The secure area: the beginning of the ARM9's program, which cartridges hold encrypted.
const SECURE_AREA: std::ops::Range<usize> = 0x4000..0x8000;
/// What decrypted files have in place of its name.
const DECRYPTED: [u8; 8] = [0xFF, 0xDE, 0xFF, 0xE7, 0xFF, 0xDE, 0xFF, 0xE7];
const TOO_SHORT: &str = "This Nintendo DS game file is damaged: a part of it is missing.";

/// A program in the file, and where it goes.
#[derive(Clone, Copy, Debug)]
pub struct Program {
    pub offset: usize,
    pub entry: u32,
    pub address: u32,
    pub size: usize,
}

pub struct Header {
    pub programs: [Program; 2],
}

impl Header {
    pub fn read(rom: &[u8]) -> Result<Self, String> {
        let word = |at: usize| {
            let bytes = rom.get(at..at + 4).and_then(|bytes| bytes.try_into().ok());
            bytes.map_or(0, u32::from_le_bytes)
        };
        let program = |at: usize| Program {
            offset: word(at) as usize,
            entry: word(at + 4),
            address: word(at + 8),
            size: word(at + 12) as usize,
        };
        let programs = [program(0x20), program(0x30)];
        if rom.len() < 0x200 || programs.iter().any(|program| program.size == 0) {
            return Err(NOT_A_GAME.into());
        }
        for program in programs {
            let end = program.offset.checked_add(program.size);
            if end.is_none_or(|end| end > rom.len()) {
                return Err(TOO_SHORT.into());
            }
        }
        if is_encrypted(rom, programs[ARM9].offset) {
            return Err(ENCRYPTED.into());
        }
        Ok(Self { programs })
    }
}

/// The header has a checksum of the secure area as it is on the cartridge.
fn is_encrypted(rom: &[u8], start: usize) -> bool {
    let Some(area) = rom.get(start..SECURE_AREA.end) else {
        return false;
    };
    SECURE_AREA.contains(&start)
        && !area.starts_with(&DECRYPTED)
        && rom[0x6C..0x6E] == checksum(0xFFFF, area).to_le_bytes()
}

/// CRC-16 as the console's files use it.
pub fn checksum(start: u16, bytes: &[u8]) -> u16 {
    bytes.iter().fold(start, |sum, &byte| {
        (0..8).fold(sum ^ u16::from(byte), |sum, _| {
            sum >> 1 ^ if sum & 1 != 0 { 0xA001 } else { 0 }
        })
    })
}

impl Console {
    /// What the console's own programs leave in main memory for the game.
    fn leave_notes(&mut self) {
        let number = self.card.number;
        let sums = [0x15E, 0x6C].map(|at| self.rom.get(at..at + 2));
        let [header, secure] =
            sums.map(|sum| sum.map_or(0, |sum| u16::from_le_bytes([sum[0], sum[1]])));
        for base in [0x3F_F800, 0x3F_FC00] {
            for at in [0, 4] {
                self.memory.set(MAIN + base + at, number.to_le_bytes());
            }
            for (at, sum) in [(8, header), (10, secure)] {
                self.memory.set(MAIN + base + at, sum.to_le_bytes());
            }
        }
        let halves = [
            // Checksum of the ARM7's BIOS, in both places.
            (0x3F_F850, 0x5835u16),
            (0x3F_FC10, 0x5835),
            // How the game was started: from its card.
            (0x3F_FC40, 1),
        ];
        for (place, value) in halves {
            self.memory.set(MAIN + place, value.to_le_bytes());
        }
        self.memory.set(MAIN + 0x3F_F880, 7u32.to_le_bytes());
        self.memory.set(MAIN + 0x3F_F884, 6u32.to_le_bytes());
        let settings = MAIN + 0x3F_FC80;
        self.memory.bytes[settings..settings + SETTINGS_SIZE]
            .copy_from_slice(&crate::firmware::settings());
    }

    pub(crate) fn start_up(&mut self, header: &Header) {
        bios::install(&mut self.memory);
        self.system.control = 0x5_2078;
        self.system.dtcm = 0x0300_000A;
        self.system.itcm = 0x20;
        self.memory.map.shared = 3;
        self.map_system(true);
        self.memory.map_all(&self.vram);

        let rom = std::mem::take(&mut self.rom);
        for (side, program) in header.programs.into_iter().enumerate() {
            let data = &rom[program.offset..program.offset + program.size];
            for (i, &byte) in data.iter().enumerate() {
                let address = program.address.wrapping_add(i as u32);
                if side == ARM9 {
                    self.store_any::<ARM9, 1>(address, [byte], 0);
                } else {
                    self.store_any::<ARM7, 1>(address, [byte], 0);
                }
            }
        }
        let place = MAIN + 0x27F_FE00 % MAIN_SIZE;
        let header_size = HEADER_SIZE.min(rom.len());
        self.memory.bytes[place..place + header_size].copy_from_slice(&rom[..header_size]);
        self.rom = rom;
        self.leave_notes();

        // Stack pointers of interrupts, BIOS and program.
        let stacks = [
            [0x0300_3F80, 0x0300_3FC0, 0x0300_2F7C],
            [0x0380_FF80, 0x0380_FFC0, 0x0380_FD80],
        ];
        for (side, core) in self.cores.iter_mut().enumerate() {
            for (mode, stack) in [IRQ, SUPERVISOR, SYSTEM].into_iter().zip(stacks[side]) {
                core.cpu.set_mode(mode);
                core.cpu.r[13] = stack;
            }
            // The start-up code of the console leaves this mode, without interrupts.
            core.cpu.set_cpsr(0xC0 | u32::from(SUPERVISOR));
            let entry = header.programs[side].entry;
            core.cpu.r[12] = entry;
            core.cpu.r[14] = entry;
            core.pc = entry & !3;
        }
        self.kept.post = [1; 2];
        // The firmware leaves both slots to the ARM7.
        self.kept.external_memory = [0xE880, 0];
        self.kept.power = 0x820F;
        self.kept.power7 = 1;
        self.sound.bias = 0x200;
        self.video.start();
        self.next_event = self.video.due;
    }
}
