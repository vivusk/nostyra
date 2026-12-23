//! 65816 register file and status flags.

/// Processor registers. Flags live in separate fields: most instructions change only
/// N and Z, and unpacking them on every branch would cost more.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct CpuRegisters {
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub d: u16,
    pub pc: u16,
    /// Program bank, already shifted to bits 16-23.
    pub pb: u32,
    /// Data bank, already shifted to bits 16-23.
    pub db: u32,
    pub carry: bool,
    pub zero: bool,
    pub irq_off: bool,
    pub decimal: bool,
    /// X flag: 8-bit index registers.
    pub x8: bool,
    /// M flag: 8-bit accumulator.
    pub m8: bool,
    pub overflow: bool,
    pub negative: bool,
    pub emulation: bool,
}

impl CpuRegisters {
    pub fn status(&self) -> u8 {
        u8::from(self.carry)
            | u8::from(self.zero) << 1
            | u8::from(self.irq_off) << 2
            | u8::from(self.decimal) << 3
            | u8::from(self.x8) << 4
            | u8::from(self.m8) << 5
            | u8::from(self.overflow) << 6
            | u8::from(self.negative) << 7
    }

    pub fn set_status(&mut self, p: u8) {
        self.carry = p & 1 != 0;
        self.zero = p & 2 != 0;
        self.irq_off = p & 4 != 0;
        self.decimal = p & 8 != 0;
        self.x8 = p & 0x10 != 0 || self.emulation;
        self.m8 = p & 0x20 != 0 || self.emulation;
        self.overflow = p & 0x40 != 0;
        self.negative = p & 0x80 != 0;
        self.apply_index_width();
    }

    /// Switching to 8-bit index registers clears their high bytes.
    pub fn apply_index_width(&mut self) {
        if self.x8 {
            self.x &= 0xFF;
            self.y &= 0xFF;
        }
    }
}
