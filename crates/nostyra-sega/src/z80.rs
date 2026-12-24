//! The Z80: the only processor of the 8-bit consoles and the sound processor of the
//! Mega Drive.
//!
//! The clock counts processor cycles. An instruction adds its cycles before it touches the
//! bus, so the time a device sees is that of the instruction's last access, give or take a
//! cycle or two.

mod alu;
mod block;
mod extended;
mod idle;
mod opcodes;
mod prefix_cb;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vector_tests;

use idle::IdleLoop;
use nostyra_core_kit::state_fields;

/// What the processor is connected to. `now` is the processor's clock.
pub trait Z80Bus {
    fn read(&mut self, address: u16, now: i32) -> u8;
    fn write(&mut self, address: u16, value: u8, now: i32);
    fn input(&mut self, port: u16, now: i32) -> u8;
    fn output(&mut self, port: u16, value: u8, now: i32);

    /// What reading a byte of the program would give, if that has no effect and takes no
    /// extra time.
    fn peek(&self, address: u16) -> Option<u8>;

    /// Whether a device asks for an interrupt.
    fn irq(&self) -> bool;

    /// Whether there is anything to look after before the next instruction: an interrupt or
    /// the wish to end the run.
    #[inline]
    fn attention(&self) -> bool {
        self.irq()
    }

    /// Whether the run has to end earlier than planned.
    #[inline]
    fn stop(&self) -> bool {
        false
    }

    /// Cycles the processor had to wait for the bus since the last call.
    #[inline]
    fn take_wait(&mut self) -> i32 {
        0
    }

    /// Starts to watch for anything that makes the next pass of a loop differ from this one.
    fn start_watch(&mut self);

    /// Until when everything read since [`start_watch`](Self::start_watch) stays the same;
    /// `None` if a write changed something.
    fn stable_until(&self) -> Option<i32>;
}

pub const CARRY: u8 = 0x01;
pub const SUBTRACT: u8 = 0x02;
pub const PARITY: u8 = 0x04;
const X: u8 = 0x08;
pub const HALF: u8 = 0x10;
const Y: u8 = 0x20;
const XY: u8 = X | Y;
pub const ZERO: u8 = 0x40;
pub const SIGN: u8 = 0x80;

/// Places in [`Z80::r`]: the numbers the instruction set uses, with F where it has (HL).
pub const B: usize = 0;
pub const C: usize = 1;
pub const D: usize = 2;
pub const H: usize = 4;
pub const F: usize = 6;
pub const A: usize = 7;

/// Which register pair takes the place of HL.
const HL: usize = 0;
const IX: usize = 1;
const IY: usize = 2;

#[derive(Clone, Default)]
pub struct Z80 {
    pub r: [u8; 8],
    pub shadow: [u8; 8],
    /// IX and IY.
    pub index: [u16; 2],
    pub sp: u16,
    pub pc: u16,
    /// The hidden address register, seen only in two flags of BIT.
    pub wz: u16,
    pub i: u8,
    /// Refresh counter: only the lower seven bits count, the top one is `refresh_high`.
    pub refresh: u8,
    pub refresh_high: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub mode: u8,
    pub halted: bool,
    pub clock: i32,
    /// Clock at the end of the last EI: no interrupt before the next instruction is done.
    pub ei_clock: i32,
    /// End of the current run.
    until: i32,
    idle: IdleLoop,
}

state_fields!(Z80: r, shadow, index, sp, pc, wz, i, refresh, refresh_high,
    iff1, iff2, mode, halted, clock, ei_clock);

impl Z80 {
    pub fn new() -> Self {
        // What the registers hold when the power comes on is not defined.
        let mut cpu = Self::default();
        cpu.r[F] = 0x40;
        cpu.reset();
        cpu
    }

    /// The reset line: everything else keeps its value.
    pub fn reset(&mut self) {
        self.pc = 0;
        self.i = 0;
        self.refresh = 0;
        self.refresh_high = 0;
        self.iff1 = false;
        self.iff2 = false;
        self.mode = 0;
        self.halted = false;
        self.ei_clock = i32::MIN;
        self.idle.forget();
    }

    /// Moves the clock's zero point.
    pub fn rebase(&mut self, cycles: i32) {
        self.clock -= cycles;
        // Only of use if the EI was the last instruction.
        let after_ei = self.ei_clock == self.clock + cycles;
        self.ei_clock = if after_ei { self.clock } else { i32::MIN };
        self.idle.forget();
    }

    /// Runs until the clock reaches `until`; the last instruction may go past it.
    pub fn run<BUS: Z80Bus>(&mut self, bus: &mut BUS, until: i32) {
        self.until = until;
        self.idle.forget();
        while self.clock < self.until {
            if self.halted | bus.attention() {
                if bus.stop() {
                    return;
                }
                if bus.irq() && self.iff1 && self.clock != self.ei_clock {
                    self.interrupt(bus);
                    continue;
                }
                if self.halted {
                    let passes = (self.until - self.clock + 3) / 4;
                    self.clock += passes * 4;
                    self.refresh = self.refresh.wrapping_add(passes as u8);
                    continue;
                }
            }
            self.step(bus);
        }
    }

    #[inline]
    pub fn step<BUS: Z80Bus>(&mut self, bus: &mut BUS) {
        let opcode = self.fetch_opcode(bus);
        self.execute::<BUS, HL>(bus, opcode);
        self.clock += bus.take_wait();
    }

