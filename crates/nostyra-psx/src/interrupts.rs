//! The interrupt controller.

use nostyra_core_kit::state_fields;

/// Interrupt lines.
pub mod line {
    pub const VBLANK: u32 = 0;
    pub const GPU: u32 = 1;
    pub const CDROM: u32 = 2;
    pub const DMA: u32 = 3;
    pub const TIMER0: u32 = 4;
    pub const PAD: u32 = 7;
    pub const SPU: u32 = 9;
}

#[derive(Default)]
pub struct Interrupts {
    pub status: u32,
    pub mask: u32,
}
state_fields!(Interrupts: status, mask);

impl Interrupts {
    pub fn request(&mut self, line: u32) {
        self.status |= 1 << line;
    }

    pub fn acknowledge(&mut self, value: u32) {
        self.status &= value;
    }

    pub fn is_waiting(&self) -> bool {
        self.status & self.mask != 0
    }
}
