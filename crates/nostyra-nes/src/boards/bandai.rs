//! Bandai FCG and LZ93D50, with an EEPROM or RAM.

use nostyra_core_kit::state_fields;

use super::eeprom::Eeprom;
use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub struct Bandai {
    chr: [u8; 8],
    prg: u8,
    mirroring: u8,
    latch: u16,
    counter: u16,
    counting: bool,
    irq: bool,
    ram_on: bool,
    eeprom: Eeprom,
    /// The registers are below 0x8000 (FCG), above (LZ93D50), or it is not known.
    low: bool,
    high: bool,
    /// Mapper 153: RAM, and CHR lines that select a half of the PRG ROM.
    has_ram: bool,
    has_eeprom: bool,
}

state_fields!(Bandai: chr, prg, mirroring, latch, counter, counting, irq, ram_on, eeprom);

impl Bandai {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        let either = cart.mapper == 16;
        Self {
            chr: [0; 8],
            prg: 0,
            mirroring: 0,
            latch: 0,
            counter: 0,
            counting: false,
            irq: false,
            ram_on: false,
            eeprom: Eeprom::new(if cart.mapper == 159 { 128 } else { 256 }),
            low: either && cart.submapper != 5,
            high: !either || cart.submapper != 4,
            has_ram: cart.mapper == 153,
            has_eeprom: cart.mapper != 153 && (cart.battery || cart.mapper == 159),
        }
    }
}

impl Board for Bandai {
    fn write(&mut self, address: u16, value: u8, _again: bool) {
        let low = address < 0x8000;
        if address < 0x6000 || !(if low { self.low } else { self.high }) {
            return;
        }
        let wide = u16::from(value);
        match address & 0xF {
            slot @ 0..=7 => self.chr[usize::from(slot)] = value,
            8 => self.prg = value & 0xF,
            9 => self.mirroring = value & 3,
            0xA => {
                self.irq = false;
                self.counting = value & 1 != 0;
                // The later chip loads the counter only now.
                if !low {
                    self.counter = self.latch;
                }
            }
            0xB if low => self.counter = self.counter & 0xFF00 | wide,
            0xC if low => self.counter = self.counter & 0xFF | wide << 8,
            0xB => self.latch = self.latch & 0xFF00 | wide,
            0xC => self.latch = self.latch & 0xFF | wide << 8,
            0xD if self.has_ram => self.ram_on = value & 0x20 != 0,
            0xD => self.eeprom.write(value & 0x20 != 0, value & 0x40 != 0),
            _ => {}
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        (self.has_eeprom && address & 0xE000 == 0x6000)
            .then(|| 0x60 | u8::from(self.eeprom.read()) << 4)
    }

    fn chip_ram(&mut self) -> Option<&mut [u8]> {
        self.has_eeprom.then_some(&mut self.eeprom.data)
    }

    fn banks(&self, banks: &mut Banks) {
        if self.has_ram {
            let half = i32::from(self.chr.iter().any(|bank| bank & 1 != 0)) << 4;
            banks.prg16(0, half | i32::from(self.prg));
            banks.prg16(1, half | 0xF);
            banks.ram(0);
        } else {
            banks.prg16(0, self.prg.into());
            banks.prg16(1, -1);
            for (slot, bank) in self.chr.into_iter().enumerate() {
                banks.chr1(slot, bank.into());
            }
        }
        if !self.ram_on {
            banks.no_ram();
        }
        banks.mirror_by_number(self.mirroring);
    }

    fn timer(&self) -> Timer {
        Timer::Cycles
    }

    fn count(&mut self, steps: u32) {
        if self.counting {
            self.irq |= steps > u32::from(self.counter);
            self.counter = self.counter.wrapping_sub(steps as u16);
        }
    }

    fn steps_to_irq(&self) -> Option<u32> {
        (self.counting && !self.irq).then(|| u32::from(self.counter) + 1)
    }

    fn irq(&self) -> bool {
        self.irq
    }
}
