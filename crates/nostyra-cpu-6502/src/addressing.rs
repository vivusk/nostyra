//! Addressing modes. Each works out the address and the clock of the (first) access to it.

use crate::{Bus, Cpu};

/// Where the operand is and when the instruction gets to it.
pub(crate) type Place = (u16, i32);

/// What the instruction does with a place reached by indexing: loads save a cycle if the
/// index does not carry into the high byte, everything else always takes it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Use {
    Load,
    Other,
}

impl Cpu {
    #[inline(always)]
    fn index<B: Bus>(bus: &mut B, base: u16, index: u8, clock: i32, usage: Use) -> Place {
        let address = base.wrapping_add(index.into());
        let carried = (address ^ base) & 0xFF00 != 0;
        if usage == Use::Load && !carried {
            return (address, clock);
        }
        bus.dummy_read(base & 0xFF00 | address & 0xFF, clock);
        (address, clock + 1)
    }

    #[inline(always)]
    fn zero_page_pointer<B: Bus>(bus: &mut B, at: u8, clock: i32) -> u16 {
        let low = bus.read_zero_page(at, clock);
        u16::from_le_bytes([low, bus.read_zero_page(at.wrapping_add(1), clock + 1)])
    }

    #[inline(always)]
    pub(crate) fn absolute(&mut self, word: u32, clock: i32) -> Place {
        self.pc = self.pc.wrapping_add(3);
        ((word >> 8) as u16, clock + 4)
    }

    #[inline(always)]
    pub(crate) fn absolute_indexed<B: Bus>(
        &mut self,
        bus: &mut B,
        word: u32,
        index: u8,
        clock: i32,
        usage: Use,
    ) -> Place {
        self.pc = self.pc.wrapping_add(3);
        Self::index(bus, (word >> 8) as u16, index, clock + 4, usage)
    }

    /// `(zero page,X)`
    #[inline(always)]
    pub(crate) fn indexed_indirect<B: Bus>(&mut self, bus: &mut B, word: u32, clock: i32) -> Place {
        self.pc = self.pc.wrapping_add(2);
        let at = ((word >> 8) as u8).wrapping_add(self.x);
        (Self::zero_page_pointer(bus, at, clock + 4), clock + 6)
    }

    /// `(zero page),Y`
    #[inline(always)]
    pub(crate) fn indirect_indexed<B: Bus>(
        &mut self,
        bus: &mut B,
        word: u32,
        clock: i32,
        usage: Use,
    ) -> Place {
        self.pc = self.pc.wrapping_add(2);
        let base = Self::zero_page_pointer(bus, (word >> 8) as u8, clock + 3);
        Self::index(bus, base, self.y, clock + 5, usage)
    }

    /// `JMP (address)`: the pointer's high byte comes from the same page.
    #[inline(always)]
    pub(crate) fn jump_indirect<B: Bus>(&mut self, bus: &mut B, word: u32, clock: i32) -> i32 {
        let at = (word >> 8) as u16;
        let next = at & 0xFF00 | at.wrapping_add(1) & 0xFF;
        let low = bus.read(at, clock + 4);
        let target = u16::from_le_bytes([low, bus.read(next, clock + 5)]);
        self.jump(bus, target, clock + 5)
    }

    #[inline(always)]
    pub(crate) fn jump<B: Bus>(&mut self, bus: &mut B, target: u16, clock: i32) -> i32 {
        let back = target <= self.pc;
        self.pc = target;
        if back {
            bus.jumped_back(*self, clock)
        } else {
            clock
        }
    }

    #[inline(always)]
    pub(crate) fn branch<B: Bus>(
        &mut self,
        bus: &mut B,
        word: u32,
        taken: bool,
        clock: i32,
    ) -> i32 {
        let next = self.pc.wrapping_add(2);
        if !taken {
            self.pc = next;
            return clock + 2;
        }
        let distance = (word >> 8) as i8;
        self.pc = next.wrapping_add_signed(distance.into());
        let clock = if (self.pc ^ next) & 0xFF00 != 0 {
            clock + 4
        } else {
            bus.branched(clock + 3);
            clock + 3
        };
        if distance < 0 {
            bus.jumped_back(*self, clock)
        } else {
            clock
        }
    }
}
