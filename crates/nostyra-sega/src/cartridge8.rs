//! Memory of the 8-bit consoles: cartridge, its bank switching and RAM, and the work RAM.
//!
//! Everything lies in one block, which `pages` maps in pieces of 1 KiB.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::system::System;

const PAGE: usize = 0x400;
const BANK: usize = 0x4000;
/// The most battery RAM a cartridge has.
pub const MAX_BATTERY: usize = 0x8000;
const WORK: usize = 0x2000;
/// In `writable`: goes to [`Memory8::write_slow`].
const NOT_RAM: u32 = u32::MAX;

/// How a cartridge switches banks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mapper {
    /// Up to 48 KiB.
    None,
    /// Registers at FFFC to FFFF.
    Sega,
    /// Registers at 0000, 4000 and 8000.
    Codemasters,
    /// One register at A000.
    Korean,
    /// Four 8 KiB banks chosen at 0000 to 0003.
    Korean8K,
}

pub struct Memory8 {
    system: System,
    pub export: bool,
    mapper: Mapper,
    /// ROM, battery RAM, work RAM.
    block: Vec<u8>,
    battery: usize,
    work: usize,
    pages: [u32; 64],
    writable: [u32; 64],
    /// The mapper's registers.
    registers: [u8; 4],
}

state_fields!(Memory8: registers);

/// Counts `LD (address),A` in the program.
fn stores(rom: &[u8], address: u16) -> usize {
    let [low, high] = address.to_le_bytes();
    rom.windows(3).filter(|w| *w == [0x32, low, high]).count()
}

