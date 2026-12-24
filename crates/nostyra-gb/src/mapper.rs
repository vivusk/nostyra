//! The chips that switch cartridge banks. The rest of the machine asks only where the
//! banks lie; memory it can address directly never comes through here.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::camera::Camera;
use crate::cartridge::{Cartridge, Chip, RAM_BANK, ROM_BANK};
use crate::clock::CartridgeClock;
use crate::huc3::HuC3;
use crate::tilt_sensor::TiltSensor;

/// What answers at 0xA000 to 0xBFFF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RamWindow {
    Closed,
    /// Cartridge RAM from this offset, read-only or not.
    Ram {
        at: usize,
        writable: bool,
    },
    /// The chip itself: `read_chip`, `write_chip`.
    Chip,
}

/// Registers of all chips; each uses the ones it has.
#[derive(Default)]
pub struct Registers {
    /// As written, before a chip turns 0 into 1.
    rom_bank: u16,
    ram_bank: u8,
    ram_enable: u8,
    mode: u8,
    latch: u8,
    /// MMM01: the game is chosen, and what it may no longer change.
    mapped: bool,
    rom_mask: u8,
    rom_high: u8,
    ram_mask: u8,
    ram_high: u8,
    mode_locked: bool,
    multiplexed: bool,
}

state_fields!(Registers: rom_bank, ram_bank, ram_enable, mode, latch, mapped, rom_mask, rom_high,
    ram_mask, ram_high, mode_locked, multiplexed);

pub struct Mapper {
    chip: Chip,
    rom_size: usize,
    ram_size: usize,
    pub registers: Registers,
    pub clock: Option<CartridgeClock>,
    huc3: HuC3,
    pub tilt: TiltSensor,
    camera: Camera,
}

impl Mapper {
    pub fn new(cartridge: &Cartridge) -> Self {
        let mut mapper = Self {
            chip: cartridge.chip,
            rom_size: cartridge.rom.len(),
            ram_size: cartridge.ram_size,
            registers: Registers::default(),
            clock: cartridge.has_clock.then(CartridgeClock::new),
            huc3: HuC3::default(),
            tilt: TiltSensor::default(),
            camera: Camera::default(),
        };
        mapper.reset();
        mapper
    }

    /// Battery-powered parts, the clocks, go on.
    pub fn reset(&mut self) {
        self.registers = Registers {
            rom_bank: 1,
            ..Registers::default()
        };
        self.tilt = TiltSensor::default();
        self.camera = Camera::default();
    }

    /// Before every frame of `clocks`; `now` is the Unix time if known.
    pub fn update_clocks(&mut self, now: Option<u64>, clocks: u64) {
        if let Some(clock) = &mut self.clock {
            clock.update(now, clocks);
        }
        if self.chip == Chip::HuC3 {
            self.huc3.update(now, clocks);
        }
    }

    pub fn needs_time(&self) -> bool {
        self.clock.is_some() || self.chip == Chip::HuC3
    }

    /// Offsets in the ROM of the banks at 0x0000 and 0x4000.
    pub fn rom_banks(&self) -> (usize, usize) {
        let r = &self.registers;
        let bank = usize::from(r.rom_bank);
        let (low, high) = match self.chip {
            Chip::None => (0, 1),
            Chip::Mbc1 | Chip::Mbc1Collection => {
                let shift = if self.chip == Chip::Mbc1 { 5 } else { 4 };
                let upper = usize::from(r.ram_bank & 3) << shift;
                // Zero is replaced before the fifth bit is dropped.
                let lower = (bank & 0x1F).max(1) & ((1 << shift) - 1);
                (if r.mode & 1 != 0 { upper } else { 0 }, upper | lower)
            }
            Chip::Mmm01 => self.mmm01_rom_banks(),
            Chip::Mbc2 => (0, (bank & 0xF).max(1)),
            Chip::Mbc3 | Chip::HuC1 | Chip::HuC3 => (0, bank.max(1)),
            Chip::Mbc5 | Chip::Mbc5Rumble | Chip::Mbc7 | Chip::Camera => (0, bank),
        };
        let mask = self.rom_size - 1;
        ((low * ROM_BANK) & mask, (high * ROM_BANK) & mask)
    }

