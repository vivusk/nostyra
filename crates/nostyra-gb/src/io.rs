//! The registers at 0xFF00.

use crate::bus::{Bus, SERIAL_IRQ, TIMER_IRQ};
use crate::copy_units::CopyMode;

/// Registers only the Game Boy Color has.
fn is_color_only(register: u8) -> bool {
    matches!(register, 0x4D | 0x4F..=0x7F)
}

impl Bus {
    pub fn read_io(&mut self, register: u8, clock: u64) -> u8 {
        if is_color_only(register) && !self.color {
            return 0xFF;
        }
        match register {
            0x00 => 0xC0 | self.button_lines | self.button_inputs(),
            0x01 | 0x02 => {
                self.settle_serial(clock);
                self.serial.read(register, clock, &self.timer, self.color)
            }
            0x04 => {
                let next = (self.timer.counter(clock) >> 8) + 1;
                self.steady_until = self.steady_until.min(self.timer.time_of(next << 8));
                self.timer.read_divider(clock)
            }
            0x05..=0x07 => {
                self.settle_timer(clock);
                self.steady_until = clock;
                self.timer.read(register)
            }
            0x0F => {
                self.settle_picture(clock);
                self.settle_timer(clock);
                self.settle_serial(clock);
                if self.ppu.stat != 0 {
                    self.steady_until = clock;
                }
                0xE0 | self.irq_flags
            }
            0x10..=0x3F => {
                self.steady_until = clock;
                self.sound.read(register, clock)
            }
            0x46 => self.sprite_copy.source,
            0x41 | 0x44 => {
                self.status_was_read(clock);
                self.ppu.read(register, self.look(clock))
            }
            0x40..=0x4B => self.ppu.read(register, clock),
            0x4D => 0x7E | u8::from(self.cycle == 2) << 7 | u8::from(self.speed_armed),
            0x4F => 0xFE | self.ppu.vram_bank,
            0x55 => self.block_copy.status(),
            // The receiver sees no light.
            0x56 => 0x3E | self.infrared,
            0x68 | 0x6A => 0x40 | self.ppu.palette_address[usize::from(register - 0x68) / 2],
            0x69 | 0x6B => {
                self.status_was_read(clock);
                let look = self.look(clock);
                self.ppu
                    .read_palette(usize::from(register - 0x69) / 2, look)
            }
            0x6C => 0xFE | u8::from(self.ppu.left_wins),
            0x70 => 0xF8 | self.wram_bank,
            0x72..=0x74 => self.scratch[usize::from(register - 0x72)],
            0x75 => 0x8F | self.scratch[3],
            0x76 | 0x77 => {
                self.steady_until = clock;
                self.sound.digital_outputs(clock)[usize::from(register - 0x76)]
            }
            0xFF => self.irq_enable,
            _ => 0xFF,
        }
    }

    pub fn write_io(&mut self, register: u8, value: u8, clock: u64) -> u64 {
        if is_color_only(register) && !self.color {
            return clock;
        }
        match register {
            0x00 => {
                self.button_lines = value & 0x30;
                return clock;
            }
            0x01 | 0x02 => {
                self.settle_serial(clock);
                self.serial
                    .write(register, value, clock, &self.timer, self.color);
            }
            0x04 => self.restart_divider(clock),
            0x05..=0x07 => {
                self.settle_timer(clock);
                self.timer.write(register, value, clock);
            }
            0x0F => {
                self.settle_picture(clock);
                self.settle_timer(clock);
                self.settle_serial(clock);
                self.irq_flags = value & 0x1F;
            }
            0x10..=0x3F => {
                self.sound.write(register, value, clock);
                return clock;
            }
            0x46 => self.start_sprite_copy(value, clock),
            0x40 => {
                self.change_picture(clock, |ppu| ppu.write(register, value, clock));
            }
            0x41..=0x4B => self.ppu.write(register, value, clock),
            0x4D => self.speed_armed = value & 1 != 0,
            0x4F => self.ppu.vram_bank = value & 1,
            0x51..=0x55 => return self.write_block_copy(register, value, clock),
            0x56 => self.infrared = value & 0xC1,
            0x68 | 0x6A => {
                self.ppu.palette_address[usize::from(register - 0x68) / 2] = value & 0xBF;
            }
            0x69 | 0x6B => {
                self.ppu
                    .write_palette(usize::from(register - 0x69) / 2, value, clock);
            }
            0x70 => {
                self.wram_bank = value & 7;
                self.map_memory();
                return clock;
            }
            0x72..=0x74 => self.scratch[usize::from(register - 0x72)] = value,
            0x75 => self.scratch[3] = value & 0x70,
            0xFF => {
                self.settle_picture(clock);
                self.irq_enable = value;
                self.watch_status(clock);
            }
            _ => return clock,
        }
        self.reschedule();
        clock
    }

    fn settle_timer(&mut self, clock: u64) {
        if self.timer.settle(clock) {
            self.irq_flags |= TIMER_IRQ;
            self.reschedule();
        }
    }

    fn settle_serial(&mut self, clock: u64) {
        if self.serial.settle(clock) {
            self.irq_flags |= SERIAL_IRQ;
            self.reschedule();
        }
    }

    /// Brings the interrupt flags of the picture chip up to date.
    pub fn settle_picture(&mut self, clock: u64) {
        self.ppu.settle(clock);
        self.ppu.announce_vblank(clock);
        self.reschedule();
    }

    /// Reads look at the chip a little after their machine cycle has begun.
    pub fn look(&self, clock: u64) -> u64 {
        if self.cycle == 4 {
            clock + 1
        } else {
            clock
        }
    }

    /// The STAT signal is followed closely only while its interrupt is enabled.
    pub fn watch_status(&mut self, clock: u64) {
        self.ppu.beam.watched = self.irq_enable & crate::ppu_timing::STAT_IRQ != 0;
        self.ppu.schedule(clock);
    }

    pub fn restart_divider(&mut self, clock: u64) {
        self.settle_timer(clock);
        self.settle_serial(clock);
        // The bit that clocks the sound channels: one further up at double speed.
        let bit = 12 + u32::from(self.timer.speed & 1);
        let falls = self.timer.counter(clock) >> bit & 1 != 0;
        self.sound.restart_divider(clock, falls);
        let before = self.timer.clone();
        self.timer.restart_divider(clock);
        self.serial.restart_divider(clock, &before, &self.timer);
        self.settle_serial(clock);
    }

    fn write_block_copy(&mut self, register: u8, value: u8, clock: u64) -> u64 {
        let copy = &mut self.block_copy;
        match register {
            0x51 => copy.source = copy.source & 0xF0 | u16::from(value) << 8,
            0x52 => copy.source = copy.source & 0xFF00 | u16::from(value & 0xF0),
            0x53 => copy.target = copy.target & 0xF0 | u16::from(value & 0x1F) << 8,
            0x54 => copy.target = copy.target & 0x1F00 | u16::from(value & 0xF0),
            _ => {
                let clock = match copy.start(value) {
                    CopyMode::Now => self.copy_now(clock),
                    CopyMode::EveryHblank => {
                        self.schedule_block_copy(clock);
                        clock
                    }
                    CopyMode::Stopped => clock,
                };
                self.reschedule();
                return clock;
            }
        }
        clock
    }
}