    fn interrupt<BUS: Z80Bus>(&mut self, bus: &mut BUS) {
        self.halted = false;
        self.iff1 = false;
        self.iff2 = false;
        self.refresh = self.refresh.wrapping_add(1);
        self.clock += 13;
        self.push(bus, self.pc);
        // The bus floats high while the interrupt is acknowledged: mode 0 finds RST 38h.
        self.pc = if self.mode == 2 {
            self.clock += 6;
            self.read16(bus, u16::from_be_bytes([self.i, 0xFF]))
        } else {
            0x38
        };
        self.wz = self.pc;
        self.idle.forget();
    }

    /// The non-maskable interrupt: the Pause button.
    pub fn nmi<BUS: Z80Bus>(&mut self, bus: &mut BUS) {
        self.halted = false;
        self.iff1 = false;
        self.refresh = self.refresh.wrapping_add(1);
        self.clock += 11;
        self.push(bus, self.pc);
        self.pc = 0x66;
        self.wz = self.pc;
        self.idle.forget();
    }

    #[inline]
    fn fetch_opcode<BUS: Z80Bus>(&mut self, bus: &mut BUS) -> u8 {
        self.refresh = self.refresh.wrapping_add(1);
        self.fetch(bus)
    }

    #[inline]
    fn fetch<BUS: Z80Bus>(&mut self, bus: &mut BUS) -> u8 {
        let value = bus.read(self.pc, self.clock);
        self.pc = self.pc.wrapping_add(1);
        value
    }

    #[inline]
    fn fetch16<BUS: Z80Bus>(&mut self, bus: &mut BUS) -> u16 {
        let low = self.fetch(bus);
        u16::from_le_bytes([low, self.fetch(bus)])
    }

    #[inline]
    fn read16<BUS: Z80Bus>(&self, bus: &mut BUS, address: u16) -> u16 {
        let low = bus.read(address, self.clock);
        u16::from_le_bytes([low, bus.read(address.wrapping_add(1), self.clock)])
    }

    #[inline]
    fn write16<BUS: Z80Bus>(&self, bus: &mut BUS, address: u16, value: u16) {
        let [low, high] = value.to_le_bytes();
        bus.write(address, low, self.clock);
        bus.write(address.wrapping_add(1), high, self.clock);
    }

    #[inline]
    fn push<BUS: Z80Bus>(&mut self, bus: &mut BUS, value: u16) {
        self.sp = self.sp.wrapping_sub(2);
        self.write16(bus, self.sp, value);
    }

    #[inline]
    fn pop<BUS: Z80Bus>(&mut self, bus: &mut BUS) -> u16 {
        let value = self.read16(bus, self.sp);
        self.sp = self.sp.wrapping_add(2);
        value
    }

    /// The pair that starts at register `high`: BC, DE or HL.
    #[inline]
    pub fn pair(&self, high: usize) -> u16 {
        u16::from_be_bytes([self.r[high & 7], self.r[(high + 1) & 7]])
    }

    #[inline]
    pub fn set_pair(&mut self, high: usize, value: u16) {
        [self.r[high & 7], self.r[(high + 1) & 7]] = value.to_be_bytes();
    }

    /// HL, or the index register that stands in for it.
    #[inline]
    fn hl<const I: usize>(&self) -> u16 {
        match I {
            HL => self.pair(H),
            _ => self.index[I - 1],
        }
    }

    #[inline]
    fn set_hl<const I: usize>(&mut self, value: u16) {
        match I {
            HL => self.set_pair(H, value),
            _ => self.index[I - 1] = value,
        }
    }

    /// BC, DE, HL or SP by its number in the instruction set.
    #[inline]
    fn pair_or_sp<const I: usize>(&self, number: u8) -> u16 {
        match number & 3 {
            2 => self.hl::<I>(),
            3 => self.sp,
            n => self.pair(usize::from(n) * 2),
        }
    }

    #[inline]
    fn set_pair_or_sp<const I: usize>(&mut self, number: u8, value: u16) {
        match number & 3 {
            2 => self.set_hl::<I>(value),
            3 => self.sp = value,
            n => self.set_pair(usize::from(n) * 2, value),
        }
    }

    /// A register other than (HL); H and L may be halves of an index register.
    #[inline]
    fn half<const I: usize>(&self, number: u8) -> u8 {
        match (I, number & 7) {
            (IX | IY, 4) => (self.index[I - 1] >> 8) as u8,
            (IX | IY, 5) => self.index[I - 1] as u8,
            (_, n) => self.r[usize::from(n)],
        }
    }

    #[inline]
    fn set_half<const I: usize>(&mut self, number: u8, value: u8) {
        match (I, number & 7) {
            (IX | IY, 4) => {
                self.index[I - 1] = self.index[I - 1] & 0xFF | u16::from(value) << 8;
            }
            (IX | IY, 5) => self.index[I - 1] = self.index[I - 1] & 0xFF00 | u16::from(value),
            (_, n) => self.r[usize::from(n)] = value,
        }
    }

    /// Address of the memory operand: HL, or an index register plus a distance.
    #[inline]
    fn operand<BUS: Z80Bus, const I: usize>(&mut self, bus: &mut BUS) -> u16 {
        if I == HL {
            return self.pair(H);
        }
        let distance = self.fetch(bus) as i8;
        self.clock += 8;
        self.wz = self.index[I - 1].wrapping_add_signed(distance.into());
        self.wz
    }
}
