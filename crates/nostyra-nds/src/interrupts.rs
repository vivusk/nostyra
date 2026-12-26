//! Interrupt registers of one processor.

use nostyra_core_kit::state_fields;

/// Bits of IE and IF.
pub mod line {
    pub const VBLANK: u32 = 1;
    pub const HBLANK: u32 = 1 << 1;
    pub const LINE: u32 = 1 << 2;
    /// The first of four.
    pub const TIMER: u32 = 1 << 3;
    /// The first of four.
    pub const DMA: u32 = 1 << 8;
    pub const KEYS: u32 = 1 << 12;
    pub const IPC_SYNC: u32 = 1 << 16;
    pub const IPC_SENT: u32 = 1 << 17;
    pub const IPC_RECEIVED: u32 = 1 << 18;
    pub const CARD: u32 = 1 << 19;
    pub const GEOMETRY: u32 = 1 << 21;
    /// The console is unfolded.
    pub const HINGE: u32 = 1 << 22;
    pub const SERIAL: u32 = 1 << 23;
    pub const RADIO: u32 = 1 << 24;
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Interrupts {
    /// IME.
    pub master: bool,
    /// IE.
    pub enabled: u32,
    /// IF.
    pub requests: u32,
}

state_fields!(Interrupts: master, enabled, requests);

impl Interrupts {
    pub fn pending(&self) -> bool {
        self.enabled & self.requests != 0
    }
}
