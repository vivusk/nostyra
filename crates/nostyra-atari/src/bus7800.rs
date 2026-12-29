//! What the 7800's processor sees.
//!
//! Its clock is a quarter of the picture chip's, but accesses to TIA and RIOT take half a
//! cycle longer and the picture chip stops it at any time. All that goes into `offset`, the
//! difference between four times the processor's clock and the time.

use nostyra_cpu_6502::{Bus as CpuBus, Cpu};

use crate::cart7800::Memory;
use crate::controls7800::Controls;
use crate::idle_loop::IdleLoop;
use crate::maria::{Maria, LINE};
use crate::pokey::Pokey;
use crate::riot::Timer;
use crate::synth::{Source, Synth};
use crate::tia_sound::TiaSound;

/// Clocks per cycle of the processor.
const CYCLE: i32 = 4;
/// Clocks that an access to TIA or RIOT takes longer.
const SLOW: i32 = 2;
/// No sound chip is there: other registers are.
const NOWHERE: u16 = 0;

pub struct Bus {
    pub memory: Memory,
    pub maria: Maria,
    pub tia: TiaSound,
    pub pokey: Pokey,
    /// Address of the cartridge's sound chip.
    pokey_at: u16,
    pub synth: Synth,
    pub timer: Timer,
    /// Clocks that the timer's count is behind the time.
    pub timer_phase: i32,
    pub riot_ram: [u8; 0x80],
    pub controls: Controls,
    pub idle: IdleLoop,
    /// Time at processor clock 0.
    offset: i32,
    /// The processor stops at this time, which is this clock.
    stop_at: i32,
    deadline: i32,
    /// When the frame's first part without a picture ends, and the second begins.
    pub blank: [i32; 2],
}

impl Bus {
    pub fn new(memory: Memory, clock_hz: f64) -> Self {
        let pokey_at = memory.layout.pokey.unwrap_or(NOWHERE);
        Self {
            memory,
            maria: Maria::new(),
            tia: TiaSound::default(),
            pokey: Pokey::default(),
            pokey_at,
            synth: Synth::new(clock_hz),
            timer: Timer::default(),
            timer_phase: 0,
            riot_ram: [0; 0x80],
            controls: Controls::default(),
            idle: IdleLoop::default(),
            offset: 0,
            stop_at: 0,
            deadline: 0,
            blank: [0; 2],
        }
    }

    #[inline(always)]
    pub fn time(&self, clock: i32) -> i32 {
        clock * CYCLE + self.offset
    }

    pub fn stop_at(&mut self, time: i32) {
        self.stop_at = time;
        self.set_offset(self.offset);
    }

    #[inline(always)]
    fn set_offset(&mut self, offset: i32) {
        self.offset = offset;
        self.deadline = (self.stop_at - offset + CYCLE - 1) >> 2;
    }

    /// The processor does nothing until `time`. Returns its clock then.
    pub fn wait_until(&mut self, time: i32, clock: i32) -> i32 {
        let left = time - self.time(clock);
        self.set_offset(self.offset + left % CYCLE);
        clock + left / CYCLE
    }

    /// Makes `time` the time at clock 0.
    pub fn restart_clock(&mut self, time: i32) {
        self.set_offset(time);
    }

    fn riot_clock(&self, time: i32) -> i32 {
        (time + self.timer_phase) >> 2
    }

    pub fn has_pokey(&self) -> bool {
        self.pokey_at != NOWHERE
    }

    #[inline(always)]
    fn is_pokey(&self, address: u16) -> bool {
        address & 0xFFF0 == self.pokey_at || address & 0xFF00 == 0x4000 && self.pokey_at == 0x4000
    }

    /// The registers of all chips, and the RAM between them.
    fn read_register(&mut self, address: u16, clock: i32) -> u8 {
        let low = address & 0xFF;
        match address >> 8 {
            0 | 1 if low >= 0x40 => *self.memory.low_ram(address),
            0..=3 if low < 0x20 => {
                self.set_offset(self.offset + SLOW);
                self.idle.dirty = true;
                match low & 0xF {
                    pin @ 8..=0xD => self.controls.input(pin - 8),
                    _ => 0,
                }
            }
            0..=3 if low < 0x40 => {
                if low == 0x28 {
                    self.read_status(clock)
                } else {
                    0
                }
            }
            2 | 3 if low >= 0x80 => self.read_riot(address, clock),
            4 | 5 if low >= 0x80 => {
                self.set_offset(self.offset + SLOW);
                self.riot_ram[usize::from(low & 0x7F)]
            }
            _ if self.is_pokey(address) => {
                self.idle.dirty = true;
                self.pokey.read(address, self.time(clock))
            }
            _ => 0,
        }
    }

