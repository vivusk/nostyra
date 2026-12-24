//! What the 68000 sees.

use super::clock::RefreshClock;
use super::memory::Memory16;
use super::pads::{Players, Port};
use super::sound::Sound;
use crate::m68k::{M68kBus, Time, CYCLE};
use crate::svp::Svp;
use crate::vdp::{Request, Vdp};

/// Everything around the processor.
pub struct Bus {
    pub memory: Memory16,
    pub vdp: Vdp,
    pub sound: Sound,
    pub ports: [Port; 3],
    pub players: Players,
    /// The chip in Virtua Racing's cartridge.
    pub svp: Option<Box<Svp>>,
    pub clock: RefreshClock,
    /// Register A10001.
    pub version: u8,

    /// See [`M68kBus::stable_until`].
    changed: bool,
    limit: i32,
}

impl Bus {
    pub fn new(
        memory: Memory16,
        vdp: Vdp,
        sound: Sound,
        svp: Option<Box<Svp>>,
        version: u8,
    ) -> Self {
        Self {
            memory,
            vdp,
            sound,
            ports: Default::default(),
            players: Players::default(),
            svp,
            clock: RefreshClock::default(),
            version,
            changed: false,
            limit: i32::MAX,
        }
    }

    fn read_io(&mut self, address: u32, now: i32) -> u8 {
        let register = address >> 1 & 0xF;
        match register {
            0 => self.version,
            1..=3 => {
                let port = register as usize - 1;
                // A controller may forget its step after a while.
                self.changed |= port < 2;
                let other = self.ports[1].read(&self.players, 0, now);
                self.ports[port].read(&self.players, other, now)
            }
            4..=6 => self.ports[register as usize - 4].direction(),
            7 | 10 | 13 => 0xFF,
            9 | 12 | 15 => self.ports[register as usize / 3 - 3].serial(),
            _ => 0,
        }
    }

    fn write_io(&mut self, address: u32, value: u8, now: i32) {
        let register = address as usize >> 1 & 0xF;
        match register {
            1..=3 => self.ports[register - 1].write_data(value, now),
            4..=6 => self.ports[register - 4].write_direction(value, now),
            9 | 12 | 15 => self.ports[register / 3 - 3].write_serial(value),
            _ => {}
        }
    }

    /// Where no device answers, the bus still holds the word that the processor fetched
    /// last, which is the one behind the instruction.
    fn left_over(&self, pc: u32) -> u16 {
        self.memory.read16(pc & 0xFF_FFFE).unwrap_or(0xFFFF)
    }

    fn read_device8(&mut self, address: u32, now: i32, pc: u32) -> u8 {
        if let Some(word) = self.read_svp(address, now) {
            return word.to_be_bytes()[address as usize & 1];
        }
        let left_over = |bus: &Self| bus.left_over(pc).to_be_bytes()[address as usize & 1];
        match address >> 16 & 0xFF {
            0..0x80 if self.memory.is_j_cart(address) => {
                let pads = self.players.j_cart(self.memory.j_cart_line());
                self.memory.read_cartridge8(address) | pads[address as usize & 1]
            }
            0..0x40 => self.memory.read_cartridge8(address),
            0xA0 => {
                self.changed = true;
                (self.sound.read_from_68k(address as u16, now)).unwrap_or_else(|| left_over(self))
            }
            0xA1 => match address & 0xFF00 {
                0x0000 if address & 0xE0 == 0 => self.read_io(address, now),
                0x1100 if address & 1 == 0 => {
                    self.changed = true;
                    left_over(self) & 0xFE | u8::from(!self.sound.bus_is_free())
                }
                _ => left_over(self),
            },
            0xC0..0xE0 => {
                let word = self.read_vdp(address, now, pc);
                word.to_be_bytes()[address as usize & 1]
            }
            _ => left_over(self),
        }
    }