    fn mmm01_rom_banks(&self) -> (usize, usize) {
        let r = &self.registers;
        if !r.mapped {
            return (0x1FE, 0x1FF);
        }
        let low = usize::from(r.rom_bank & 0x1F);
        let mask = usize::from(r.rom_mask) << 1;
        // The two bits of the RAM bank and the middle ones of the ROM bank can trade places.
        let middle = |high_area: bool| {
            if !r.multiplexed {
                usize::from(r.rom_bank >> 5 & 3)
            } else if high_area || r.mode & 1 != 0 {
                usize::from(r.ram_bank & 3)
            } else {
                0
            }
        };
        let game = |high_area| usize::from(r.rom_high) << 7 | middle(high_area) << 5;
        let inner = if low & !mask & 0x1F == 0 {
            low | 1
        } else {
            low
        };
        (game(false) | low & mask, game(true) | inner)
    }

    pub fn ram_window(&self) -> RamWindow {
        let r = &self.registers;
        let enabled = r.ram_enable & 0xF == 0xA;
        let bank = usize::from(r.ram_bank);
        let (at, readable, writable) = match self.chip {
            Chip::None => (0, true, true),
            Chip::Mbc1 | Chip::Mbc1Collection => {
                let bank = if r.mode & 1 != 0 { bank & 3 } else { 0 };
                (bank, enabled, enabled)
            }
            Chip::Mmm01 => {
                let low = match (r.multiplexed, r.mode & 1 != 0) {
                    (true, _) => usize::from(r.rom_bank >> 5 & 3),
                    (false, true) => bank & 3,
                    (false, false) => bank & usize::from(r.ram_mask),
                };
                (usize::from(r.ram_high) << 2 | low, enabled, enabled)
            }
            Chip::Mbc3 if enabled && self.clock.is_some() && (8..=0xC).contains(&bank) => {
                return RamWindow::Chip;
            }
            Chip::Mbc3 => (bank & 7, enabled && bank < 8, enabled && bank < 8),
            Chip::Mbc5 => (bank & 0xF, enabled, enabled),
            Chip::Mbc5Rumble => (bank & 7, enabled, enabled),
            Chip::Mbc2 | Chip::Mbc7 if enabled => return RamWindow::Chip,
            Chip::Mbc2 | Chip::Mbc7 => return RamWindow::Closed,
            Chip::HuC1 if r.ram_enable & 0xF == 0xE => return RamWindow::Chip,
            Chip::HuC1 => (bank & 3, true, true),
            Chip::HuC3 => match r.ram_enable & 0xF {
                0x0 | 0xA => (bank & 3, true, enabled),
                _ => return RamWindow::Chip,
            },
            Chip::Camera if bank & 0x10 != 0 || self.camera.is_busy() => return RamWindow::Chip,
            Chip::Camera => (bank & 0xF, true, enabled),
        };
        if !readable || self.ram_size == 0 {
            return RamWindow::Closed;
        }
        RamWindow::Ram {
            at: (at * RAM_BANK) & (self.ram_size - 1),
            writable,
        }
    }

    /// A write to 0x0000 to 0x7FFF.
    pub fn write(&mut self, address: u16, value: u8) {
        let r = &mut self.registers;
        let area = address >> 13;
        match self.chip {
            Chip::None => {}
            Chip::Mbc1 | Chip::Mbc1Collection => match area {
                0 => r.ram_enable = value,
                1 => r.rom_bank = u16::from(value & 0x1F),
                2 => r.ram_bank = value & 3,
                _ => r.mode = value & 1,
            },
            Chip::Mbc2 if address >= 0x4000 => {}
            Chip::Mbc2 if address & 0x100 == 0 => r.ram_enable = value,
            Chip::Mbc2 => r.rom_bank = u16::from(value & 0xF),
            Chip::Mbc3 => match area {
                0 => r.ram_enable = value,
                // Only games of 4 MiB have the larger chip, with an eighth bit.
                1 if self.rom_size <= 0x20_0000 => r.rom_bank = u16::from(value & 0x7F),
                1 => r.rom_bank = u16::from(value),
                2 => r.ram_bank = value & 0xF,
                _ => {
                    if r.latch == 0 && value == 1 {
                        if let Some(clock) = &mut self.clock {
                            clock.latch();
                        }
                    }
                    r.latch = value;
                }
            },
            Chip::Mbc5 | Chip::Mbc5Rumble => match address >> 12 {
                // All eight bits count here.
                0 | 1 => r.ram_enable = if value == 0x0A { 0x0A } else { 0 },
                2 => r.rom_bank = r.rom_bank & 0x100 | u16::from(value),
                3 => r.rom_bank = r.rom_bank & 0xFF | u16::from(value & 1) << 8,
                4 | 5 => r.ram_bank = value & 0xF,
                _ => {}
            },
            // A second key opens the sensor and the EEPROM.
            Chip::Mbc7 => match area {
                0 => r.ram_enable = value,
                1 => r.rom_bank = u16::from(value & 0x7F),
                2 => r.ram_bank = value,
                _ => {}
            },
            Chip::HuC1 | Chip::HuC3 | Chip::Camera => match area {
                0 => r.ram_enable = value,
                1 => r.rom_bank = u16::from(value & 0x7F),
                2 => r.ram_bank = value & 0x1F,
                _ => {}
            },
            Chip::Mmm01 => write_mmm01(r, area, value),
        }
    }

