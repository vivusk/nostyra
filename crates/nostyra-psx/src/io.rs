//! The registers of the devices.

use crate::console::Console;

impl Console {
    /// Reads a register. Events up to `now` have been handled.
    pub(crate) fn read_io(&mut self, address: u32, bytes: u32, now: u64) -> u32 {
        let shift = 8 * (address & 3);
        let register = address & !3;
        let value = match register {
            0x1F80_1000..=0x1F80_1023 => self.control[(register as usize >> 2) & 15],
            0x1F80_1060 => self.control[9],
            0x1F80_1070 => self.interrupts.status,
            0x1F80_1074 => self.interrupts.mask,
            0x1F80_1080..=0x1F80_10FF => self.read_dma(register),
            0x1F80_1100..=0x1F80_112F => {
                let index = (register >> 4 & 3) as usize;
                self.update_timer(index, now);
                self.timers.read(index, register & 0xC)
            }
            0x1F80_1810 => self.gpu.read_data(),
            0x1F80_1814 => self.gpu.read_status(now),
            0x1F80_1824 => 0x8004_0000,
            0x1F80_1C00..=0x1F80_1FFF => {
                let at = (address as usize & 0x3FE) >> 1;
                let low = u32::from(self.sound_registers[at]);
                let high = u32::from(self.sound_registers[(at + 1) & 0x1FF]);
                return if bytes == 1 {
                    low >> (8 * (address & 1))
                } else {
                    low | high << 16
                };
            }
            _ => 0,
        };
        value >> shift
    }

    /// Writes a register. Whatever the size, the registers of the processor's own devices
    /// take the whole word that is on the bus.
    pub(crate) fn write_io(&mut self, address: u32, value: u32, bytes: u32, now: u64) {
        let register = address & !3;
        let word = value << (8 * (address & 3));
        match register {
            0x1F80_1000..=0x1F80_1023 => self.control[(register as usize >> 2) & 15] = word,
            0x1F80_1060 => self.control[9] = word,
            0x1F80_1070 => self.interrupts.acknowledge(word),
            0x1F80_1074 => self.interrupts.mask = word & 0x7FF,
            0x1F80_1080..=0x1F80_10FF => self.write_dma(register, word, now),
            0x1F80_1100..=0x1F80_112F => {
                let index = (register >> 4 & 3) as usize;
                self.update_timer(index, now);
                self.timers.write(index, register & 0xC, value);
                self.restart_timer(index, now);
            }
            0x1F80_1810 => self.gpu.write_command(word, now),
            0x1F80_1814 => self.write_gpu_control(word, now),
            0x1F80_1C00..=0x1F80_1FFF => {
                let at = (address as usize & 0x3FE) >> 1;
                self.sound_registers[at] = value as u16;
                if bytes == 4 {
                    self.sound_registers[(at + 1) & 0x1FF] = (value >> 16) as u16;
                }
            }
            _ => {}
        }
        self.schedule();
    }

    fn write_gpu_control(&mut self, word: u32, now: u64) {
        // The display settings are the clocks of two timers.
        for index in 0..2 {
            self.update_timer(index, now);
        }
        self.gpu.write_control(word, now);
        for index in 0..2 {
            self.restart_timer(index, now);
        }
        self.schedule_video(now);
        self.serve_dma(crate::dma::channel::GPU, now);
    }
}
