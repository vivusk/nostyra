//! Mikey's registers, 0xFD00 to 0xFDFF.

use crate::bus::Bus;
use crate::cpu::CYCLE;
use crate::sound::{Sound, CHANNELS};
use crate::timers::SOUND;

/// Timers and sound channels take turns at Mikey's inner bus: an access has to wait until
/// the round of 16 ticks is over.
const ROUND: i64 = 16;

/// Bits of a timer's second control register.
const BORROW_IN: u8 = 0x02;
const LAST_CLOCK: u8 = 0x04;
const DONE: u8 = 0x08;

/// Lines of Mikey's port. The cartridge's address data goes out over bit 1.
const CART_DATA: u8 = 0x02;
const AUDIN: u8 = 0x10;
/// What the inputs show: the power supply is plugged in, no cable is.
const PORT_INPUTS: u8 = 0x01;
/// Bits of SYSCTL1.
const CART_STROBE: u8 = 0x01;

const REVISION: u8 = 0x01;

impl Bus {
    pub(crate) fn read_mikey(&mut self, address: u8, clock: i64) -> (u8, i64) {
        if matches!(address, 0x80 | 0x81) {
            // What waiting programs look at.
            let clock = clock + CYCLE;
            self.catch_up(clock);
            return (self.irq, clock);
        }
        self.read_other(address, clock)
    }

    #[inline(never)]
    fn read_other(&mut self, address: u8, mut clock: i64) -> (u8, i64) {
        let clock = if address < 0x40 {
            if address & 3 != 3 {
                // Programs measure time with these. Those that wait for something look at the
                // others, whose loops can be skipped because this is left out.
                clock = self.yield_memory(clock);
                self.idle.until = self.idle.until.min(self.thief.next);
            }
            (clock + CYCLE + ROUND - 1) & !(ROUND - 1)
        } else {
            clock + CYCLE
        };
        self.catch_up(clock);
        let value = match address {
            0x00..=0x1F => self.read_timer(address, clock),
            0x20..=0x3F => self.read_sound(address, clock),
            0x40..=0x43 => self.sound.attenuation[usize::from(address & 3)],
            0x44 => self.sound.panning,
            0x50 => self.sound.stereo,
            0x86 => u8::from(self.audin()) << 7,
            0x88 => REVISION,
            0x8B => {
                let inputs = PORT_INPUTS | (u8::from(self.audin()) * AUDIN);
                self.port & self.port_direction | inputs & !self.port_direction
            }
            0x8C => {
                self.settle(clock);
                self.watch_uart();
                self.uart.status()
            }
            0x8D => {
                self.idle.dirty = true;
                self.settle(clock);
                let value = self.uart.read();
                self.reschedule();
                self.interrupted_at(clock);
                value
            }
            0xA0..=0xBF => self.video.palette[usize::from(address & 0x1F)],
            _ => 0xFF,
        };
        (value, clock)
    }

    fn watch_uart(&mut self) {
        // Its events are the machine's, and nothing happens between them.
        self.idle.until = self.idle.until.min(self.next_event);
    }

    fn read_timer(&mut self, address: u8, clock: i64) -> u8 {
        let index = usize::from(address >> 2);
        self.settle(clock);
        let timer = &self.timers.counters[index];
        match address & 3 {
            0 => timer.backup,
            1 => timer.control,
            2 => {
                let change = self.timers.next_change(index, clock);
                self.idle.until = self.idle.until.min(change);
                self.timers.count(index, clock)
            }
            _ => {
                self.idle.until = self.idle.until.min(timer.next);
                self.second_control(index, clock)
            }
        }
    }

    fn read_sound(&mut self, address: u8, clock: i64) -> u8 {
        let index = usize::from(address >> 3 & 3);
        self.settle(clock);
        self.play_sound(clock);
        let change = match address & 7 {
            6 => self.timers.next_change(SOUND + index, clock),
            _ => Sound::next_change(&self.timers, index),
        };
        self.idle.until = self.idle.until.min(change);
        let channel = &self.sound.channels[index];
        match address & 7 {
            0 => channel.volume,
            1 => channel.feedback,
            2 => channel.output as u8,
            3 => channel.shift as u8,
            4 => self.timers.counters[SOUND + index].backup,
            5 => channel.control,
            6 => self.timers.count(SOUND + index, clock),
            _ => {
                let shift = ((channel.shift >> 8) as u8) << 4;
                shift | self.second_control(SOUND + index, clock)
            }
        }
    }

    /// The four bits of the second control register that all counters have.
    fn second_control(&mut self, index: usize, clock: i64) -> u8 {
        // The register is read just before the access ends.
        let (level, change) = self.timers.source_level(index, clock - 1);
        self.idle.until = self.idle.until.min(change + 1);
        (u8::from(self.timers.is_done(index)) * DONE) | (u8::from(level) * LAST_CLOCK)
    }

    pub(crate) fn write_mikey(&mut self, address: u8, value: u8, clock: i64) -> i64 {
        self.idle.dirty = true;
        // Programs that measure time end with one of these.
        let clock = self.yield_memory(clock);
        if matches!(address, 0xA0..=0xBF) {
            // Written most often, for more colors than the hardware has.
            let clock = clock + CYCLE;
            self.catch_up(clock);
            // There are only the four bits of green.
            let there = if address < 0xB0 { 0x0F } else { 0xFF };
            self.video.palette[usize::from(address & 0x1F)] = value & there;
            return clock;
        }
        self.write_other(address, value, clock)
    }

