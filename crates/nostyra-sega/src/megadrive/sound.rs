//! The Z80 with its memory, and the two sound chips.
//!
//! The Z80 runs behind the 68000 and catches up whenever that one touches something here,
//! and at the end of the frame. Its clock counts its own cycles from the same moment.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use super::memory::Memory16;
use crate::psg::{NoiseKind, Psg};
use crate::step_buffer::StepBuffer;
use crate::vdp::FRAME_INTERRUPT;
use crate::ym2612::Ym2612;
use crate::z80::{Z80Bus, Z80};

/// Master clocks per Z80 cycle.
pub const Z80_CYCLE: i32 = 15;
/// The frame interrupt lasts one line.
const INTERRUPT_START: i32 = FRAME_INTERRUPT / Z80_CYCLE;
const INTERRUPT_END: i32 = INTERRUPT_START + 228;
/// Cycles the Z80 waits for each access to the 68000's bus.
const BUS_WAIT: i32 = 3;

pub struct Sound {
    z80: Z80,
    chips: Chips,
}

/// Everything but the processor.
pub struct Chips {
    ram: Box<[u8; 0x2000]>,
    pub ym: Ym2612,
    pub psg: Psg,
    pub steps: StepBuffer,
    pub listening: bool,
    /// The 32 KiB of the 68000's memory that the Z80 sees.
    bank: u32,
    /// The 68000 wants the bus, or holds the Z80 in reset.
    requested: bool,
    in_reset: bool,
    /// The Z80 has used the 68000's work RAM in this frame, and in the last one.
    uses_work_ram: bool,
    used_work_ram: bool,
}

state_fields!(Chips: bank, requested, in_reset, used_work_ram);

impl Sound {
    pub fn new(steps: StepBuffer) -> Self {
        Self {
            z80: Z80::new(),
            chips: Chips {
                ram: Box::new([0; 0x2000]),
                ym: Ym2612::new(),
                psg: Psg::new(NoiseKind::Sega),
                steps,
                listening: true,
                bank: 0,
                requested: false,
                in_reset: true,
                uses_work_ram: false,
                used_work_ram: false,
            },
        }
    }

    pub fn reset(&mut self) {
        self.z80.reset();
        self.chips.ym.reset();
        self.chips.psg.reset();
        self.chips.bank = 0;
        self.chips.requested = false;
        self.chips.in_reset = true;
    }

    pub fn chips(&mut self) -> &mut Chips {
        &mut self.chips
    }

    /// Lets the Z80 run up to a master clock.
    pub fn catch_up(&mut self, memory: &mut Memory16, now: i32) {
        let until = now / Z80_CYCLE;
        if self.chips.requested || self.chips.in_reset {
            self.z80.clock = self.z80.clock.max(until);
            return;
        }
        for (end, irq) in [
            (INTERRUPT_START, false),
            (INTERRUPT_END, true),
            (i32::MAX, false),
        ] {
            let end = end.min(until);
            if self.z80.clock < end {
                let mut bus = SoundBus {
                    chips: &mut self.chips,
                    memory,
                    irq,
                    wait: 0,
                    changed: false,
                    limit: i32::MAX,
                };
                self.z80.run(&mut bus, end);
            }
        }
    }

    /// Ends a frame of so many master clocks.
    pub fn end_frame(&mut self, memory: &mut Memory16, clocks: i32) {
        self.catch_up(memory, clocks);
        let chips = &mut self.chips;
        chips.ym.run(clocks, chips.listening);
        chips.run_psg(clocks / Z80_CYCLE);
        self.z80.rebase(clocks / Z80_CYCLE);
        chips.psg.rebase(clocks / Z80_CYCLE);
        chips.ym.rebase(clocks);
        chips.used_work_ram = std::mem::take(&mut chips.uses_work_ram);
    }

    /// Whether both processors work on the same memory. Then none of them may run far ahead;
    /// the 68000 does not look for the other one at every access to its RAM.
    pub fn shares_work_ram(&self) -> bool {
        self.chips.uses_work_ram || self.chips.used_work_ram
    }

    /// Whether the 68000 can use the Z80's bus.
    pub fn bus_is_free(&self) -> bool {
        self.chips.requested && !self.chips.in_reset
    }

    pub fn request_bus(&mut self, on: bool, memory: &mut Memory16, now: i32) {
        self.catch_up(memory, now);
        self.chips.requested = on;
    }

    pub fn set_reset(&mut self, on: bool, memory: &mut Memory16, now: i32) {
        self.catch_up(memory, now);
        if on && !self.chips.in_reset {
            self.z80.reset();
            self.chips.ym.run(now, self.chips.listening);
            self.chips.ym.reset();
        }
        self.chips.in_reset = on;
    }

    pub fn write_psg(&mut self, value: u8, memory: &mut Memory16, now: i32) {
        self.catch_up(memory, now);
        self.chips.write_psg(value, now / Z80_CYCLE);
    }

    /// `None` if nothing answers.
    pub fn read_from_68k(&mut self, address: u16, now: i32) -> Option<u8> {
        if !self.bus_is_free() {
            return None;
        }
        Some(match address & 0x7FFF {
            address @ 0..0x4000 => self.chips.ram[usize::from(address & 0x1FFF)],
            0x4000..0x6000 => self.chips.read_ym(now),
            0x7F00..0x8000 => return None,
            _ => 0xFF,
        })
    }