    /// Reads the chip at 0xA000 to 0xBFFF.
    pub fn read_chip(&mut self, address: u16, ram: &[u8], clock: u64) -> u8 {
        let r = &self.registers;
        match self.chip {
            // Two half bytes share a byte of the save file; the even address has the lower.
            Chip::Mbc2 => {
                let byte = ram[usize::from(address >> 1 & 0xFF)];
                0xF0 | if address & 1 == 0 {
                    byte & 0xF
                } else {
                    byte >> 4
                }
            }
            Chip::Mbc3 => {
                let register = usize::from(r.ram_bank.wrapping_sub(8));
                self.clock.as_ref().map_or(0xFF, |c| c.read(register))
            }
            Chip::Mbc7 if r.ram_bank == 0x40 => self.tilt.read(address),
            // No light on the infrared port.
            Chip::HuC1 => 0xC0,
            Chip::HuC3 => self.huc3.read(r.ram_enable & 0xF),
            Chip::Camera => {
                let register = (r.ram_bank & 0x10 != 0).then_some(address & 0x7F);
                self.camera.read(register, clock)
            }
            _ => 0xFF,
        }
    }

    pub fn write_chip(&mut self, address: u16, value: u8, ram: &mut [u8], clock: u64) {
        let r = &self.registers;
        match self.chip {
            Chip::Mbc2 => {
                let byte = &mut ram[usize::from(address >> 1 & 0xFF)];
                *byte = if address & 1 == 0 {
                    *byte & 0xF0 | value & 0xF
                } else {
                    *byte & 0xF | value << 4
                };
            }
            Chip::Mbc3 => {
                if let Some(clock) = &mut self.clock {
                    clock.write(usize::from(r.ram_bank.wrapping_sub(8)), value);
                }
            }
            Chip::Mbc7 if r.ram_bank == 0x40 => self.tilt.write(address, value, ram),
            Chip::HuC3 => self.huc3.write(r.ram_enable & 0xF, value),
            Chip::Camera if r.ram_bank & 0x10 != 0 => {
                self.camera.write(address & 0x7F, value, ram, clock);
            }
            _ => {}
        }
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>) {
        StateItem::sync(&mut self.registers, codec);
        match self.chip {
            Chip::HuC3 => codec.item(&mut self.huc3),
            Chip::Mbc7 => codec.item(&mut self.tilt),
            Chip::Camera => codec.item(&mut self.camera),
            _ => {}
        }
        if let Some(clock) = &mut self.clock {
            clock.sync(codec);
        }
    }
}

/// Until a game is chosen everything can be set; then the masks protect the choice.
fn write_mmm01(r: &mut Registers, area: u16, value: u8) {
    let open = !r.mapped;
    match area {
        0 => {
            r.ram_enable = value & 0xF;
            if open {
                r.ram_mask = value >> 4 & 3;
                r.mapped = value & 0x40 != 0;
            }
        }
        1 => {
            let fixed = u16::from(r.rom_mask) << 1;
            let keep = if open { 0 } else { fixed | 0x60 };
            r.rom_bank = r.rom_bank & keep | u16::from(value & 0x7F) & !keep;
        }
        2 => {
            let keep = if open { 0 } else { r.ram_mask };
            r.ram_bank = r.ram_bank & keep | value & 3 & !keep;
            if open {
                r.ram_high = value >> 2 & 3;
                r.rom_high = value >> 4 & 3;
                r.mode_locked = value & 0x40 != 0;
            }
        }
        _ => {
            if open || !r.mode_locked {
                r.mode = value & 1;
            }
            if open {
                r.rom_mask = value >> 2 & 0xF;
                r.multiplexed = value & 0x40 != 0;
            }
        }
    }
}
