//! The 65C02 in Mikey: registers, flags, the stack and interrupts.
//!
//! Time is counted in ticks of 16 MHz. A cycle takes five; four for the bytes of the program
//! as long as the processor reads them one after the other (the RAM's page mode).

use nostyra_core_kit::state_fields;

use crate::bus::Bus;

const CARRY: u8 = 0x01;
const ZERO: u8 = 0x02;
const IRQ_OFF: u8 = 0x04;
const DECIMAL: u8 = 0x08;
pub(crate) const BREAK: u8 = 0x10;
pub(crate) const UNUSED: u8 = 0x20;
const OVERFLOW: u8 = 0x40;
const NEGATIVE: u8 = 0x80;

/// Ticks of a cycle that is not in page mode.
pub const CYCLE: i64 = 5;

/// For `FETCH_TICKS`: added while the page mode is on.
pub const PAGED: usize = 0x20;
const STATES: usize = 0x40;
/// Ticks for reading an instruction of one to three bytes, by the lower half of its address,
/// `Cpu::open` (0x10) and `PAGED`. The first byte is only fast if nothing came between, and
/// bytes at the start of a block of 16 never are.
static FETCH_TICKS: [[u8; STATES]; 3] = {
    let mut ticks = [[0; STATES]; 3];
    let mut at = 0;
    while at < 3 * STATES {
        let (bytes, state) = (at / STATES + 1, at % STATES);
        let (place, open) = (state & 15, state & 0x10 != 0);
        let mut fast = bytes - 1;
        if open && place != 0 {
            fast += 1;
        }
        if place + bytes > 16 {
            fast -= 1;
        }
        if state & PAGED == 0 {
            fast = 0;
        }
        ticks[bytes - 1][state] = (CYCLE as usize * bytes - fast) as u8;
        at += 1;
    }
    ticks
};

/// The registers. Flags are kept the way they are cheapest to set: most are never read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    pub pc: u16,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    /// 0 or 1.
    pub carry: u8,
    /// The zero flag is set if this is 0.
    pub zero: u8,
    /// The negative flag is bit 7.
    pub negative: u8,
    pub overflow: bool,
    pub decimal: bool,
    pub irq_off: bool,
    /// The last thing the processor read was the program, so the next byte of it can come
    /// in page mode.
    pub open: bool,
}

state_fields!(Cpu: pc, a, x, y, s, carry, zero, negative, overflow, decimal, irq_off, open);

impl Cpu {
    /// Runs instructions until the bus's deadline and returns the clock.
    #[inline]
    pub fn run(&mut self, bus: &mut Bus, mut clock: i64) -> i64 {
        // A copy can live in the host's registers.
        let mut cpu = *self;
        while clock < bus.deadline {
            clock = cpu.step(bus, clock);
        }
        *self = cpu;
        clock
    }

    /// Lets `work` have the registers in memory. As nothing else does, they can be in the
    /// host's registers most of the time.
    #[inline(always)]
    pub(crate) fn aside(
        &mut self,
        bus: &mut Bus,
        clock: i64,
        work: impl FnOnce(&mut Self, &mut Bus, i64) -> i64,
    ) -> i64 {
        #[inline(never)]
        fn call(
            mut cpu: Cpu,
            bus: &mut Bus,
            clock: i64,
            work: impl FnOnce(&mut Cpu, &mut Bus, i64) -> i64,
        ) -> (Cpu, i64) {
            let clock = work(&mut cpu, bus, clock);
            (cpu, clock)
        }
        let (cpu, clock) = call(*self, bus, clock, work);
        *self = cpu;
        clock
    }

    /// Ticks for reading the instruction itself.
    #[inline(always)]
    pub(crate) fn fetch<const BYTES: usize>(&self, bus: &Bus) -> i64 {
        let state = usize::from(self.pc & 15) | usize::from(self.open) << 4 | bus.paged;
        FETCH_TICKS[BYTES - 1][state % STATES].into()
    }

    /// Enters the IRQ handler and returns the clock.
    pub fn interrupt(&mut self, bus: &mut Bus, clock: i64) -> i64 {
        self.enter_handler(bus, clock + 2 * CYCLE, 0)
    }

    pub(crate) fn brk(&mut self, bus: &mut Bus, clock: i64) -> i64 {
        let clock = clock + self.fetch::<2>(bus);
        self.pc = self.pc.wrapping_add(2);
        self.enter_handler(bus, clock, BREAK)
    }

    fn enter_handler(&mut self, bus: &mut Bus, clock: i64, extra: u8) -> i64 {
        self.push(bus, (self.pc >> 8) as u8);
        self.push(bus, self.pc as u8);
        self.push(bus, self.status() | UNUSED | extra);
        self.irq_off = true;
        self.decimal = false;
        self.open = false;
        let (low, clock) = bus.read(0xFFFE, clock + 3 * CYCLE);
        let (high, clock) = bus.read(0xFFFF, clock);
        self.pc = u16::from_le_bytes([low, high]);
        clock
    }

    /// The status register without the two bits that exist only on the stack.
    pub fn status(&self) -> u8 {
        let flag = |set: bool, bit: u8| if set { bit } else { 0 };
        self.carry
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

    #[inline(always)]
    pub(crate) fn push(&mut self, bus: &mut Bus, value: u8) {
        bus.write_ram(0x100 | u16::from(self.s), value);
        self.s = self.s.wrapping_sub(1);
    }

    #[inline(always)]
    pub(crate) fn pull(&mut self, bus: &mut Bus) -> u8 {
        self.s = self.s.wrapping_add(1);
        bus.read_ram(0x100 | u16::from(self.s))
    }

    #[inline(always)]
    pub(crate) fn pull_word(&mut self, bus: &mut Bus) -> u16 {
        let low = self.pull(bus);
        u16::from_le_bytes([low, self.pull(bus)])
    }

    pub(crate) fn plp(&mut self, bus: &mut Bus, clock: i64) -> i64 {
        let was_off = self.irq_off;
        let status = self.pull(bus);
        self.set_status(status);
        if was_off && !self.irq_off {
            bus.irq_allowed(clock, true);
        } else if !was_off && self.irq_off {
            bus.irq_forbidden(clock);
        }
        clock
    }

    pub(crate) fn rti(&mut self, bus: &mut Bus, clock: i64) -> i64 {
        let status = self.pull(bus);
        self.set_status(status);
        self.pc = self.pull_word(bus);
        if !self.irq_off {
            bus.irq_allowed(clock, false);
        }
        clock
    }
}
