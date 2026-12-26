//! What the CPU finds at which address, apart from the quick way to RAM in `run.rs`.

use crate::console::Console;
use crate::cpu::{exception, is_ram, Fault};

impl Console {
    /// Reads `size` bytes (1, 2, 4 or 8).
    #[inline(never)]
    pub(crate) fn load_slowly(&mut self, address: u32, size: u32, now: u64) -> Result<u64, Fault> {
        if address & (size - 1) != 0 {
            self.note_bad_address(address, exception::ADDRESS_LOAD);
            return Err(exception::ADDRESS_LOAD);
        }
        let physical = match self.cpu.translate(address, false) {
            Ok(physical) => physical,
            Err(code) => {
                self.note_bad_address(address, code);
                return Err(code);
            }
        };
        if is_ram(physical) {
            self.before_read(physical);
            if address >> 29 != 5 && !self.caches.has(physical) {
                self.clock += crate::code::DATA_MISS;
            } else if address >> 29 == 5 {
                self.clock += 30;
            }
            return Ok(match size {
                1 => self.ram.read8(physical).into(),
                2 => self.ram.read16(physical).into(),
                4 => self.ram.read32(physical).into(),
                _ => self.ram.read64(physical),
            });
        }
        self.clock += 20;
        Ok(match size {
            1 => u64::from(self.read_io(physical & !3, now) >> (8 * (3 - (physical & 3))) & 0xFF),
            2 => u64::from(self.read_io(physical & !3, now) >> (8 * (2 - (physical & 2))) & 0xFFFF),
            4 => self.read_io(physical, now).into(),
            _ => {
                u64::from(self.read_io(physical, now)) << 32
                    | u64::from(self.read_io(physical + 4, now))
            }
        })
    }

    #[inline(never)]
    pub(crate) fn store_slowly(
        &mut self,
        address: u32,
        size: u32,
        value: u64,
        now: u64,
    ) -> Result<(), Fault> {
        const CODE: Fault = exception::ADDRESS_LOAD + 1;
        if address & (size - 1) != 0 {
            self.note_bad_address(address, CODE);
            return Err(CODE);
        }
        let physical = match self.cpu.translate(address, true) {
            Ok(physical) => physical,
            Err(code) => {
                self.note_bad_address(address, code);
                return Err(code);
            }
        };
        if is_ram(physical) {
            if address >> 29 != 5 && !self.caches.has(physical) {
                self.clock += crate::code::DATA_MISS;
            }
            self.before_write(physical);
            match size {
                1 => self.ram.write8(physical, value as u8),
                2 => self.ram.write16(physical, value as u16),
                4 => self.ram.write32(physical, value as u32),
                _ => self.ram.write64(physical, value),
            }
            return Ok(());
        }
        // The bus has 32 bits; smaller values arrive at their place in the word, with zeros
        // or neighbours of the register around them.
        match size {
            1 => self.write_io(
                physical & !3,
                (value as u32) << (8 * (3 - (physical & 3))),
                now,
            ),
            2 => self.write_io(
                physical & !3,
                (value as u32) << (8 * (2 - (physical & 2))),
                now,
            ),
            4 => self.write_io(physical, value as u32, now),
            _ => {
                self.write_io(physical, (value >> 32) as u32, now);
                self.write_io(physical + 4, value as u32, now);
            }
        }
        Ok(())
    }

    fn read_io(&mut self, at: u32, now: u64) -> u32 {
        let register = at >> 2 & 0xF;
        match at >> 20 {
            0x040 => {
                self.run_rsp(now);
                match at >> 16 & 0xF {
                    0..=3 => self.rsp.read_memory(at),
                    4 => self.read_sp(register & 7),
                    8 => self.rsp.pc(),
                    _ => 0,
                }
            }
            0x041 => {
                self.run_rsp(now);
                self.read_dpc(register & 7, now)
            }
            0x043 => match register & 3 {
                1 => 0x0202_0102,
                2 => self.mi_interrupts,
                3 => self.mi_mask,
                _ => 0,
            },
            0x044 => self.read_vi(register, now),
            0x045 => self.read_ai(register, now),
            0x046 => self.pi.read(register, self.mi_interrupts),
            0x047 => self.ri[register as usize & 7],
            0x048 => self.si.read(register, self.mi_interrupts),
            0x080..=0x0FF => self.saves.read32(at),
            0x100..=0x1FB => self.cartridge.read32(at),
            0x1FC => self.si.read_ram(at),
            _ => (at & 0xFFFF) << 16 | at & 0xFFFF,
        }
    }

    fn write_io(&mut self, at: u32, value: u32, now: u64) {
        let register = at >> 2 & 0xF;
        match at >> 20 {
            0x040 => {
                self.run_rsp(now);
                match at >> 16 & 0xF {
                    0..=3 => self.rsp.write_memory(at, value),
                    4 => {
                        self.write_sp(register & 7, value, now);
                        self.clock += self.copies_behind(now);
                    }
                    8 => self.rsp.set_pc(value),
                    _ => {}
                }
            }
            0x041 => {
                self.run_rsp(now);
                self.write_dpc(register & 7, value, now);
            }
            0x043 => self.write_mi(register & 3, value),
            0x044 => self.write_vi(register, value, now),
            0x045 => self.write_ai(register, value, now),
            0x046 => self.write_pi(register, value, now),
            0x047 => self.ri[register as usize & 7] = value,
            0x048 => self.write_si(register, value, now),
            0x080..=0x0FF => self.saves.write32(at, value),
            0x1FC => self.si.write_ram(at, value),
            _ => {}
        }
    }

    fn write_mi(&mut self, register: u32, value: u32) {
        match register {
            0 if value & 1 << 11 != 0 => self.clear_dp_interrupt(),
            3 => {
                // Two bits per interrupt: off, on.
                for i in 0..6 {
                    match value >> (2 * i) & 3 {
                        1 => self.mi_mask &= !(1 << i),
                        2 => self.mi_mask |= 1 << i,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        self.next_event = 0;
    }
}
