//! Registers, flags, the stack and interrupts.

use crate::Bus;

const CARRY: u8 = 0x01;
/// In `Cpu::carry`: a field of its own would cost every instruction time.
pub(crate) const STOPPED: u8 = 0x80;
const ZERO: u8 = 0x02;
const IRQ_OFF: u8 = 0x04;
const DECIMAL: u8 = 0x08;
const BREAK: u8 = 0x10;
const UNUSED: u8 = 0x20;
const OVERFLOW: u8 = 0x40;
const NEGATIVE: u8 = 0x80;

/// The registers. Flags are kept the way they are cheapest to set: most are never read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    pub pc: u16,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    /// 0 or 1, and bit 7 once an opcode has stopped the chip.
    pub carry: u8,
    /// The zero flag is set if this is 0.
    pub zero: u8,
    /// The negative flag is bit 7.
    pub negative: u8,
    pub overflow: bool,
    pub decimal: bool,
    pub irq_off: bool,
}

impl Cpu {
    /// Runs instructions until the bus's deadline and returns the clock.
    #[inline]
    pub fn run<B: Bus>(&mut self, bus: &mut B, mut clock: i32) -> i32 {
        // A copy can live in the host's registers.
        let mut cpu = *self;
        while clock < bus.deadline() {
            clock = cpu.step(bus, clock);
        }
        *self = cpu;
        clock
    }

    /// The reset line: seven cycles, three of them pushes that write nothing.
    pub fn reset<B: Bus>(&mut self, bus: &mut B, clock: i32) -> i32 {
        self.s = self.s.wrapping_sub(3);
        self.irq_off = true;
        self.carry &= CARRY;
        self.pc = read_vector(bus, 0xFFFC, clock + 7);
        clock + 7
    }

    /// Enters an interrupt handler (IRQ `0xFFFE`, NMI `0xFFFA`) and returns the clock. If an
    /// opcode has stopped the chip, nothing happens and the clock stays the same.
    pub fn interrupt<B: Bus>(&mut self, bus: &mut B, vector: u16, clock: i32) -> i32 {
        if self.carry & STOPPED != 0 {
            return clock;
        }
        self.enter_handler(bus, vector, clock, UNUSED)
    }

    #[inline(always)]
    fn enter_handler<B: Bus>(&mut self, bus: &mut B, vector: u16, clock: i32, extra: u8) -> i32 {
        let address = self.push_word(bus, self.pc, clock + 3);
        let status = self.push(bus, self.status() | extra, clock + 5);
        let clock = address.max(status) + 2;
        self.irq_off = true;
        let vector = bus.vector(vector, clock);
        self.pc = read_vector(bus, vector, clock);
        clock
    }

    pub(crate) fn brk<B: Bus>(&mut self, bus: &mut B, clock: i32) -> i32 {
        self.pc = self.pc.wrapping_add(2);
        self.enter_handler(bus, 0xFFFE, clock, BREAK | UNUSED)
    }

    /// The status register without the two bits that exist only on the stack.
    pub fn status(&self) -> u8 {
        let flag = |set: bool, bit: u8| if set { bit } else { 0 };
        self.carry & CARRY
            | flag(self.zero == 0, ZERO)
            | flag(self.irq_off, IRQ_OFF)
            | flag(self.decimal, DECIMAL)
            | flag(self.overflow, OVERFLOW)
            | self.negative & NEGATIVE
    }

    pub fn set_status(&mut self, status: u8) {
        self.carry = status & CARRY;
        self.zero = !status & ZERO;
        self.irq_off = status & IRQ_OFF != 0;
        self.decimal = status & DECIMAL != 0;
        self.overflow = status & OVERFLOW != 0;
        self.negative = status;
    }

    /// Returns the clock, later if the write stopped the processor.
    #[inline(always)]
    pub(crate) fn push<B: Bus>(&mut self, bus: &mut B, value: u8, clock: i32) -> i32 {
        let pointer = self.s;
        self.s = self.s.wrapping_sub(1);
        bus.write_stack(pointer, value, clock)
    }

    /// The processor only ever stops at a read: the second write comes right after the first,
    /// whatever that did. Returns the clock from which on it reads again.
    #[inline(always)]
    pub(crate) fn push_word<B: Bus>(&mut self, bus: &mut B, value: u16, clock: i32) -> i32 {
        let high = self.push(bus, (value >> 8) as u8, clock);
        self.push(bus, value as u8, clock + 1).max(high)
    }

    #[inline(always)]
    pub(crate) fn pull<B: Bus>(&mut self, bus: &mut B, clock: i32) -> u8 {
        self.s = self.s.wrapping_add(1);
        bus.read_stack(self.s, clock)
    }

    #[inline(always)]
    pub(crate) fn pull_word<B: Bus>(&mut self, bus: &mut B, clock: i32) -> u16 {
        let low = self.pull(bus, clock);
        u16::from_le_bytes([low, self.pull(bus, clock + 1)])
    }

    pub(crate) fn php<B: Bus>(&mut self, bus: &mut B, clock: i32) -> i32 {
        self.push(bus, self.status() | BREAK | UNUSED, clock + 3)
    }

    pub(crate) fn plp<B: Bus>(&mut self, bus: &mut B, clock: i32) -> i32 {
        let was_off = self.irq_off;
        let status = self.pull(bus, clock + 4);
        self.set_status(status);
        if was_off && !self.irq_off {
            bus.irq_enabled(clock + 4, true);
        } else if !was_off && self.irq_off {
            bus.irq_disabled(clock + 4);
        }
        clock + 4
    }

    pub(crate) fn rti<B: Bus>(&mut self, bus: &mut B, clock: i32) -> i32 {
        let status = self.pull(bus, clock + 4);
        self.set_status(status);
        self.pc = self.pull_word(bus, clock + 5);
        if !self.irq_off {
            bus.irq_enabled(clock + 6, false);
        }
        clock + 6
    }
}

fn read_vector<B: Bus>(bus: &mut B, vector: u16, clock: i32) -> u16 {
    let low = bus.read(vector, clock - 1);
    u16::from_le_bytes([low, bus.read(vector + 1, clock)])
}
