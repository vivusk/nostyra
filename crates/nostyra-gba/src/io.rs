//! The registers at 0x4000000.

use crate::console::Console;

/// Bits of WAITCNT that keep what is written.
const WAIT_BITS: u16 = 0x5FFF;

impl Console {
    pub(crate) fn read_io(&mut self, register: u32, clock: u64) -> u16 {
        let register = register & !1;
        match register {
            0x00..=0x54 => match self.read_video(register, clock) {
                Some(value) => value,
                None => self.nothing(register),
            },
            0x60..=0x9E => {
                let steady = self.sound.steady_until(register, clock);
                self.waiting.until = self.waiting.until.min(steady);
                self.sound.read(register, clock)
            }
            0xB8 | 0xC4 | 0xD0 | 0xDC => 0,
            0xBA | 0xC6 | 0xD2 | 0xDE => self.dma.channels[(register as usize - 0xBA) / 12].control,
            0x100..=0x10E => {
                let index = (register as usize - 0x100) / 4;
                if register & 2 == 0 {
                    self.read_timer(index, clock)
                } else {
                    u16::from(self.timers.all[index].control)
                }
            }
            0x120..=0x12A | 0x134 => self.serial.read(register),
            0x130 => !self.keys & 0x3FF,
            0x132 => self.key_control,
            0x136 | 0x142 | 0x15A | 0x206 | 0x20A | 0x302 => 0,
            0x140 | 0x150..=0x158 => 0,
            0x200 => self.irq.enabled,
            0x202 => {
                self.run_timers(clock);
                self.irq.flags
            }
            0x204 => self.wait_control,
            0x208 => u16::from(self.irq.master),
            0x300 => u16::from(self.post_flag),
            _ => self.nothing(register),
        }
    }

    /// Registers that cannot be read show what is on the bus.
    fn nothing(&mut self, register: u32) -> u16 {
        self.read16(0x1000_0000 | register & 2, self.time.clock)
    }

    pub(crate) fn write_io(&mut self, register: u32, value: u16, clock: u64) {
        match register {
            0x00..=0x54 => self.write_video_register(register, value, clock),
            0x60..=0x9E => {
                self.run_timers(clock);
                self.sound.write(register, value, clock);
                self.timers_changed();
            }
            0xA0..=0xA6 => {
                self.run_timers(clock);
                self.sound.feed(register, &value.to_le_bytes());
                self.timers_changed();
            }
            0xB0..=0xDE => self.write_dma(register, value, clock),
            0x100..=0x10E => {
                let index = (register as usize - 0x100) / 4;
                if register & 2 == 0 {
                    self.write_timer_reload(index, value, clock);
                } else {
                    self.write_timer_control(index, value as u8, clock);
                }
            }
            0x120..=0x12A | 0x134 => {
                self.serial.write(register, value, clock);
                self.attention();
            }
            0x132 => {
                self.key_control = value;
                self.check_keys();
            }
            0x200 => {
                self.irq.enabled = value & 0x3FFF;
                self.update_interrupts(clock);
            }
            0x202 => {
                self.run_timers(clock);
                self.irq.flags &= !value;
                self.update_interrupts(clock);
            }
            0x204 => {
                self.wait_control = value & WAIT_BITS;
                self.set_wait_states();
                self.attention();
            }
            0x208 => {
                self.irq.master = value & 1 != 0;
                self.update_interrupts(clock);
            }
            0x300 => {
                self.write_io8(0x300, value as u8, clock);
                self.write_io8(0x301, (value >> 8) as u8, clock);
            }
            _ => {}
        }
    }

    pub(crate) fn write_io32(&mut self, register: u32, value: u32, clock: u64) {
        if matches!(register, 0xA0 | 0xA4) {
            self.run_timers(clock);
            self.sound.feed(register, &value.to_le_bytes());
            self.timers_changed();
            return;
        }
        // Reload and start of a timer arrive together, addresses of a DMA before its start.
        self.write_io(register, value as u16, clock);
        self.write_io(register | 2, (value >> 16) as u16, clock);
    }

    pub(crate) fn write_io8(&mut self, register: u32, value: u8, clock: u64) {
        let half = 8 * (register & 1);
        let even = register & !1;
        let joined = |old: u16| old & !(0xFF << half) | u16::from(value) << half;
        match even {
            0x60..=0x9E => {
                self.run_timers(clock);
                self.sound.write_byte(register, value, clock);
                self.timers_changed();
            }
            0xA0..=0xA6 => {
                self.run_timers(clock);
                self.sound.feed(register, &[value]);
                self.timers_changed();
            }
            0x202 => self.write_io(even, u16::from(value) << half, clock),
            0x300 if half == 0 => self.post_flag |= value & 1,
            0x300 if self.pc() < 0x4000 => {
                // Only the BIOS can do this. Bit 7 would be STOP: only the interrupts of the
                // outside world wake it.
                self.halted = true;
                self.attention();
            }
            0x00..=0x54 => {
                let old = self.ppu.written(even);
                self.write_io(even, joined(old), clock);
            }
            0xB0..=0xDE => {
                let channel = &self.dma.channels[(even as usize - 0xB0) / 12];
                let old = match (even - 0xB0) % 12 {
                    0 => channel.source as u16,
                    2 => (channel.source >> 16) as u16,
                    4 => channel.target as u16,
                    6 => (channel.target >> 16) as u16,
                    8 => channel.count,
                    _ => channel.control,
                };
                self.write_io(even, joined(old), clock);
            }
            0x100..=0x10E => {
                let timer = &self.timers.all[(even as usize - 0x100) / 4];
                let old = if even & 2 == 0 {
                    timer.reload
                } else {
                    u16::from(timer.control)
                };
                self.write_io(even, joined(old), clock);
            }
            0x120..=0x134 | 0x200 | 0x204 | 0x208 => {
                let old = self.read_io(even, clock);
                self.write_io(even, joined(old), clock);
            }
            _ => {}
        }
    }
}
