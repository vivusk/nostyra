//! 65816 operand fetches, addressing modes and stack accesses.

use crate::memory_map::SLOW_PAGE;
use crate::processor::{Bus, Processor};

impl<B: Bus> Processor<B> {
    /// Loads the four bytes at PC, the longest instruction, with a single page lookup.
    /// The `fetch` methods then hand them out and charge their bus time.
    #[inline(always)]
    pub(crate) fn load_instruction(&mut self) {
        let addr = self.cpu.pb | u32::from(self.cpu.pc);
        let page = self.map.read[(addr >> 12) as usize & 0xFFF];
        let at = (page & 0xFF_F000 | addr & 0xFFF) as usize;
        if page & SLOW_PAGE == 0 && addr & 0xFFF <= 0xFFC {
            if let Some(&bytes) = self.map.data.get(at..at + 4).and_then(|b| b.first_chunk()) {
                self.code = u32::from_le_bytes(bytes);
                self.code_clocks = (page & 0xF) as i32;
                return;
            }
        }
        self.load_instruction_slowly(addr);
    }

    #[inline(never)]
    fn load_instruction_slowly(&mut self, addr: u32) {
        self.code_clocks = self.bus_clocks(addr);
        let bytes = std::array::from_fn(|i| {
            B::peek_code(
                self,
                addr & 0xFF_0000 | u32::from((addr as u16).wrapping_add(i as u16)),
            )
        });
        self.code = u32::from_le_bytes(bytes);
    }

    #[inline(always)]
    pub(crate) fn fetch8(&mut self) -> u8 {
        let value = self.code as u8;
        self.code >>= 8;
        self.clock += self.code_clocks;
        self.cpu.pc = self.cpu.pc.wrapping_add(1);
        value
    }

    #[inline(always)]
    pub(crate) fn fetch16(&mut self) -> u16 {
        let value = self.code as u16;
        self.code >>= 16;
        self.clock += 2 * self.code_clocks;
        self.cpu.pc = self.cpu.pc.wrapping_add(2);
        value
    }

    #[inline(always)]
    pub(crate) fn fetch24(&mut self) -> u32 {
        let low = self.fetch16();
        u32::from(low) | u32::from(self.fetch8()) << 16
    }

    #[inline(always)]
    pub(crate) fn at_dp(&mut self) -> u32 {
        let offset = self.fetch8();
        if self.cpu.d & 0xFF != 0 {
            self.clock += B::INTERNAL;
        }
        u32::from(self.cpu.d.wrapping_add(u16::from(offset)))
    }

    #[inline(always)]
    fn at_dp_indexed(&mut self, index: u16) -> u32 {
        let base = self.at_dp() as u16;
        self.clock += B::INTERNAL;
        if self.cpu.emulation && self.cpu.d & 0xFF == 0 {
            // Emulation mode wraps inside the direct page.
            return u32::from(base & 0xFF00 | base.wrapping_add(index) & 0xFF);
        }
        u32::from(base.wrapping_add(index))
    }

    #[inline(always)]
    pub(crate) fn at_dp_x(&mut self) -> u32 {
        self.at_dp_indexed(self.cpu.x)
    }

    #[inline(always)]
    pub(crate) fn at_dp_y(&mut self) -> u32 {
        self.at_dp_indexed(self.cpu.y)
    }

    #[inline(always)]
    pub(crate) fn at_abs(&mut self) -> u32 {
        self.cpu.db | u32::from(self.fetch16())
    }

    /// Indexing costs a cycle for writes, 16-bit indexes and page crossings.
    #[inline(always)]
    fn indexed<const X8: bool, const WRITE: bool>(&mut self, base: u32, index: u16) -> u32 {
        let addr = base.wrapping_add(u32::from(index)) & 0xFF_FFFF;
        if WRITE || !X8 || (base ^ addr) & 0xFF00 != 0 {
            self.clock += B::INTERNAL;
        }
        addr
    }

    #[inline(always)]
    pub(crate) fn at_abs_x<const X8: bool, const WRITE: bool>(&mut self) -> u32 {
        let base = self.at_abs();
        self.indexed::<X8, WRITE>(base, self.cpu.x)
    }

    #[inline(always)]
    pub(crate) fn at_abs_y<const X8: bool, const WRITE: bool>(&mut self) -> u32 {
        let base = self.at_abs();
        self.indexed::<X8, WRITE>(base, self.cpu.y)
    }

    #[inline(always)]
    pub(crate) fn at_long(&mut self) -> u32 {
        self.fetch24()
    }

    #[inline(always)]
    pub(crate) fn at_long_x(&mut self) -> u32 {
        self.fetch24().wrapping_add(u32::from(self.cpu.x)) & 0xFF_FFFF
    }

    #[inline(always)]
    pub(crate) fn at_ind(&mut self) -> u32 {
        let pointer = self.at_dp() as u16;
        self.cpu.db | u32::from(self.read16_bank0(pointer))
    }

    #[inline(always)]
    pub(crate) fn at_ind_x(&mut self) -> u32 {
        let pointer = self.at_dp_x() as u16;
        self.cpu.db | u32::from(self.read16_bank0(pointer))
    }

    #[inline(always)]
    pub(crate) fn at_ind_y<const X8: bool, const WRITE: bool>(&mut self) -> u32 {
        let base = self.at_ind();
        self.indexed::<X8, WRITE>(base, self.cpu.y)
    }

    #[inline(always)]
    pub(crate) fn at_ind_long(&mut self) -> u32 {
        let pointer = self.at_dp() as u16;
        let low = self.read16_bank0(pointer);
        u32::from(low) | u32::from(self.read8(u32::from(pointer.wrapping_add(2)))) << 16
    }

    #[inline(always)]
    pub(crate) fn at_ind_long_y(&mut self) -> u32 {
        self.at_ind_long().wrapping_add(u32::from(self.cpu.y)) & 0xFF_FFFF
    }

    #[inline(always)]
    pub(crate) fn at_stack(&mut self) -> u32 {
        let offset = self.fetch8();
        self.clock += B::INTERNAL;
        u32::from(self.cpu.s.wrapping_add(u16::from(offset)))
    }

    #[inline(always)]
    pub(crate) fn at_stack_ind_y(&mut self) -> u32 {
        let pointer = self.at_stack() as u16;
        let base = self.cpu.db | u32::from(self.read16_bank0(pointer));
        self.clock += B::INTERNAL;
        base.wrapping_add(u32::from(self.cpu.y)) & 0xFF_FFFF
    }

    #[inline(always)]
    pub(crate) fn push8(&mut self, value: u8) {
        self.write8(u32::from(self.cpu.s), value);
        self.cpu.s = self.cpu.s.wrapping_sub(1);
        self.wrap_stack();
    }

    #[inline(always)]
    pub(crate) fn pull8(&mut self) -> u8 {
        self.cpu.s = self.cpu.s.wrapping_add(1);
        self.wrap_stack();
        self.read8(u32::from(self.cpu.s))
    }

    #[inline(always)]
    pub(crate) fn push16(&mut self, value: u16) {
        self.push8((value >> 8) as u8);
        self.push8(value as u8);
    }

    #[inline(always)]
    pub(crate) fn pull16(&mut self) -> u16 {
        let low = self.pull8();
        u16::from_le_bytes([low, self.pull8()])
    }

    /// Emulation mode keeps the stack in page 1.
    #[inline(always)]
    pub(crate) fn wrap_stack(&mut self) {
        if self.cpu.emulation {
            self.cpu.s = 0x100 | self.cpu.s & 0xFF;
        }
    }
}
