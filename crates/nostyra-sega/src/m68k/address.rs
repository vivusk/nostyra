//! Addressing modes.

use super::size::Size;
use super::{M68k, M68kBus, SP};

pub(super) const DATA: u8 = 0;
pub(super) const ADDRESS: u8 = 1;
pub(super) const INDIRECT: u8 = 2;
pub(super) const POSTINCREMENT: u8 = 3;
pub(super) const PREDECREMENT: u8 = 4;
pub(super) const DISPLACED: u8 = 5;
pub(super) const INDEXED: u8 = 6;
pub(super) const SHORT: u8 = 7;
pub(super) const ABSOLUTE: u8 = 8;
pub(super) const PC_DISPLACED: u8 = 9;
pub(super) const PC_INDEXED: u8 = 10;
pub(super) const IMMEDIATE: u8 = 11;

/// The mode in the low six bits of an opcode; `None` if there is no such mode.
pub(super) const fn mode_of(bits: u16) -> Option<u8> {
    match (bits >> 3 & 7, bits & 7) {
        (7, register @ 0..=4) => Some(SHORT + register as u8),
        (7, _) => None,
        (mode, _) => Some(mode as u8),
    }
}

/// Cycles to work out the address and read the operand.
pub(super) const fn cycles<S: Size>(mode: u8) -> i32 {
    let long = if S::LONG { 4 } else { 0 };
    match mode {
        DATA | ADDRESS => 0,
        PREDECREMENT => 6 + long,
        DISPLACED | SHORT | PC_DISPLACED => 8 + long,
        INDEXED | PC_INDEXED => 10 + long,
        ABSOLUTE => 12 + long,
        _ => 4 + long,
    }
}

impl M68k {
    #[inline]
    fn index<BUS: M68kBus>(&mut self, bus: &mut BUS, base: u32) -> u32 {
        let extension = self.fetch(bus);
        let register = self.r[usize::from(extension >> 12)];
        let index = if extension & 0x800 != 0 {
            register
        } else {
            register as i16 as u32
        };
        base.wrapping_add(index)
            .wrapping_add(extension as i8 as u32)
    }

    /// Address of a memory operand.
    #[inline]
    pub(super) fn address<BUS: M68kBus, S: Size, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) -> u32 {
        let register = usize::from(opcode & 7) | 8;
        // The stack pointer stays even.
        let step = if S::BYTES == 1 && register == SP {
            2
        } else {
            S::BYTES
        };
        match M {
            INDIRECT => self.r[register],
            POSTINCREMENT => {
                let address = self.r[register];
                self.r[register] = address.wrapping_add(step);
                address
            }
            PREDECREMENT => {
                self.r[register] = self.r[register].wrapping_sub(step);
                self.r[register]
            }
            DISPLACED => {
                let distance = self.fetch(bus) as i16;
                self.r[register].wrapping_add_signed(distance.into())
            }
            INDEXED => self.index(bus, self.r[register]),
            SHORT => self.fetch(bus) as i16 as u32,
            ABSOLUTE => self.fetch32(bus),
            PC_DISPLACED => {
                let base = self.time.pc;
                let distance = self.fetch(bus) as i16;
                base.wrapping_add_signed(distance.into())
            }
            _ => self.index(bus, self.time.pc),
        }
    }

    /// Reads an operand.
    #[inline]
    pub(super) fn operand<BUS: M68kBus, S: Size, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) -> u32 {
        match M {
            DATA => self.r[usize::from(opcode & 7)] & S::MASK,
            ADDRESS => self.r[usize::from(opcode & 7) | 8] & S::MASK,
            IMMEDIATE => S::immediate(self, bus),
            _ => {
                let address = self.address::<BUS, S, M>(bus, opcode);
                S::read(self, bus, address)
            }
        }
    }

    /// Reads an operand, changes it and writes it back.
    #[inline]
    pub(super) fn modify<BUS: M68kBus, S: Size, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
        change: impl FnOnce(&mut Self, u32) -> u32,
    ) {
        if M == DATA {
            let register = usize::from(opcode & 7);
            let result = change(self, self.r[register] & S::MASK);
            S::merge(&mut self.r[register], result);
        } else {
            let address = self.address::<BUS, S, M>(bus, opcode);
            let value = S::read(self, bus, address);
            let result = change(self, value);
            S::write(self, bus, address, result);
        }
    }
}

/// The register in bits 9 to 11.
#[inline]
pub(super) fn upper(opcode: u16) -> usize {
    usize::from(opcode >> 9 & 7)
}
