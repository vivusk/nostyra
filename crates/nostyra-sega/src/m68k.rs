//! The 68000, main processor of the Mega Drive.
//!
//! Every opcode has its own function in a table made at compile time (`table.rs`), so that
//! operand size and addressing mode cost nothing while running.
//!
//! Time is counted in the console's master clock, seven per processor cycle. An
//! instruction adds its cycles first and then does its work, so a device sees the time at
//! the end of the instruction. Not emulated: address errors, trace mode and the prefetch
//! queue, which only programs that rewrite the next instruction could notice.

mod address;
mod arithmetic;
mod bits;
mod control;
mod idle;
mod logic;
mod moves;
mod multiply;
mod shifts;
mod size;
mod table;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vector_tests;

use idle::IdleLoop;
use nostyra_core_kit::state_fields;

/// Master clocks per cycle.
pub const CYCLE: i32 = 7;

/// What devices can see of the processor.
#[derive(Clone, Copy, Default)]
pub struct Time {
    /// Behind what the instruction has read of itself so far.
    pub pc: u32,
    pub clock: i32,
    /// The processor stops after the instruction that reaches this. Devices lower it when
    /// something has to happen earlier.
    pub until: i32,
}

/// What the processor is connected to. Addresses have 24 bits; word accesses ignore the
/// lowest one. Devices make the processor wait by moving the clock.
pub trait M68kBus: 'static {
    fn fetch(&mut self, address: u32, time: &mut Time) -> u16;
    fn read8(&mut self, address: u32, time: &mut Time) -> u8;
    fn read16(&mut self, address: u32, time: &mut Time) -> u16;
    fn write8(&mut self, address: u32, value: u8, time: &mut Time);
    fn write16(&mut self, address: u32, value: u16, time: &mut Time);

    /// The interrupt level that devices ask for.
    fn interrupt_level(&self) -> u8;
    fn interrupt_taken(&mut self, level: u8);
    /// The RESET instruction.
    fn reset_devices(&mut self) {}

    /// See `Z80Bus`.
    fn start_watch(&mut self);
    fn stable_until(&self) -> Option<i32>;
}

/// The function of an opcode.
type Handler<BUS> = fn(&mut M68k, &mut BUS, u16);

/// Address register 7 within [`M68k::r`].
const SP: usize = 15;

#[derive(Clone, Default)]
pub struct M68k {
    /// D0 to D7, then A0 to A7.
    pub r: [u32; 16],
    /// The stack pointer of the mode the processor is not in.
    pub other_sp: u32,
    pub supervisor: bool,
    pub trace: bool,
    pub mask: u8,
    /// Flags as the last operation left them: the sign is bit 31 of `n` and overflow bit 31
    /// of `v`; the zero flag is set if `z` is 0; carry and extend are 0 or 1.
    n: u32,
    z: u32,
    v: u32,
    c: u32,
    x: u32,
    pub stopped: bool,
    pub time: Time,
    idle: IdleLoop,
}

state_fields!(Time: pc, clock, until);
state_fields!(M68k: r, other_sp, supervisor, trace, mask, n, z, v, c, x, stopped, time);

impl M68k {
    pub fn reset<BUS: M68kBus>(&mut self, bus: &mut BUS) {
        self.supervisor = true;
        self.trace = false;
        self.mask = 7;
        self.stopped = false;
        self.r[SP] = self.read32(bus, 0);
        self.time.pc = self.read32(bus, 4) & 0xFF_FFFF;
        self.idle.forget();
    }

    /// Repairs values from a damaged state.
    pub fn limit(&mut self) {
        self.c &= 1;
        self.x &= 1;
        self.mask &= 7;
        self.time.pc &= 0xFF_FFFF;
    }

    /// Moves the clock's zero point.
    pub fn rebase(&mut self, clocks: i32) {
        self.time.clock -= clocks;
        self.idle.forget();
    }

    /// Runs until the clock reaches `end`; the last instruction may go past it.
    pub fn run<BUS: M68kBus>(&mut self, bus: &mut BUS, end: i32) {
        self.idle.forget();
        while self.time.clock < end {
            let level = bus.interrupt_level();
            if level > self.mask {
                self.interrupt(bus, level);
            }
            if self.stopped {
                self.time.clock = end;
                return;
            }
            self.time.until = end;
            while self.time.clock < self.time.until {
                self.step(bus);
            }
        }
    }

    #[inline]
    pub fn step<BUS: M68kBus>(&mut self, bus: &mut BUS) {
        let opcode = self.fetch(bus);
        table::Table::<BUS>::HANDLERS[usize::from(opcode)](self, bus, opcode);
    }

