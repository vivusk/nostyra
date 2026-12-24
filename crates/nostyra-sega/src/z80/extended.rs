//! The instructions behind prefix ED.

use super::alu::{SZ, SZP};
use super::{Z80Bus, A, B, CARRY, F, H, HL, PARITY, Z80};

impl Z80 {
    pub(super) fn execute_ed<BUS: Z80Bus>(&mut self, bus: &mut BUS) {
        let opcode = self.fetch_opcode(bus);
        self.clock += 4;
        let number = opcode >> 3 & 7;
        match opcode {
            0x40..=0x7F => match opcode & 7 {
                0 => {
                    self.clock += 4;
                    let port = self.pair(B);
                    let value = bus.input(port, self.clock);
                    self.wz = port.wrapping_add(1);
                    self.r[F] = self.r[F] & CARRY | SZP[usize::from(value)];
                    if number != 6 {
                        self.r[usize::from(number)] = value;
                    }
                }
                1 => {
                    self.clock += 4;
                    let port = self.pair(B);
                    let value = if number == 6 {
                        0
                    } else {
                        self.r[usize::from(number)]
                    };
                    bus.output(port, value, self.clock);
                    self.wz = port.wrapping_add(1);
                }
                2 => {
                    self.clock += 7;
                    let other = self.pair_or_sp::<HL>(opcode >> 4);
                    let result = self.carry16(self.pair(H), other, opcode & 8 == 0);
                    self.set_pair(H, result);
                }
                3 => {
                    let address = self.fetch16(bus);
                    self.clock += 12;
                    if opcode & 8 == 0 {
                        self.write16(bus, address, self.pair_or_sp::<HL>(opcode >> 4));
                    } else {
                        let value = self.read16(bus, address);
                        self.set_pair_or_sp::<HL>(opcode >> 4, value);
                    }
                    self.wz = address.wrapping_add(1);
                }
                4 => {
                    let value = std::mem::take(&mut self.r[A]);
                    self.arithmetic(2, value);
                }
                5 => {
                    // RETI is RETN: nothing on these consoles listens for it.
                    self.clock += 6;
                    self.iff1 = self.iff2;
                    self.pc = self.pop(bus);
                    self.wz = self.pc;
                }
                6 => self.mode = [0, 0, 1, 2][usize::from(number & 3)],
                _ => self.special(bus, number),
            },
            0xA0..=0xBF if opcode & 4 == 0 => {
                self.clock += 8;
                self.block(bus, opcode);
            }
            _ => {}
        }
    }

    fn special<BUS: Z80Bus>(&mut self, bus: &mut BUS, number: u8) {
        match number {
            0 => {
                self.clock += 1;
                self.i = self.r[A];
            }
            1 => {
                self.clock += 1;
                self.refresh = self.r[A];
                self.refresh_high = self.r[A] & 0x80;
            }
            2 | 3 => {
                self.clock += 1;
                let value = if number == 2 {
                    self.i
                } else {
                    // The counter is different in each pass of a loop.
                    self.idle.forget();
                    self.refresh & 0x7F | self.refresh_high
                };
                self.r[A] = value;
                self.r[F] =
                    self.r[F] & CARRY | SZ[usize::from(value)] | if self.iff2 { PARITY } else { 0 };
            }
            4 | 5 => {
                self.clock += 10;
                self.rotate_digits(bus, number == 5);
            }
            _ => {}
        }
    }
}