    fn read_svp(&mut self, address: u32, now: i32) -> Option<u16> {
        let svp = self.svp.as_mut().filter(|_| Svp::is_at(address))?;
        self.changed = true;
        Some(svp.read(address, now))
    }

    fn read_device16(&mut self, address: u32, now: i32, pc: u32) -> u16 {
        if let Some(word) = self.read_svp(address, now) {
            return word;
        }
        match address >> 16 & 0xFF {
            0xC0..0xE0 => self.read_vdp(address, now, pc),
            0xA0 => {
                self.changed = true;
                (self.sound.read_from_68k(address as u16, now))
                    .map_or_else(|| self.left_over(pc), |byte| u16::from(byte) * 0x101)
            }
            0xA1 if address & 0xFFE0 == 0 => u16::from(self.read_io(address, now)) * 0x101,
            _ => {
                let high = self.read_device8(address & !1, now, pc);
                u16::from_be_bytes([high, self.read_device8(address | 1, now, pc)])
            }
        }
    }

    fn read_vdp(&mut self, address: u32, now: i32, pc: u32) -> u16 {
        if address & 0x07_00E0 != 0 {
            return self.left_over(pc);
        }
        match address & 0x1C {
            0x00 => {
                self.changed = true;
                self.vdp.read_data(now)
            }
            0x04 => {
                let flags = self.vdp.has_flags();
                let status = self.vdp.read_status(now);
                self.changed |= flags;
                self.limit = self.limit.min(self.vdp.status_stable(now));
                status | self.left_over(pc) & 0xFC00
            }
            0x08 | 0x0C => {
                self.limit = self.limit.min(now + 1);
                self.vdp.read_position(now)
            }
            _ => self.left_over(pc),
        }
    }

    fn write_device8(&mut self, address: u32, value: u8, time: &mut Time) {
        self.changed = true;
        let now = self.clock.now(time.clock);
        if let Some(svp) = self.svp.as_mut().filter(|_| Svp::is_at(address)) {
            return svp.write8(address, value, now);
        }
        match address >> 16 & 0xFF {
            0..0x80 => {
                self.sound.catch_up(&mut self.memory, now);
                self.memory.write_cartridge8(address, value);
            }
            0xA0 => self
                .sound
                .write_from_68k(address as u16, value, &mut self.memory, now),
            0xA1 => match address & 0xFF00 {
                0x0000 if address & 1 != 0 => self.write_io(address, value, now),
                0x1100 if address & 1 == 0 => {
                    self.sound
                        .request_bus(value & 1 != 0, &mut self.memory, now);
                }
                0x1200 if address & 1 == 0 => {
                    self.sound.set_reset(value & 1 == 0, &mut self.memory, now);
                }
                0x3000 => {
                    // Until now the Z80 has seen the old bank.
                    self.sound.catch_up(&mut self.memory, now);
                    self.memory.write_control(address, value);
                }
                _ => {}
            },
            0xC0..0xE0 if address & 0x1C == 0x10 => {
                if address & 1 != 0 {
                    self.sound.write_psg(value, &mut self.memory, now);
                }
            }
            0xC0..0xE0 => self.write_vdp(address, u16::from(value) * 0x101, time),
            _ => {}
        }
    }

    fn write_device16(&mut self, address: u32, value: u16, time: &mut Time) {
        let [high, low] = value.to_be_bytes();
        if let Some(svp) = self.svp.as_mut().filter(|_| Svp::is_at(address)) {
            self.changed = true;
            return svp.write(address, value, self.clock.now(time.clock));
        }
        match address >> 16 & 0xFF {
            0xC0..0xE0 if address & 0x1C != 0x10 => {
                self.changed = true;
                self.write_vdp(address, value, time);
            }
            // The sound processor's bus is eight bits wide.
            0xA0 => self.write_device8(address & !1, high, time),
            _ => {
                self.write_device8(address & !1, high, time);
                self.write_device8(address | 1, low, time);
            }
        }
    }

