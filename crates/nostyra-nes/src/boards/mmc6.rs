//! MMC6 (HKROM): an MMC3 with 1 KiB of RAM inside that the battery keeps.

use nostyra_core_kit::state_fields;

use super::mmc3::Mmc3;
use super::{Board, Timer};
use crate::banks::Banks;
use crate::cartridge::Cartridge;

pub const RAM: usize = 0x400;

pub struct Mmc6 {
    mmc3: Mmc3,
    ram: [u8; RAM],
    /// Two bits for each half of the RAM, the second half's on top: may be read, and may be
    /// written to if it may be read.
    protection: u8,
}

state_fields!(Mmc6: mmc3, protection);

impl Mmc6 {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        Self {
            mmc3: Mmc3::new(cart),
            ram: [0; RAM],
            protection: 0,
        }
    }

    fn may(&self, address: u16) -> (bool, bool) {
        let half = self.protection >> if address & 0x200 != 0 { 6 } else { 4 };
        (half & 2 != 0, half & 3 == 3)
    }
}

impl Board for Mmc6 {
    fn write(&mut self, address: u16, value: u8, again: bool) {
        match address {
            0x7000..=0x7FFF if self.may(address).1 => {
                self.ram[usize::from(address) % RAM] = value;
            }
            0xA000..=0xBFFF if address & 1 != 0 => {
                if self.mmc3.ram_on() {
                    self.protection = value;
                }
            }
            _ => self.mmc3.write(address, value, again),
        }
        if !self.mmc3.ram_on() {
            self.protection = 0;
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        if address < 0x7000 || self.protection & 0xA0 == 0 {
            return None;
        }
        // If only one half can be read, the other one is 0.
        Some(if self.may(address).0 {
            self.ram[usize::from(address) % RAM]
        } else {
            0
        })
    }

    fn chip_ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.ram)
    }

    fn banks(&self, banks: &mut Banks) {
        self.mmc3.banks(banks);
        banks.no_ram();
    }

    fn timer(&self) -> Timer {
        self.mmc3.timer()
    }

    fn count(&mut self, steps: u32) {
        self.mmc3.count(steps);
    }

    fn steps_to_irq(&self) -> Option<u32> {
        self.mmc3.steps_to_irq()
    }

    fn irq(&self) -> bool {
        self.mmc3.irq()
    }
}