    /// MSTAT: whether there is no picture now.
    fn read_status(&mut self, clock: i32) -> u8 {
        let time = self.time(clock);
        let [ends, begins] = self.blank;
        if time < ends {
            self.idle.read_until(ends);
        } else if time < begins {
            self.idle.read_until(begins);
        }
        u8::from(time < ends || time >= begins) << 7
    }

    fn read_riot(&mut self, address: u16, clock: i32) -> u8 {
        self.set_offset(self.offset + SLOW);
        let riot_clock = self.riot_clock(self.time(clock));
        match address & 7 {
            4 | 6 => {
                let until = self.timer.changes_after(riot_clock);
                self.idle.read_until(until * CYCLE - self.timer_phase);
                self.timer.read(riot_clock)
            }
            5 | 7 => {
                self.idle.dirty = true;
                u8::from(self.timer.flag(riot_clock)) << 7
            }
            port => self.controls.port(port),
        }
    }

    fn write_register(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        let low = address & 0xFF;
        match address >> 8 {
            0 | 1 if low >= 0x40 => *self.memory.low_ram(address) = value,
            0..=3 if low < 0x20 => {
                self.set_offset(self.offset + SLOW);
                if let 0x15..=0x1A = low {
                    let time = self.time(clock);
                    self.tia
                        .write(usize::from(low) - 0x15, value, time, &mut self.synth);
                }
            }
            0..=3 if low < 0x40 => {
                let time = self.time(clock);
                if low == 0x24 {
                    return self.wait_until((time / LINE + 1) * LINE, clock);
                }
                self.maria.write(low, value, time);
            }
            2 | 3 if low >= 0x80 => {
                self.set_offset(self.offset + SLOW);
                if address & 0x14 == 0x14 {
                    let clock = self.riot_clock(self.time(clock));
                    self.timer.write(address, value, clock);
                } else if address & 4 == 0 {
                    self.controls.write_port(address & 3, value);
                }
            }
            4 | 5 if low >= 0x80 => {
                self.set_offset(self.offset + SLOW);
                self.riot_ram[usize::from(low & 0x7F)] = value;
            }
            _ if self.is_pokey(address) => {
                let time = self.time(clock);
                self.pokey.write(address, value, time, &mut self.synth);
            }
            _ => {}
        }
        clock
    }

    /// Tells the output what POKEY is at, which it may have missed: it hears nothing while it
    /// is muted or a state is loaded. TIA says so itself in every line.
    pub fn begin_frame(&mut self) {
        self.synth.set(Source::Pokey, 0, self.pokey.level);
    }

    /// Everything up to `clocks` is over; time starts again there.
    pub fn finish_frame(&mut self, clocks: i32) {
        self.tia.run_to(clocks, &mut self.synth);
        self.tia.finish_frame(clocks);
        if self.has_pokey() {
            self.pokey.run_to(clocks, &mut self.synth);
        }
        self.pokey.finish_frame(clocks);
        self.synth.finish_frame(clocks);
        self.timer.rebase((clocks + self.timer_phase) / CYCLE);
        self.timer_phase = (clocks + self.timer_phase) % CYCLE;
        self.memory.finish_frame();
        self.show_registers();
    }

    /// Puts the registers and RIOT's RAM into the view for achievements, as ProSystem has them:
    /// what the program would read, and of MARIA what was written last. The timer is left out.
    fn show_registers(&mut self) {
        let maria = &self.maria;
        let [zones_low, zones_high] = maria.zones.to_le_bytes();
        let view = self.memory.view();
        for pin in 0..6 {
            view[0x08 + usize::from(pin)] = self.controls.input(pin);
        }
        view[0x20..0x40].copy_from_slice(&maria.colors);
        // MSTAT: a frame ends after its picture.
        view[0x28] = 0x80;
        view[0x2C] = zones_high;
        view[0x30] = zones_low;
        view[0x34] = maria.zone.characters;
        view[0x3C] = maria.zone.control;
        for port in 0..4 {
            view[0x280 + usize::from(port)] = self.controls.port(port);
        }
        view[0x480..0x500].copy_from_slice(&self.riot_ram);
    }
}

impl CpuBus for Bus {
    const DECIMAL: bool = true;

    #[inline(always)]
    fn deadline(&self) -> i32 {
        self.deadline
    }

    #[inline(always)]
    fn code(&mut self, pc: u16) -> u32 {
        self.memory.read_four(pc)
    }