fn is_codemasters(rom: &[u8]) -> bool {
    let word = |at: usize| {
        rom.get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    // Their header has a checksum and its complement.
    match (word(0x7FE6), word(0x7FE8)) {
        (Some(sum), Some(rest)) => sum != 0 && sum.wrapping_add(rest) == 0,
        _ => false,
    }
}

fn mapper_of(system: System, rom: &[u8]) -> Mapper {
    if system != System::Sg1000 && is_codemasters(rom) {
        return Mapper::Codemasters;
    }
    if rom.len() <= 0xC000 {
        return Mapper::None;
    }
    if system == System::Sg1000 {
        return Mapper::Sega;
    }
    // Korean cartridges have no header to tell; look for what the program writes to.
    let sega = stores(rom, 0xFFFF) + stores(rom, 0xFFFE) + stores(rom, 0xFFFD);
    let korean = stores(rom, 0xA000);
    let small = (0..4).map(|at| stores(rom, at)).sum::<usize>();
    if korean > sega {
        Mapper::Korean
    } else if sega == 0 && small > 2 {
        Mapper::Korean8K
    } else {
        Mapper::Sega
    }
}

/// Length without the unused end.
pub fn used_part(ram: &[u8]) -> usize {
    ram.iter()
        .rposition(|&byte| byte != 0xFF)
        .map_or(0, |at| at + 1)
}

/// Whether the cartridge's header says that it was sold outside Japan. The start-up program
/// of export consoles refuses headers with another region than 4, while Japanese ones do not
/// look, so a header with an unused number (like 0) or none at all means Japan.
fn is_export(rom: &[u8]) -> bool {
    [0x1FF0, 0x3FF0, 0x7FF0].into_iter().any(|at| {
        rom.get(at..at + 16).is_some_and(|header| {
            header.starts_with(b"TMR SEGA") && matches!(header[15] >> 4, 4 | 6 | 7)
        })
    })
}

impl Memory8 {
    pub fn new(system: System, file: &[u8]) -> Self {
        // Copiers put 512 bytes in front.
        let rom = if file.len() % 0x4000 == 512 {
            &file[512..]
        } else {
            file
        };
        let mapper = mapper_of(system, rom);
        let size = rom.len().next_multiple_of(BANK).max(0xC000);
        let mut block = rom.to_vec();
        // Small ones repeat up to 32 KiB, which is all their connector tells apart.
        while block.len().is_power_of_two() && block.len() < 0x8000 {
            block.extend_from_within(..);
        }
        block.resize(size, 0xFF);
        let (battery, work) = (size, size + MAX_BATTERY);
        block.resize(work + WORK, 0);
        block[battery..work].fill(0xFF);
        let mut memory = Self {
            system,
            export: is_export(rom),
            mapper,
            block,
            battery,
            work,
            pages: [0; 64],
            writable: [NOT_RAM; 64],
            registers: [0; 4],
        };
        memory.reset();
        memory
    }

    pub fn reset(&mut self) {
        self.registers = match self.mapper {
            Mapper::Codemasters => [0, 1, 0, 0],
            Mapper::Korean8K => [0; 4],
            _ => [0, 0, 1, 2],
        };
        self.map();
    }

    /// Whether the game was made for the 50 pictures per second of a European television.
    /// Codemasters sold its Master System games only there; the other companies' cartridges
    /// do not tell.
    pub fn made_for_pal(&self) -> bool {
        self.system == System::Sms && self.mapper == Mapper::Codemasters
    }

    /// Battery RAM is part of the save file only if the cartridge can have some.
    pub fn has_battery(&self) -> bool {
        matches!(self.mapper, Mapper::Sega | Mapper::Codemasters)
    }

    pub fn battery_ram_size(&self) -> usize {
        if self.has_battery() {
            MAX_BATTERY
        } else {
            0
        }
    }

    pub fn system(&self) -> System {
        self.system
    }

    /// Once the game runs, only the part up to the last byte that is not FF: that is the
    /// `.srm` file Genesis Plus GX writes, too.
    pub fn battery_ram(&mut self, running: bool) -> &mut [u8] {
        let ram = &mut self.block[self.battery..self.work];
        let used = match (self.mapper, running) {
            (Mapper::Sega | Mapper::Codemasters, false) => MAX_BATTERY,
            (Mapper::Sega | Mapper::Codemasters, true) => used_part(ram),
            _ => 0,
        };
        &mut ram[..used]
    }

    pub fn work_ram(&mut self) -> &mut [u8] {
        let size = if self.system == System::Sg1000 {
            PAGE
        } else {
            WORK
        };
        &mut self.block[self.work..][..size]
    }

    fn banks(&self) -> usize {
        self.battery / BANK
    }

    /// Maps `size` bytes from `start` in the block to `address`.
    fn map_range(&mut self, address: usize, size: usize, start: usize, ram: bool) {
        for page in 0..size / PAGE {
            let at = (start + page * PAGE) as u32;
            self.pages[address / PAGE + page] = at;
            self.writable[address / PAGE + page] = if ram { at } else { NOT_RAM };
        }
    }

    fn map_bank(&mut self, address: usize, bank: u8) {
        let bank = usize::from(bank) % self.banks();
        self.map_range(address, BANK, bank * BANK, false);
    }

    fn map(&mut self) {
        let r = self.registers;
        match self.mapper {
            Mapper::None => {
                for slot in 0..3 {
                    self.map_bank(slot * BANK, slot as u8);
                }
                if self.system == System::Sg1000 {
                    self.map_expansion();
                }
            }
            Mapper::Sega => {
                self.map_bank(0, r[1]);
                self.map_range(0, PAGE, 0, false);
                self.map_bank(BANK, r[2]);
                if r[0] & 8 != 0 {
                    let bank = usize::from(r[0] >> 2 & 1);
                    self.map_range(2 * BANK, BANK, self.battery + bank * BANK, true);
                } else {
                    self.map_bank(2 * BANK, r[3]);
                }
            }
            Mapper::Codemasters => {
                self.map_bank(0, r[0]);
                self.map_bank(BANK, r[1] & 0x7F);
                self.map_bank(2 * BANK, r[2]);
                if r[1] & 0x80 != 0 {
                    self.map_range(0xA000, 0x2000, self.battery, true);
                }
            }
            Mapper::Korean => {
                self.map_bank(0, 0);
                self.map_bank(BANK, 1);
                self.map_bank(2 * BANK, r[3]);
            }
            Mapper::Korean8K => {
                self.map_bank(0, 0);
                for (at, register) in [(0x8000, 0), (0xA000, 1), (0x4000, 2), (0x6000, 3)] {
                    let start = usize::from(r[register]) * 0x2000 % self.battery;
                    self.map_range(at, 0x2000, start, false);
                }
            }
        }
        for at in [0xC000, 0xE000] {
            self.map_range(at, WORK, self.work, true);
        }
        if self.system == System::Sg1000 {
            for at in (0xC000..0x1_0000).step_by(PAGE) {
                self.map_range(at, PAGE, self.work, true);
            }
        }
        if self.mapper == Mapper::Sega {
            if r[0] & 0x10 != 0 {
                // Cartridge RAM in place of the console's.
                self.map_range(0xC000, BANK, self.battery, true);
            }
            // The last page holds the registers.
            self.writable[63] = NOT_RAM;
        }
    }

    /// RAM on SG-1000 cartridges, where the ROM leaves room.
    fn map_expansion(&mut self) {
        let empty = |range: &[u8]| {
            range.iter().all(|&byte| byte == 0xFF) || range.iter().all(|&byte| byte == 0)
        };
        if empty(&self.block[0x8000..0xC000]) {
            self.map_range(0x8000, BANK, self.battery, true);
        }
        if empty(&self.block[0x2000..0x4000]) {
            self.map_range(0x2000, 0x2000, self.battery + BANK, true);
        }
    }

    #[inline]
    pub fn read(&self, address: u16) -> u8 {
        let page = self.pages[usize::from(address >> 10)] as usize;
        self.block[page + usize::from(address & 0x3FF)]
    }

    /// True if anything changed.
    #[inline]
    pub fn write(&mut self, address: u16, value: u8) -> bool {
        let page = self.writable[usize::from(address >> 10)];
        if page == NOT_RAM {
            return self.write_slow(address, value);
        }
        let cell = &mut self.block[page as usize + usize::from(address & 0x3FF)];
        std::mem::replace(cell, value) != value
    }

    fn write_slow(&mut self, address: u16, value: u8) -> bool {
        let register = match (self.mapper, address) {
            (Mapper::Sega, 0xFC00..) => {
                let page = self.pages[63] as usize;
                self.block[page + usize::from(address & 0x3FF)] = value;
                if address < 0xFFFC {
                    return true;
                }
                usize::from(address & 3)
            }
            (Mapper::Codemasters, 0 | 0x4000 | 0x8000) => usize::from(address >> 14),
            (Mapper::Korean, 0xA000) => 3,
            (Mapper::Korean8K, 0..=3) => usize::from(address),
            _ => return false,
        };
        self.registers[register] = value;
        self.map();
        true
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        let (battery, work) = (self.battery, self.work);
        if self.has_battery() {
            codec.battery_ram(&mut self.block[battery..work], battery_ram);
        } else if self.system == System::Sg1000 {
            // RAM on the cartridge: not kept by a battery, but part of the state.
            codec.bytes(&mut self.block[battery..work]);
        }
        codec.bytes(&mut self.block[work..]);
        StateItem::sync(self, codec);
        if codec.is_loading() {
            self.map();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every 8 KiB filled with their number.
    fn rom(size: usize) -> Vec<u8> {
        (0..size).map(|at| (at / 0x2000) as u8).collect()
    }

    fn slots(memory: &Memory8) -> [u8; 6] {
        std::array::from_fn(|slot| memory.read(slot as u16 * 0x2000 + 0x1000))
    }

    #[test]
    fn a_header_tells_where_a_cartridge_was_sold() {
        // Region numbers that a Master System outside Japan refuses, then the others.
        for (region, export) in [(0, false), (3, false), (4, true), (7, true)] {
            let mut rom = rom(0x8000);
            rom[0x7FF0..0x7FF8].copy_from_slice(b"TMR SEGA");
            rom[0x7FFF] = region << 4 | 0xC;
            assert_eq!(is_export(&rom), export, "region {region}");
        }
        assert!(!is_export(&rom(0x8000)));
    }

    #[test]
    fn sega_cartridges_switch_banks_and_ram() {
        let mut memory = Memory8::new(System::Sms, &rom(0x2_0000));
        assert_eq!(slots(&memory), [0, 1, 2, 3, 4, 5]);
        for (at, bank) in [(0xFFFD, 3), (0xFFFE, 7), (0xFFFF, 9)] {
            memory.write(at, bank);
        }
        assert_eq!(slots(&memory), [6, 7, 14, 15, 2, 3]);
        assert_eq!(memory.read(0x3FF), 0, "the first KiB never moves");
        memory.write(0xFFFC, 8);
        assert!(memory.write(0x8001, 0x42));
        assert_eq!(memory.battery_ram(true), [0xFF, 0x42]);
        memory.write(0xFFFC, 0);
        assert!(!memory.write(0x8001, 0x43));
        assert_eq!(slots(&memory)[4], 2);
        assert_eq!(memory.battery_ram(false).len(), MAX_BATTERY);
    }

    #[test]
    fn codemasters_cartridges_have_their_own_registers() {
        let mut rom = rom(0x2_0000);
        rom[0x7FE6..0x7FEA].copy_from_slice(&[0x34, 0x12, 0xCC, 0xED]);
        let mut memory = Memory8::new(System::Sms, &rom);
        assert_eq!(slots(&memory), [0, 1, 2, 3, 0, 1]);
        for (at, bank) in [(0, 1), (0x4000, 0x82), (0x8000, 3)] {
            memory.write(at, bank);
        }
        assert_eq!(slots(&memory), [2, 3, 4, 5, 6, 0xFF]);
        assert!(memory.write(0xA000, 5));
        assert!(memory.made_for_pal());
        assert!(!Memory8::new(System::GameGear, &rom).made_for_pal());
    }

    #[test]
    fn sg1000_cartridges_may_bring_ram() {
        let mut image = rom(0x8000);
        let mut memory = Memory8::new(System::Sg1000, &image);
        assert!(memory.write(0x8000, 1) && !memory.write(0x2000, 1));
        assert!(memory.write(0xC000, 7));
        assert_eq!(memory.read(0xC400), 7, "1 KiB repeats");
        image[0x2000..0x4000].fill(0xFF);
        memory = Memory8::new(System::Sg1000, &image);
        assert!(memory.write(0x2000, 1));
    }
}