    #[inline]
    fn spend(&mut self, cycles: i32) {
        self.time.clock += cycles * CYCLE;
    }

    /// Looks for interrupts before the next instruction.
    #[inline]
    fn check_interrupts(&mut self) {
        self.time.until = self.time.clock;
    }

    #[inline]
    fn fetch<BUS: M68kBus>(&mut self, bus: &mut BUS) -> u16 {
        let value = bus.fetch(self.time.pc, &mut self.time);
        self.time.pc = self.time.pc.wrapping_add(2);
        value
    }

    #[inline]
    fn fetch32<BUS: M68kBus>(&mut self, bus: &mut BUS) -> u32 {
        let high = u32::from(self.fetch(bus)) << 16;
        high | u32::from(self.fetch(bus))
    }

    #[inline]
    fn read32<BUS: M68kBus>(&mut self, bus: &mut BUS, address: u32) -> u32 {
        let high = u32::from(bus.read16(address, &mut self.time)) << 16;
        high | u32::from(bus.read16(address.wrapping_add(2), &mut self.time))
    }

    #[inline]
    fn write32<BUS: M68kBus>(&mut self, bus: &mut BUS, address: u32, value: u32) {
        bus.write16(address, (value >> 16) as u16, &mut self.time);
        bus.write16(address.wrapping_add(2), value as u16, &mut self.time);
    }

    #[inline]
    fn push32<BUS: M68kBus>(&mut self, bus: &mut BUS, value: u32) {
        self.r[SP] = self.r[SP].wrapping_sub(4);
        // The low half goes first.
        let address = self.r[SP];
        bus.write16(address.wrapping_add(2), value as u16, &mut self.time);
        bus.write16(address, (value >> 16) as u16, &mut self.time);
    }

    #[inline]
    fn push16<BUS: M68kBus>(&mut self, bus: &mut BUS, value: u16) {
        self.r[SP] = self.r[SP].wrapping_sub(2);
        bus.write16(self.r[SP], value, &mut self.time);
    }

    #[inline]
    fn pop32<BUS: M68kBus>(&mut self, bus: &mut BUS) -> u32 {
        let value = self.read32(bus, self.r[SP]);
        self.r[SP] = self.r[SP].wrapping_add(4);
        value
    }

    #[inline]
    fn pop16<BUS: M68kBus>(&mut self, bus: &mut BUS) -> u16 {
        let value = bus.read16(self.r[SP], &mut self.time);
        self.r[SP] = self.r[SP].wrapping_add(2);
        value
    }

    fn ccr(&self) -> u16 {
        (self.c & 1
            | (self.v >> 31) << 1
            | u32::from(self.z == 0) << 2
            | (self.n >> 31) << 3
            | (self.x & 1) << 4) as u16
    }

    fn set_ccr(&mut self, value: u16) {
        let value = u32::from(value);
        self.c = value & 1;
        self.v = value << 30;
        self.z = !value & 4;
        self.n = value << 28;
        self.x = value >> 4 & 1;
    }

    pub fn sr(&self) -> u16 {
        self.ccr()
            | u16::from(self.mask) << 8
            | u16::from(self.supervisor) << 13
            | u16::from(self.trace) << 15
    }

    pub fn set_sr(&mut self, value: u16) {
        self.set_ccr(value);
        self.mask = (value >> 8 & 7) as u8;
        self.trace = value & 0x8000 != 0;
        self.set_supervisor(value & 0x2000 != 0);
        self.check_interrupts();
    }

    fn set_supervisor(&mut self, supervisor: bool) {
        if self.supervisor != supervisor {
            std::mem::swap(&mut self.r[SP], &mut self.other_sp);
            self.supervisor = supervisor;
        }
    }

    /// Goes to an exception's routine; `return_to` is where RTE will come back to.
    fn exception<BUS: M68kBus>(&mut self, bus: &mut BUS, vector: u32, return_to: u32) {
        let sr = self.sr();
        self.set_supervisor(true);
        self.trace = false;
        self.push32(bus, return_to);
        self.push16(bus, sr);
        self.time.pc = self.read32(bus, vector * 4) & 0xFF_FFFF;
        self.idle.forget();
    }

    fn interrupt<BUS: M68kBus>(&mut self, bus: &mut BUS, level: u8) {
        self.stopped = false;
        self.spend(44);
        self.exception(bus, 24 + u32::from(level), self.time.pc);
        self.mask = level;
        bus.interrupt_taken(level);
    }
}
