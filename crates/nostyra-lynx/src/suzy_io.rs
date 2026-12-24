//! Suzy's registers, 0xFC00 to 0xFCFF, and the cartridge behind her.

use crate::bus::Bus;
use crate::cpu::CYCLE;

/// Ticks of an access; Suzy answers reads late, and the cartridge even later.
const READ: i64 = 10;
const CART_READ: i64 = 15;

const REVISION: u8 = 0x01;
/// Bits of SPRGO.
const GO: u8 = 0x01;
const REPORT_PRESENCE: u8 = 0x04;

impl Bus {
    pub(crate) fn read_suzy(&mut self, address: u8, clock: i64) -> (u8, i64) {
        let clock = clock
            + if matches!(address, 0xB2 | 0xB3) {
                CART_READ
            } else {
                READ
            };
        let value = match address {
            0x00..=0x7F => self.suzy.read_register(address),
            0x88 => REVISION,
            0x92 => {
                if clock < self.suzy.math_done {
                    self.idle.until = self.idle.until.min(self.suzy.math_done);
                }
                self.suzy.status(clock)
            }
            0xB0 => self.suzy.joystick(self.buttons[0]),
            0xB1 => self.buttons[1],
            0xB2 | 0xB3 => {
                self.idle.dirty = true;
                let line = usize::from(address & 1);
                let bank = self.cartridge_bank();
                let value = self.address.read(&self.rom_cartridge, line, bank);
                self.address.advance();
                self.update_eeprom();
                value
            }
            _ => 0xFF,
        };
        (value, clock)
    }

    pub(crate) fn write_suzy(&mut self, address: u8, value: u8, clock: i64) -> i64 {
        self.idle.dirty = true;
        let clock = clock + CYCLE;
        match address {
            0x00..=0x7F => self.suzy.write_register(address, value, clock),
            0x90 => self.suzy.bus_enabled = value & 1 != 0,
            0x91 => {
                if value & GO != 0 {
                    self.suzy.engine.start(value & REPORT_PRESENCE != 0);
                } else {
                    self.suzy.engine.busy = false;
                }
            }
            0x92 => self.suzy.set_control(value),
            0xB2 | 0xB3 => {
                self.address.advance();
                self.update_eeprom();
            }
            _ => {}
        }
        clock
    }
}
