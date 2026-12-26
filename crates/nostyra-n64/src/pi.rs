//! The Peripheral Interface: copies between cartridge and RAM.

use crate::console::{interrupt, Console, Event};
use crate::memory::RAM;
use crate::saves::DOMAIN;

#[derive(Default)]
pub struct Pi {
    pub ram_address: u32,
    pub cart_address: u32,
    pub busy: bool,
    /// Timing registers of both domains.
    pub timing: [u32; 8],
}

impl Pi {
    /// See `Console::mend_times`.
    pub fn mend(&mut self) {
        self.ram_address &= 0x00FF_FFFE;
        self.cart_address &= !1;
    }

    pub fn read(&self, register: u32, interrupts: u32) -> u32 {
        match register {
            0 => self.ram_address,
            1 => self.cart_address,
            2 | 3 => 0x7F,
            4 => u32::from(self.busy) | u32::from(interrupts & interrupt::PI != 0) << 3,
            5..=12 => self.timing[register as usize - 5],
            _ => 0,
        }
    }
}

nostyra_core_kit::state_fields!(Pi: ram_address, cart_address, busy, timing);

impl Console {
    pub(crate) fn write_pi(&mut self, register: u32, value: u32, now: u64) {
        match register {
            // One copy at a time.
            2 | 3 if self.pi.busy => {}
            0 => self.pi.ram_address = value & 0x00FF_FFFE,
            1 => self.pi.cart_address = value & !1,
            2 => {
                let length = (value & 0xFF_FFFF) + 1;
                self.copy_to_cartridge(length);
                self.finish_pi_later(length, now);
            }
            3 => {
                let length = (value & 0xFF_FFFF) + 1;
                self.copy_from_cartridge(length);
                self.finish_pi_later(length, now);
            }
            4 => {
                if value & 2 != 0 {
                    self.mi_interrupts &= !interrupt::PI;
                }
            }
            5..=12 => self.pi.timing[register as usize - 5] = value & 0xFF,
            _ => {}
        }
    }

    fn copy_from_cartridge(&mut self, length: u32) {
        let (to, from) = (self.pi.ram_address, self.pi.cart_address);
        let length = ((length + 1) & !1).min((RAM as u32).saturating_sub(to));
        self.before_writing(to as usize, length as usize);
        if DOMAIN.contains(&from) {
            self.saves.copy_to_ram(from, &mut self.ram, to, length);
        } else {
            self.cartridge.copy(from, &mut self.ram, to, length);
        }
        self.pi.ram_address = to.wrapping_add(length) & 0x00FF_FFFE;
        self.pi.cart_address = from.wrapping_add(length);
    }

    /// The only things there that can be written are the saves.
    fn copy_to_cartridge(&mut self, length: u32) {
        let (from, to) = (self.pi.ram_address, self.pi.cart_address);
        let length = ((length + 1) & !1).min((RAM as u32).saturating_sub(from));
        if DOMAIN.contains(&to) {
            self.before_reading(from as usize, length as usize);
            self.saves.copy_from_ram(to, &self.ram, from, length);
        }
        self.pi.ram_address = from.wrapping_add(length) & 0x00FF_FFFE;
        self.pi.cart_address = to.wrapping_add(length);
    }

    fn finish_pi_later(&mut self, length: u32, now: u64) {
        self.pi.busy = true;
        // About 5 MB per second with the usual timing.
        self.schedule(Event::Pi, now + 200 + u64::from(length) * 19);
    }
}
