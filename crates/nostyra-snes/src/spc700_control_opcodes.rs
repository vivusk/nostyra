//! SPC700 bit operations, 16-bit arithmetic, calls and flag instructions.

use crate::apu::Apu;

impl Apu {
    pub(crate) fn execute_other(&mut self, opcode: u8) {
        match opcode {
            // SET1 / CLR1, BBS / BBC, TCALL: the operand number sits in bits 5-7 / 4-7.
            _ if opcode & 0x1F == 0x02 => self.change_bit(opcode >> 5, true),
            _ if opcode & 0x1F == 0x12 => self.change_bit(opcode >> 5, false),
            _ if opcode & 0x1F == 0x03 => self.branch_on_bit(opcode >> 5, true),
            _ if opcode & 0x1F == 0x13 => self.branch_on_bit(opcode >> 5, false),
            _ if opcode & 0x0F == 0x01 => {
                let vector = 0xFFDE - 2 * u16::from(opcode >> 4);
                self.call_vector(vector);
            }
            0x2E => {
                let address = self.fetch_dp();
                self.compare_and_branch(address);
            }
            0xDE => {
                let address = self.fetch_dp_indexed(self.smp.x);
                self.compare_and_branch(address);
            }
            0x6E => {
                let address = self.fetch_dp();
                let value = self.read(address).wrapping_sub(1);
                self.write(address, value);
                self.branch(value != 0);
            }
            0xFE => {
                self.smp.y = self.smp.y.wrapping_sub(1);
                self.branch(self.smp.y != 0);
            }
            0x5F => self.smp.pc = self.fetch_word(),
            0x1F => {
                let pointer = self.fetch_word().wrapping_add(u16::from(self.smp.x));
                self.smp.pc = self.read_word(pointer);
            }
            0x3F => {
                let target = self.fetch_word();
                self.push_word(self.smp.pc);
                self.smp.pc = target;
            }
            0x4F => {
                let target = 0xFF00 | u16::from(self.fetch());
                self.push_word(self.smp.pc);
                self.smp.pc = target;
            }
            0x6F => self.smp.pc = self.pop_word(),
            0x7F => {
                let status = self.pop();
                self.smp.set_status(status);
                self.smp.pc = self.pop_word();
            }
            0x0F => {
                self.push_word(self.smp.pc);
                self.push(self.smp.status());
                self.smp.brk = true;
                self.smp.irq_on = false;
                self.smp.pc = self.read_word(0xFFDE);
            }
            0x0D => self.push(self.smp.status()),
            0x2D => self.push(self.smp.a),
            0x4D => self.push(self.smp.x),
            0x6D => self.push(self.smp.y),
            0x8E => {
                let status = self.pop();
                self.smp.set_status(status);
            }
            0xAE => self.smp.a = self.pop(),
            0xCE => self.smp.x = self.pop(),
            0xEE => self.smp.y = self.pop(),
            0x20 => self.smp.page = 0,
            0x40 => self.smp.page = 0x100,
            0x60 => self.smp.carry = false,
            0x80 => self.smp.carry = true,
            0xED => self.smp.carry = !self.smp.carry,
            0xE0 => (self.smp.overflow, self.smp.half) = (false, false),
            0xA0 => self.smp.irq_on = true,
            0xC0 => self.smp.irq_on = false,
            0x9F => self.smp.a = self.smp.nz(self.smp.a.rotate_left(4)),
            0xDF => self.decimal_adjust(false),
            0xBE => self.decimal_adjust(true),
            0xCF => {
                let product = u16::from(self.smp.y) * u16::from(self.smp.a);
                self.set_ya(product);
                self.smp.nz(self.smp.y);
            }
            0x9E => self.divide(),
            0x0E | 0x4E => self.test_and_change(opcode == 0x0E),
            // SLEEP and STOP: nothing on the SNES can wake the SPC700 again.
            0xEF | 0xFF => {
                self.smp.pc = self.smp.pc.wrapping_sub(1);
                self.cycles = self.cycles.max(self.target);
            }
            0x00 => {}
            _ => self.execute_word(opcode),
        }
    }

    fn execute_word(&mut self, opcode: u8) {
        if opcode & 0x1F == 0x0A {
            return self.carry_bit(opcode >> 5);
        }
        let address = self.fetch_dp();
        match opcode {
            0x3A | 0x1A => {
                let step = if opcode == 0x3A { 1 } else { 0xFFFF };
                let value = self.read_dp_word(address).wrapping_add(step);
                self.write_dp_word(address, value);
                self.smp.nz16(value);
            }
            0xBA => {
                let value = self.read_dp_word(address);
                self.set_ya(value);
                self.smp.nz16(value);
            }
            0xDA => self.write_dp_word(address, self.ya()),
            0x7A | 0x9A => {
                let value = self.read_dp_word(address);
                self.add_word(value, opcode == 0x9A);
            }
            // $5A: CMPW YA,dp.
            _ => {
                let (ya, value) = (self.ya(), self.read_dp_word(address));
                self.smp.carry = ya >= value;
                self.smp.nz16(ya.wrapping_sub(value));
            }
        }
    }

    fn read_word(&mut self, address: u16) -> u16 {
        let low = self.read(address);
        u16::from_le_bytes([low, self.read(address.wrapping_add(1))])
    }

    fn write_dp_word(&mut self, address: u16, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.write(address, low);
        self.write(address & 0xFF00 | address.wrapping_add(1) & 0xFF, high);
    }

    fn call_vector(&mut self, vector: u16) {
        self.push_word(self.smp.pc);
        self.smp.pc = self.read_word(vector);
    }

    fn change_bit(&mut self, bit: u8, set: bool) {
        let address = self.fetch_dp();
        let value = self.read(address);
        let mask = 1 << bit;
        self.write(address, if set { value | mask } else { value & !mask });
    }

    fn branch_on_bit(&mut self, bit: u8, set: bool) {
        let address = self.fetch_dp();
        let value = self.read(address);
        self.branch((value >> bit & 1 != 0) == set);
    }

    fn compare_and_branch(&mut self, address: u16) {
        let value = self.read(address);
        self.branch(value != self.smp.a);
    }

    fn test_and_change(&mut self, set: bool) {
        let address = self.fetch_word();
        let value = self.read(address);
        let a = self.smp.a;
        self.smp.nz(a.wrapping_sub(value));
        self.write(address, if set { value | a } else { value & !a });
    }

    /// Carry and single-bit operations on a 13-bit address with a 3-bit bit number.
    fn carry_bit(&mut self, operation: u8) {
        let operand = self.fetch_word();
        let (address, bit) = (operand & 0x1FFF, operand >> 13);
        let value = self.read(address);
        let set = value >> bit & 1 != 0;
        match operation {
            0 => self.smp.carry |= set,
            1 => self.smp.carry |= !set,
            2 => self.smp.carry &= set,
            3 => self.smp.carry &= !set,
            4 => self.smp.carry ^= set,
            5 => self.smp.carry = set,
            6 => {
                let cleared = value & !(1 << bit);
                self.write(address, cleared | u8::from(self.smp.carry) << bit);
            }
            _ => self.write(address, value ^ 1 << bit),
        }
    }
}
