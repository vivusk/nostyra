//! Shifts and single bits (prefix CB).

use super::alu::SZP;
use super::{Z80Bus, CARRY, F, H, HALF, HL, PARITY, SIGN, XY, Z80, ZERO};

impl Z80 {
    fn test_bit(&mut self, opcode: u8, value: u8, xy_source: u8) {
        let bit = value & 1 << (opcode >> 3 & 7);
        self.r[F] = self.r[F] & CARRY
            | HALF
            | bit & SIGN
            | if bit == 0 { ZERO | PARITY } else { 0 }
            | xy_source & XY;
    }

    #[inline]
    fn change_bits(&mut self, opcode: u8, value: u8) -> u8 {
        let bit = 1 << (opcode >> 3 & 7);
        match opcode >> 6 {
            0 => self.rotate(opcode >> 3, value),
            2 => value & !bit,
            _ => value | bit,
        }
    }

    pub(super) fn execute_cb<BUS: Z80Bus>(&mut self, bus: &mut BUS) {
        let opcode = self.fetch_opcode(bus);
        self.clock += 4;
        let number = opcode & 7;
        if number != 6 {
            let value = self.r[usize::from(number)];
            if opcode >> 6 == 1 {
                self.test_bit(opcode, value, value);
            } else {
                self.r[usize::from(number)] = self.change_bits(opcode, value);
            }
            return;
        }
        let address = self.pair(H);
        self.clock += 4;
        let value = bus.read(address, self.clock);
        if opcode >> 6 == 1 {
            self.test_bit(opcode, value, (self.wz >> 8) as u8);
        } else {
            self.clock += 3;
            let result = self.change_bits(opcode, value);
            bus.write(address, result, self.clock);
        }
    }

    /// DD CB d op: always works on memory; the result also goes to a register.
    pub(super) fn execute_index_cb<BUS: Z80Bus, const I: usize>(&mut self, bus: &mut BUS) {
        debug_assert!(I != HL);
        let address = self.operand::<BUS, I>(bus);
        let opcode = self.fetch(bus);
        self.clock += 4;
        let value = bus.read(address, self.clock);
        if opcode >> 6 == 1 {
            self.test_bit(opcode, value, (address >> 8) as u8);
            return;
        }
        self.clock += 3;
        let result = self.change_bits(opcode, value);
        bus.write(address, result, self.clock);
        if opcode & 7 != 6 {
            self.r[usize::from(opcode & 7)] = result;
        }
    }

    /// RLD and RRD: decimal digits move between A and memory.
    pub(super) fn rotate_digits<BUS: Z80Bus>(&mut self, bus: &mut BUS, left: bool) {
        let address = self.pair(H);
        let value = bus.read(address, self.clock);
        let a = self.r[super::A];
        let (memory, digit) = if left {
            (value << 4 | a & 0xF, value >> 4)
        } else {
            (a << 4 | value >> 4, value & 0xF)
        };
        bus.write(address, memory, self.clock);
        let result = a & 0xF0 | digit;
        self.r[super::A] = result;
        self.r[F] = self.r[F] & CARRY | SZP[usize::from(result)];
        self.wz = address.wrapping_add(1);
    }
}
