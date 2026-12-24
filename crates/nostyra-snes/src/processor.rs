//! A 65816 processor on some bus.
//!
//! The console's main CPU and the SA-1 cartridge chip are the same processor core wired to
//! different memory, so the instruction set is written once over the `Bus` trait and
//! compiled for each.

use crate::cpu_registers::CpuRegisters;
use crate::idle_loop::{IdleLoop, LoopSteps};
use crate::memory_map::{MemoryMap, SLOW_PAGE};

/// What surrounds a processor: everything its memory map does not serve directly.
pub trait Bus: Sized {
    /// Clocks of one internal cycle.
    const INTERNAL: i32;

    /// Access time of an address outside the fast pages.
    fn slow_clocks(address: u32) -> i32;

    /// Reads any address without charging time.
    fn read(processor: &mut Processor<Self>, address: u32) -> u8;

    /// Writes any address without charging time.
    fn write(processor: &mut Processor<Self>, address: u32, value: u8);

    /// Reads a code byte; must not touch registers that react to reads.
    fn peek_code(processor: &mut Processor<Self>, address: u32) -> u8;

    /// Fetches an interrupt vector.
    fn read_vector(processor: &mut Processor<Self>, vector: u16) -> u16;

    /// The loop at `pc` waits for something only an interrupt or an event can change: may
    /// let events pass, as long as whole iterations go by.
    fn wait_across_events(_processor: &mut Processor<Self>, _steps: &LoopSteps) {}

    /// The loop that ends at `pc` read a register marked as `polled`: may skip iterations.
    fn skip_polling(_processor: &mut Processor<Self>) {}
}

pub struct Processor<B> {
    pub(crate) cpu: CpuRegisters,
    pub(crate) map: MemoryMap,
    pub(crate) idle: IdleLoop,
    /// Bytes of the current instruction not yet fetched, and their bus time.
    pub(crate) code: u32,
    pub(crate) code_clocks: i32,
    /// Current time in clocks; the owner decides where it counts from.
    pub(crate) clock: i32,
    /// `clock` value at which instructions must stop for the owner.
    pub(crate) next_event: i32,
    /// Halted by WAI until an interrupt.
    pub(crate) waiting: bool,
    /// Halted by STP until reset.
    pub(crate) stopped: bool,
    /// The vector being fetched belongs to a hardware interrupt, not to COP or BRK.
    pub(crate) taking_interrupt: bool,
    pub(crate) bus: B,
}

impl<B: Bus> Processor<B> {
    pub(crate) fn with_bus(map: MemoryMap, bus: B) -> Self {
        Self {
            cpu: CpuRegisters::default(),
            map,
            idle: IdleLoop::default(),
            code: 0,
            code_clocks: 0,
            clock: 0,
            next_event: 0,
            waiting: false,
            stopped: false,
            taking_interrupt: false,
            bus,
        }
    }

    /// Puts the registers in their power-on state; the program counter is the owner's job.
    pub(crate) fn reset_registers(&mut self) {
        self.cpu = CpuRegisters {
            s: 0x1FF,
            emulation: true,
            ..Default::default()
        };
        self.cpu.set_status(0x34);
        (self.waiting, self.stopped) = (false, false);
        self.idle.dirty = true;
    }

    /// Runs instructions up to `next_event`.
    #[inline(always)]
    pub(crate) fn run_to_event(&mut self) {
        while self.clock < self.next_event {
            match (self.cpu.m8, self.cpu.x8) {
                (true, true) => self.run_instructions::<true, true>(),
                (true, false) => self.run_instructions::<true, false>(),
                (false, true) => self.run_instructions::<false, true>(),
                (false, false) => self.run_instructions::<false, false>(),
            }
        }
    }

    /// Makes `run_to_event` return after the current instruction.
    pub(crate) fn request_event_check(&mut self) {
        self.next_event = i32::MIN;
        self.idle.dirty = true;
    }

    /// Takes a hardware interrupt through one of its two vectors.
    pub(crate) fn interrupt(&mut self, native: u16, emulation: u16) {
        self.waiting = false;
        self.clock += 2 * B::INTERNAL;
        let (vector, status) = if self.cpu.emulation {
            (emulation, self.cpu.status() & !0x10)
        } else {
            (native, self.cpu.status())
        };
        self.enter_interrupt(vector, status);
    }

    #[inline(always)]
    pub(crate) fn read8(&mut self, addr: u32) -> u8 {
        let page = self.map.read[(addr >> 12) as usize & 0xFFF];
        if page & SLOW_PAGE == 0 {
            self.clock += (page & 0xF) as i32;
            self.map.data[(page & 0xFF_F000 | addr & 0xFFF) as usize]
        } else {
            self.read_slow(addr)
        }
    }

    #[inline(always)]
    pub(crate) fn write8(&mut self, addr: u32, value: u8) {
        self.idle.dirty = true;
        let page = self.map.write[(addr >> 12) as usize & 0xFFF];
        if page & SLOW_PAGE == 0 {
            self.clock += (page & 0xF) as i32;
            self.map.data[(page & 0xFF_F000 | addr & 0xFFF) as usize] = value;
        } else {
            self.write_slow(addr, value);
        }
    }

    #[inline(always)]
    pub(crate) fn read16(&mut self, addr: u32) -> u16 {
        let page = self.map.read[(addr >> 12) as usize & 0xFFF];
        if page & SLOW_PAGE == 0 && addr & 0xFFF != 0xFFF {
            // Both bytes in one page: one lookup is enough.
            self.clock += 2 * (page & 0xF) as i32;
            let at = (page & 0xFF_F000 | addr & 0xFFF) as usize;
            if let Some(&[low, high]) = self.map.data.get(at..at + 2) {
                return u16::from_le_bytes([low, high]);
            }
        }
        let low = self.read8(addr);
        u16::from_le_bytes([low, self.read8(addr.wrapping_add(1))])
    }

    #[inline(always)]
    pub(crate) fn write16(&mut self, addr: u32, value: u16) {
        self.write8(addr, value as u8);
        self.write8(addr.wrapping_add(1), (value >> 8) as u8);
    }

    /// 16-bit read that wraps inside bank 0 (direct page, stack, vectors).
    #[inline(always)]
    pub(crate) fn read16_bank0(&mut self, addr: u16) -> u16 {
        let low = self.read8(u32::from(addr));
        u16::from_le_bytes([low, self.read8(u32::from(addr.wrapping_add(1)))])
    }

    /// Bus time of any address.
    pub(crate) fn bus_clocks(&self, addr: u32) -> i32 {
        let page = self.map.read[(addr >> 12) as usize & 0xFFF];
        if page & SLOW_PAGE == 0 {
            (page & 0xF) as i32
        } else {
            B::slow_clocks(addr)
        }
    }

    #[inline(never)]
    fn read_slow(&mut self, addr: u32) -> u8 {
        self.clock += B::slow_clocks(addr);
        B::read(self, addr)
    }

    #[inline(never)]
    fn write_slow(&mut self, addr: u32, value: u8) {
        self.clock += B::slow_clocks(addr);
        B::write(self, addr, value);
    }
}
