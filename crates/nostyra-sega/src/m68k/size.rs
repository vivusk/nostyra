//! Operand sizes.
//!
//! Arithmetic works on values shifted to the top of 32 bits: then sign, carry and overflow
//! are at the same place for all sizes.

use super::{M68k, M68kBus};

pub(super) trait Size {
    const BYTES: u32;
    const LONG: bool = Self::BYTES == 4;
    const BITS: u32 = Self::BYTES * 8;
    /// Bits below the value once it is at the top.
    const SHIFT: u32 = 32 - Self::BITS;
    const MASK: u32 = u32::MAX >> Self::SHIFT;

    fn read<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS, address: u32) -> u32;
    fn write<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS, address: u32, value: u32);
    fn immediate<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS) -> u32;

    /// Replaces the lower part of a register.
    #[inline]
    fn merge(register: &mut u32, value: u32) {
        *register = *register & !Self::MASK | value & Self::MASK;
    }

    #[inline]
    fn top(value: u32) -> u32 {
        value << Self::SHIFT
    }

    /// `count` is less than [`BITS`](Self::BITS).
    #[inline]
    fn rotate_left(value: u32, count: u32) -> u32 {
        let wide = u64::from(value) << count;
        (wide | wide >> Self::BITS) as u32 & Self::MASK
    }

    #[inline]
    fn sign_extend(value: u32) -> u32 {
        ((value << Self::SHIFT) as i32 >> Self::SHIFT) as u32
    }
}

pub(super) struct Byte;
pub(super) struct Word;
pub(super) struct Long;

impl Size for Byte {
    const BYTES: u32 = 1;
    #[inline]
    fn read<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS, address: u32) -> u32 {
        bus.read8(address, &mut cpu.time).into()
    }
    #[inline]
    fn write<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS, address: u32, value: u32) {
        bus.write8(address, value as u8, &mut cpu.time);
    }
    #[inline]
    fn immediate<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS) -> u32 {
        u32::from(cpu.fetch(bus)) & 0xFF
    }
}

impl Size for Word {
    const BYTES: u32 = 2;
    #[inline]
    fn read<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS, address: u32) -> u32 {
        bus.read16(address, &mut cpu.time).into()
    }
    #[inline]
    fn write<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS, address: u32, value: u32) {
        bus.write16(address, value as u16, &mut cpu.time);
    }
    #[inline]
    fn immediate<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS) -> u32 {
        cpu.fetch(bus).into()
    }
}

impl Size for Long {
    const BYTES: u32 = 4;
    #[inline]
    fn read<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS, address: u32) -> u32 {
        cpu.read32(bus, address)
    }
    #[inline]
    fn write<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS, address: u32, value: u32) {
        cpu.write32(bus, address, value);
    }
    #[inline]
    fn immediate<BUS: M68kBus>(cpu: &mut M68k, bus: &mut BUS) -> u32 {
        cpu.fetch32(bus)
    }
}