    #[inline(always)]
    fn read(&mut self, address: u16, clock: i32) -> u8 {
        if address < 0x1800 || address >> 8 == self.pokey_at >> 8 {
            return self.read_register(address, clock);
        }
        self.memory.read(address)
    }

    #[inline(always)]
    fn write(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        self.idle.dirty = true;
        if address < 0x1800 || address >> 8 == self.pokey_at >> 8 {
            return self.write_register(address, value, clock);
        }
        self.memory.write(address, value);
        clock
    }

    #[inline(always)]
    fn read_zero_page(&mut self, address: u8, clock: i32) -> u8 {
        if address >= 0x40 {
            *self.memory.low_ram(address.into())
        } else {
            self.read_register(address.into(), clock)
        }
    }

    #[inline(always)]
    fn write_zero_page(&mut self, address: u8, value: u8, clock: i32) -> i32 {
        self.idle.dirty = true;
        if address >= 0x40 {
            *self.memory.low_ram(address.into()) = value;
            clock
        } else {
            self.write_register(address.into(), value, clock)
        }
    }

    /// WSYNC stops the processor only at the read after the second write.
    #[inline(always)]
    fn dummy_write(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        if address & 0xFCFF == 0x24 {
            clock
        } else {
            self.write(address, value, clock)
        }
    }

    #[inline(always)]
    fn jumped_back(&mut self, cpu: Cpu, clock: i32) -> i32 {
        let time = self.time(clock);
        let later = self.idle.jumped_back(cpu, time, self.stop_at);
        if later == time {
            clock
        } else {
            self.wait_until(later, clock)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart7800::header::parse;

    fn bus() -> Bus {
        let file = vec![0; 0xC000];
        let (rom, layout) = parse(&file).unwrap();
        Bus::new(Memory::new(rom, layout), 7_159_090.0)
    }

    #[test]
    fn the_older_chips_slow_the_processor_down() {
        for (address, longer) in [
            (0x08, 2),
            (0x15, 2),
            (0x280, 2),
            (0x284, 2),
            (0x480, 2),
            (0x20, 0),
            (0x28, 0),
            (0x40, 0),
            (0x1800, 0),
            (0xF000, 0),
        ] {
            let mut bus = bus();
            bus.read(address, 10);
            assert_eq!(bus.time(10), 40 + longer, "reading {address:X}");
            bus.write(address, 0, 10);
            assert_eq!(bus.time(10), 40 + 2 * longer, "writing {address:X}");
        }
    }

    #[test]
    fn achievements_see_the_registers() {
        let mut bus = bus();
        for (address, value) in [
            (0x21, 0x48), // A colour,
            (0x2C, 0x18), // the list of zones,
            (0x30, 0x10),
            (0x34, 0xA0), // the characters
            (0x3C, 0x40), // and CTRL.
            (0x281, 0x0F),
            (0x280, 0x05),
            (0x485, 7),
        ] {
            bus.write(address, value, 0);
        }
        bus.controls.pads[0] = 1; // The first player holds the button.
        bus.finish_frame(263 * LINE);
        let view = bus.memory.view();
        assert_eq!(view[0x08..0x0E], [0, 0, 0, 0, 0, 0x80]);
        assert_eq!(
            [0x21, 0x28, 0x2C, 0x30, 0x34, 0x3C].map(|at| view[at]),
            [0x48, 0x80, 0x18, 0x10, 0xA0, 0x40]
        );
        assert_eq!(view[0x280..0x284], [0xF5, 0x0F, 0xFF, 0]);
        assert_eq!(view[0x485], 7);
        // RAM and what the program reads are as before.
        assert_eq!(view[0x40..0x100], [0; 0xC0]);
        assert_eq!(bus.read(0x0C, 0), 0);
    }

    #[test]
    fn waiting_for_the_line_ends_where_it_begins() {
        let mut bus = bus();
        for (time, line) in [(0, 1), (450, 1), (460, 2)] {
            bus.restart_clock(time);
            let clock = bus.write(0x24, 0, 0);
            assert_eq!(bus.time(clock), line * LINE);
        }
    }

    #[test]
    fn the_timer_counts_the_processors_cycles() {
        let mut bus = bus();
        bus.write(0x296, 10, 0);
        assert_eq!(bus.read(0x284, 60), 9);
        assert_eq!(bus.read(0x284, 70), 8);
        assert_eq!(bus.read(0x285, 600), 0);
        assert_eq!(bus.read(0x285, 700), 0x80);
    }
}
