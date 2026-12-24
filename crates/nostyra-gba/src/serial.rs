//! The link port with nothing plugged in.
//!
//! Registers keep what is written. A transfer that this console clocks itself runs its
//! time and brings in ones; others never end.

use nostyra_core_kit::state_fields;

const START: u16 = 0x80;
const CONTROL: usize = 4;

pub struct Serial {
    /// 0x4000120 to 0x400012A, then 0x4000134 (RCNT).
    registers: [u16; 7],
    pub done_at: u64,
}

state_fields!(Serial: registers, done_at);

impl Default for Serial {
    fn default() -> Self {
        Self {
            registers: [0, 0, 0, 0, 0, 0, 0x8000],
            done_at: u64::MAX,
        }
    }
}

impl Serial {
    fn slot(register: u32) -> Option<usize> {
        match register {
            0x120..=0x12A => Some((register as usize - 0x120) / 2),
            0x134 => Some(6),
            _ => None,
        }
    }

    pub fn read(&self, register: u32) -> u16 {
        Self::slot(register).map_or(0, |slot| self.registers[slot])
    }

    pub fn write(&mut self, register: u32, value: u16, clock: u64) {
        let Some(slot) = Self::slot(register) else {
            return;
        };
        self.registers[slot] = value;
        if slot != CONTROL {
            return;
        }
        let mode = value >> 12 & 3;
        let own_clock = value & 1 != 0;
        self.done_at = u64::MAX;
        if value & START != 0 && self.registers[6] >> 15 == 0 {
            let bits = if mode == 1 { 32 } else { 8 };
            let clocks_per_bit = if value & 2 != 0 { 8 } else { 64 };
            match mode {
                0 | 1 if own_clock => self.done_at = clock + bits * clocks_per_bit,
                // Four consoles' turns of 18 bits at 9600 to 115200 baud.
                2 => {
                    let baud = [1747, 437, 291, 146][usize::from(value & 3)];
                    self.done_at = clock + 18 * baud;
                }
                _ => {}
            }
        }
    }

    /// Whether a transfer ended that asks for an interrupt.
    pub fn is_done(&mut self, clock: u64) -> bool {
        if self.done_at > clock {
            return false;
        }
        self.done_at = u64::MAX;
        self.registers[CONTROL] &= !START;
        match self.registers[CONTROL] >> 12 & 3 {
            2 => self.registers[..4].fill(0xFFFF),
            1 => self.registers[..2].fill(0xFFFF),
            _ => self.registers[5] = 0xFF,
        }
        self.registers[CONTROL] >> 14 & 1 != 0
    }
}
