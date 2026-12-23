//! SPC700 registers, memory access and arithmetic.

use crate::apu::Apu;

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Spc700 {
    pub pc: u16,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub carry: bool,
    pub zero: bool,
    pub irq_on: bool,
    pub half: bool,
    pub brk: bool,
    /// Direct page base: $0000 or $0100.
    pub page: u16,
    pub overflow: bool,
    pub negative: bool,
}

impl Spc700 {
    pub fn status(&self) -> u8 {
        u8::from(self.carry)
            | u8::from(self.zero) << 1
            | u8::from(self.irq_on) << 2
            | u8::from(self.half) << 3
            | u8::from(self.brk) << 4
            | u8::from(self.page != 0) << 5
            | u8::from(self.overflow) << 6
            | u8::from(self.negative) << 7
    }

    pub fn set_status(&mut self, psw: u8) {
        self.carry = psw & 1 != 0;
        self.zero = psw & 2 != 0;
        self.irq_on = psw & 4 != 0;
        self.half = psw & 8 != 0;
        self.brk = psw & 0x10 != 0;
        self.page = u16::from(psw & 0x20 != 0) << 8;
        self.overflow = psw & 0x40 != 0;
        self.negative = psw & 0x80 != 0;
    }

    #[inline(always)]
    pub fn nz(&mut self, value: u8) -> u8 {
        self.zero = value == 0;
        self.negative = value & 0x80 != 0;
        value
    }

    #[inline(always)]
    pub fn nz16(&mut self, value: u16) {
        self.zero = value == 0;
        self.negative = value & 0x8000 != 0;
    }
}

/// ALU operations in opcode order (bits 5-7 of the regular columns).
pub const OR: u8 = 0;
pub const AND: u8 = 1;
pub const EOR: u8 = 2;
pub const CMP: u8 = 3;
pub const ADC: u8 = 4;
pub const SBC: u8 = 5;

impl Apu {
    #[inline(always)]
    pub(crate) fn read(&mut self, address: u16) -> u8 {
        if address & 0xFFF0 == 0xF0 {
            return self.read_register(address);
        }
        self.ram[usize::from(address)]
    }

    #[inline(always)]
    pub(crate) fn write(&mut self, address: u16, value: u8) {
        self.dirty = true;
        // Registers are write-through: the RAM below them changes too.
        self.ram[usize::from(address)] = value;
        if address & 0xFFF0 == 0xF0 {
            self.write_register(address, value);
        }
    }

    #[inline(always)]
    pub(crate) fn fetch(&mut self) -> u8 {
        let value = self.ram[usize::from(self.smp.pc)];
        self.smp.pc = self.smp.pc.wrapping_add(1);
        value
    }

    #[inline(always)]
    pub(crate) fn fetch_word(&mut self) -> u16 {
        let low = self.fetch();
        u16::from_le_bytes([low, self.fetch()])
    }

    #[inline(always)]
    pub(crate) fn dp(&self, offset: u8) -> u16 {
        self.smp.page | u16::from(offset)
    }

    /// Fetches a direct-page operand address.
    #[inline(always)]
    pub(crate) fn fetch_dp(&mut self) -> u16 {
        let offset = self.fetch();
        self.dp(offset)
    }

    #[inline(always)]
    pub(crate) fn fetch_dp_indexed(&mut self, index: u8) -> u16 {
        let offset = self.fetch().wrapping_add(index);
        self.dp(offset)
    }

    /// Word in the direct page; the high byte wraps inside the page.
    #[inline(always)]
    pub(crate) fn read_dp_word(&mut self, address: u16) -> u16 {
        let low = self.read(address);
        let high = self.read(address & 0xFF00 | address.wrapping_add(1) & 0xFF);
        u16::from_le_bytes([low, high])
    }

    #[inline(always)]
    pub(crate) fn push(&mut self, value: u8) {
        self.dirty = true;
        self.ram[0x100 | usize::from(self.smp.sp)] = value;
        self.smp.sp = self.smp.sp.wrapping_sub(1);
    }

    #[inline(always)]
    pub(crate) fn pop(&mut self) -> u8 {
        self.smp.sp = self.smp.sp.wrapping_add(1);
        self.ram[0x100 | usize::from(self.smp.sp)]
    }

    pub(crate) fn push_word(&mut self, value: u16) {
        self.push((value >> 8) as u8);
        self.push(value as u8);
    }

    pub(crate) fn pop_word(&mut self) -> u16 {
        let low = self.pop();
        u16::from_le_bytes([low, self.pop()])
    }

    /// `a OP b`; CMP returns `a` unchanged.
    #[inline(always)]
    pub(crate) fn alu<const OP: u8>(&mut self, a: u8, b: u8) -> u8 {
        match OP {
            OR => self.smp.nz(a | b),
            AND => self.smp.nz(a & b),
            EOR => self.smp.nz(a ^ b),
            CMP => {
                self.smp.carry = a >= b;
                self.smp.nz(a.wrapping_sub(b));
                a
            }
            ADC => self.add(a, b),
            _ => self.add(a, !b),
        }
    }

    #[inline(always)]
    fn add(&mut self, a: u8, b: u8) -> u8 {
        let carry = u16::from(self.smp.carry);
        let sum = u16::from(a) + u16::from(b) + carry;
        let result = sum as u8;
        self.smp.half = (a & 0xF) + (b & 0xF) + carry as u8 > 0xF;
        self.smp.overflow = !(a ^ b) & (a ^ result) & 0x80 != 0;
        self.smp.carry = sum > 0xFF;
        self.smp.nz(result)
    }

    pub(crate) fn ya(&self) -> u16 {
        u16::from_le_bytes([self.smp.a, self.smp.y])
    }

    pub(crate) fn set_ya(&mut self, value: u16) {
        [self.smp.a, self.smp.y] = value.to_le_bytes();
    }

    pub(crate) fn add_word(&mut self, value: u16, subtract: bool) {
        let ya = self.ya();
        self.smp.carry = subtract;
        let value = if subtract { !value } else { value };
        let low = self.add(ya as u8, value as u8);
        let high = self.add((ya >> 8) as u8, (value >> 8) as u8);
        self.set_ya(u16::from_le_bytes([low, high]));
        self.smp.zero = low == 0 && high == 0;
    }

    /// DIV YA,X including the hardware's odd results when the quotient overflows.
    pub(crate) fn divide(&mut self) {
        let ya = u32::from(self.ya());
        let (x, y) = (u32::from(self.smp.x), self.smp.y);
        self.smp.overflow = y >= self.smp.x;
        self.smp.half = y & 0xF >= self.smp.x & 0xF;
        let (quotient, remainder) = if u32::from(y) < x << 1 {
            (ya / x, ya % x)
        } else {
            let over = ya - (x << 9);
            (255 - over / (256 - x), x + over % (256 - x))
        };
        self.smp.a = quotient as u8;
        self.smp.y = remainder as u8;
        self.smp.nz(quotient as u8);
    }

    pub(crate) fn decimal_adjust(&mut self, subtract: bool) {
        let a = self.smp.a;
        let mut result = a;
        if subtract {
            if !self.smp.carry || a > 0x99 {
                result = result.wrapping_sub(0x60);
                self.smp.carry = false;
            }
            if !self.smp.half || a & 0xF > 9 {
                result = result.wrapping_sub(6);
            }
        } else {
            if self.smp.carry || a > 0x99 {
                result = result.wrapping_add(0x60);
                self.smp.carry = true;
            }
            if self.smp.half || a & 0xF > 9 {
                result = result.wrapping_add(6);
            }
        }
        self.smp.a = self.smp.nz(result);
    }
}