    #[inline(never)]
    fn write_other(&mut self, address: u8, value: u8, clock: i64) -> i64 {
        let clock = if address < 0x40 {
            (clock + CYCLE + ROUND - 1) & !(ROUND - 1)
        } else {
            clock + CYCLE
        };
        self.catch_up(clock);
        match address {
            0x00..=0x1F => {
                let index = usize::from(address >> 2);
                self.change_timers(clock, |bus| match address & 3 {
                    0 => bus.timers.counters[index].backup = value,
                    1 => bus.timers.set_control(index, value),
                    2 => bus.timers.set_count(index, value),
                    _ => bus.set_second_control(index, value, clock),
                });
            }
            0x20..=0x3F => self.write_sound(address, value, clock),
            0x40..=0x43 | 0x44 | 0x50 => {
                self.play_sound(clock);
                match address {
                    0x44 => self.sound.panning = value,
                    0x50 => self.sound.stereo = value,
                    _ => self.sound.attenuation[usize::from(address & 3)] = value,
                }
                self.sound.set_level(&mut self.synth, clock);
            }
            0x80 => {
                self.settle(clock);
                self.irq &= !value;
                self.interrupted_at(clock);
            }
            0x81 => {
                self.settle(clock);
                self.irq |= value;
                self.interrupted_at(clock);
            }
            0x87 => {
                let data = self.port & CART_DATA != 0;
                self.address.strobe(value & CART_STROBE != 0, data);
                self.update_eeprom();
            }
            0x8A => {
                self.port_direction = value;
                self.update_eeprom();
            }
            0x8B => {
                self.port = value;
                self.update_eeprom();
            }
            0x8C | 0x8D => {
                self.settle(clock);
                if address == 0x8C {
                    self.uart.set_control(value);
                } else {
                    self.uart.write(value);
                }
                self.reschedule();
                self.interrupted_at(clock);
            }
            0x90 => self.suzy_done = false,
            0x91 => self.sleep(clock),
            0x92 => self.video.control = value,
            0x94 => self.video.address = self.video.address & 0xFF00 | u16::from(value),
            0x95 => self.video.address = self.video.address & 0x00FF | u16::from(value) << 8,
            _ => {}
        }
        clock
    }

    fn set_second_control(&mut self, index: usize, value: u8, clock: i64) {
        self.timers.set_done(index, value & DONE != 0);
        if value & BORROW_IN == 0 {
            return;
        }
        let borrowed = self.timers.clock_by_hand(index);
        for timer in 0..SOUND {
            if borrowed & 1 << timer != 0 {
                self.irq |= self.timers.interrupt(timer);
            }
        }
        for channel in 0..CHANNELS {
            if borrowed & 1 << (SOUND + channel) != 0 {
                self.sound.clock_by_hand(&mut self.synth, clock, channel);
            }
        }
    }

    fn write_sound(&mut self, address: u8, value: u8, clock: i64) {
        let index = usize::from(address >> 3 & 3);
        let timer = SOUND + index;
        let part = address & 7;
        if matches!(part, 4..=6) {
            self.change_timers(clock, |bus| match part {
                4 => bus.timers.counters[timer].backup = value,
                5 => {
                    bus.sound.channels[index].control = value;
                    bus.timers.set_control(timer, value);
                }
                _ => bus.timers.set_count(timer, value),
            });
            return;
        }
        if part == 7 {
            self.change_timers(clock, |bus| {
                let shift = &mut bus.sound.channels[index].shift;
                *shift = *shift & 0x0FF | u16::from(value >> 4) << 8;
                bus.set_second_control(timer, value, clock);
            });
            return;
        }
        self.play_sound(clock);
        let channel = &mut self.sound.channels[index];
        match part {
            0 => channel.volume = value,
            1 => channel.feedback = value,
            2 => {
                channel.set_output(value);
                self.sound.set_level(&mut self.synth, clock);
            }
            _ => channel.shift = channel.shift & 0xF00 | u16::from(value),
        }
    }

    /// The processor hands the bus to Suzy, unless there is a reason to go on.
    fn sleep(&mut self, clock: i64) {
        self.settle(clock);
        self.interrupted_at(clock);
        let suzy = &self.suzy;
        if suzy.engine.busy && suzy.bus_enabled && !self.suzy_done && self.irq == 0 {
            self.sleeping = true;
            self.deadline = clock;
        }
    }

    /// The level on the cartridge's extra line, whoever drives it.
    fn audin(&self) -> bool {
        if self.port_direction & AUDIN != 0 {
            self.port & AUDIN != 0
        } else {
            self.eeprom.as_ref().is_some_and(|chip| chip.output)
        }
    }

    /// The counter or the port changed, which the EEPROM on the cartridge is wired to.
    pub(crate) fn update_eeprom(&mut self) {
        let data = self.port_direction & self.port & AUDIN != 0;
        if let Some(chip) = &mut self.eeprom {
            chip.set_lines(self.address.count, data);
        }
    }

    pub(crate) fn cartridge_bank(&self) -> bool {
        self.port_direction & self.port & AUDIN != 0
    }
}