    pub fn write_from_68k(&mut self, address: u16, value: u8, memory: &mut Memory16, now: i32) {
        // Programs forget to ask for the bus; the write then goes nowhere.
        if !self.bus_is_free() {
            return;
        }
        self.catch_up(memory, now);
        self.chips.write_low(address & 0x7FFF, value, now);
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, now: i32) {
        codec.field("z80", &mut self.z80);
        let chips = &mut self.chips;
        codec.bytes(&mut chips.ram[..]);
        StateItem::sync(chips, codec);
        chips.psg.sync(codec, now / Z80_CYCLE);
        chips.ym.sync(codec, now);
        if codec.is_loading() {
            chips.bank &= 0xFF_8000;
            let now = now / Z80_CYCLE;
            self.z80.clock = self.z80.clock.clamp(-0x1000, now + 0x1000);
            self.z80.mode = self.z80.mode.min(2);
        }
    }
}

impl Chips {
    fn run_psg(&mut self, now: i32) {
        self.psg.run(now, self.listening.then_some(&mut self.steps));
    }

    fn write_psg(&mut self, value: u8, now: i32) {
        self.psg
            .write(value, now, self.listening.then_some(&mut self.steps));
    }

    fn read_ym(&mut self, now: i32) -> u8 {
        self.ym.status(now, self.listening)
    }

    /// The lower half of the Z80's address space. The time is in master clocks.
    fn write_low(&mut self, address: u16, value: u8, now: i32) -> bool {
        match address {
            0..0x4000 => {
                let cell = &mut self.ram[usize::from(address & 0x1FFF)];
                return std::mem::replace(cell, value) != value;
            }
            0x4000..0x6000 => {
                self.ym.write(address as u8 & 3, value, now, self.listening);
            }
            0x6000..0x6100 => {
                self.bank = self.bank >> 1 & 0x7F_8000 | u32::from(value & 1) << 23;
            }
            0x7F10..0x7F18 if address & 1 != 0 => self.write_psg(value, now / Z80_CYCLE),
            _ => {}
        }
        true
    }
}

struct SoundBus<'a> {
    chips: &'a mut Chips,
    memory: &'a mut Memory16,
    irq: bool,
    wait: i32,
    changed: bool,
    limit: i32,
}

impl SoundBus<'_> {
    #[cold]
    fn read_other(&mut self, address: u16, now: i32) -> u8 {
        match address {
            0x4000..0x6000 => {
                let value = self.chips.read_ym(now * Z80_CYCLE);
                let stable = self.chips.ym.status_stable_until(now * Z80_CYCLE);
                self.limit = self.limit.min(stable / Z80_CYCLE);
                value
            }
            0x8000.. => {
                self.wait += BUS_WAIT;
                let address = self.chips.bank | u32::from(address & 0x7FFF);
                // The 68000 may change its memory while the Z80 lags behind.
                let work_ram = Memory16::is_ram(address);
                self.changed |= work_ram;
                self.chips.uses_work_ram |= work_ram;
                self.memory.read8(address).unwrap_or_else(|| {
                    if address < 0x80_0000 {
                        self.memory.read_cartridge8(address)
                    } else {
                        0xFF
                    }
                })
            }
            _ => 0xFF,
        }
    }
}

impl Z80Bus for SoundBus<'_> {
    #[inline]
    fn read(&mut self, address: u16, now: i32) -> u8 {
        if address < 0x4000 {
            self.chips.ram[usize::from(address & 0x1FFF)]
        } else {
            self.read_other(address, now)
        }
    }

    fn peek(&self, address: u16) -> Option<u8> {
        (address < 0x4000).then(|| self.chips.ram[usize::from(address & 0x1FFF)])
    }

    #[inline]
    fn write(&mut self, address: u16, value: u8, now: i32) {
        if address < 0x8000 {
            self.changed |= self.chips.write_low(address, value, now * Z80_CYCLE);
            return;
        }
        self.changed = true;
        self.wait += BUS_WAIT;
        let address = self.chips.bank | u32::from(address & 0x7FFF);
        if Memory16::is_ram(address) {
            self.chips.uses_work_ram = true;
            self.memory.write_ram8(address, value);
        } else if address & 0xFF_FFF9 == 0xC0_0011 {
            self.chips.write_psg(value, now);
        } else if address < 0x80_0000 {
            self.memory.write_cartridge8(address, value);
        }
    }

    fn input(&mut self, _: u16, _: i32) -> u8 {
        0xFF
    }

    fn output(&mut self, _: u16, _: u8, _: i32) {}

    #[inline]
    fn irq(&self) -> bool {
        self.irq
    }

    #[inline]
    fn take_wait(&mut self) -> i32 {
        std::mem::take(&mut self.wait)
    }

    fn start_watch(&mut self) {
        self.changed = false;
        self.limit = i32::MAX;
    }

    fn stable_until(&self) -> Option<i32> {
        (!self.changed).then_some(self.limit)
    }
}