    fn write_vdp(&mut self, address: u32, value: u16, time: &mut Time) {
        let now = self.clock.now(time.clock);
        match address & 0x1C {
            0x00 => {
                let done = self.vdp.write_data(value, now);
                self.clock.wait_until(time, done);
            }
            0x04 => match self.vdp.write_control(value, now) {
                Request::Nothing => {}
                Request::CheckInterrupts => time.until = time.clock,
                Request::Copy => self.copy_to_vdp(time),
            },
            _ => {}
        }
    }

    /// The processor stands still while the VDP reads from its bus.
    fn copy_to_vdp(&mut self, time: &mut Time) {
        let mut now = self.clock.now(time.clock);
        if let Some(svp) = &mut self.svp {
            svp.catch_up(now);
        }
        loop {
            let chunk = self.vdp.next_chunk(now);
            now = chunk.until;
            let memory = &self.memory;
            let words = (0..chunk.words).map(|at| {
                // The source stays within 128 KiB.
                let mut word = chunk.source & !0xFFFF | (chunk.source + at) & 0xFFFF;
                if let Some(svp) = self.svp.as_ref().filter(|_| word < 0x20_0000) {
                    // Everything on the cartridge comes one word late.
                    word = word.wrapping_sub(1);
                    if Svp::is_at(word << 1) {
                        return svp.memory(word << 1);
                    }
                }
                memory.read16(word << 1).unwrap_or_else(|| {
                    let high = memory.read_cartridge8(word << 1);
                    u16::from_be_bytes([high, memory.read_cartridge8(word << 1 | 1)])
                })
            });
            if !self.vdp.store_chunk(words) {
                break;
            }
        }
        self.clock.wait_until(time, now);
    }
}

/// An access to the sound processor's side takes one cycle longer.
fn wait_states(address: u32) -> i32 {
    i32::from(address >> 16 & 0xFF == 0xA0) * CYCLE
}

impl M68kBus for Bus {
    #[inline]
    fn fetch(&mut self, address: u32, time: &mut Time) -> u16 {
        self.read16(address, time)
    }

    #[inline]
    fn read8(&mut self, address: u32, time: &mut Time) -> u8 {
        match self.memory.read8(address) {
            Some(value) => value,
            None => {
                let now = self.clock.now(time.clock);
                time.clock += wait_states(address);
                self.read_device8(address & 0xFF_FFFF, now, time.pc)
            }
        }
    }

    #[inline]
    fn read16(&mut self, address: u32, time: &mut Time) -> u16 {
        match self.memory.read16(address) {
            Some(value) => value,
            None => {
                let now = self.clock.now(time.clock);
                time.clock += wait_states(address);
                self.read_device16(address & 0xFF_FFFE, now, time.pc)
            }
        }
    }

    #[inline]
    fn write8(&mut self, address: u32, value: u8, time: &mut Time) {
        if Memory16::is_ram(address) {
            self.changed |= self.memory.write_ram8(address, value);
        } else {
            self.write_device8(address & 0xFF_FFFF, value, time);
            time.clock += wait_states(address);
        }
    }

    #[inline]
    fn write16(&mut self, address: u32, value: u16, time: &mut Time) {
        if Memory16::is_ram(address) {
            self.changed |= self.memory.write_ram16(address, value);
        } else {
            self.write_device16(address & 0xFF_FFFE, value, time);
            time.clock += wait_states(address);
        }
    }

    fn interrupt_level(&self) -> u8 {
        self.vdp.interrupt_level()
    }

    fn interrupt_taken(&mut self, level: u8) {
        self.vdp.interrupt_taken(level);
    }

    fn start_watch(&mut self) {
        self.changed = false;
        self.limit = i32::MAX;
    }

    fn stable_until(&self) -> Option<i32> {
        (!self.changed).then(|| self.clock.processor(self.limit))
    }
}
