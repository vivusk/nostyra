//! The unprefixed instructions, and those behind DD and FD, where IX or IY takes the place
//! of HL.

use super::{
    Z80Bus, A, B, CARRY, D, F, H, HALF, HL, IX, IY, PARITY, SIGN, SUBTRACT, XY, Z80, ZERO,
};

/// Cycles of every unprefixed instruction; jumps that are taken add theirs.
const CYCLES: [u8; 256] = [
    4, 10, 7, 6, 4, 4, 7, 4, 4, 11, 7, 6, 4, 4, 7, 4, //
    8, 10, 7, 6, 4, 4, 7, 4, 12, 11, 7, 6, 4, 4, 7, 4, //
    7, 10, 16, 6, 4, 4, 7, 4, 7, 11, 16, 6, 4, 4, 7, 4, //
    7, 10, 13, 6, 11, 11, 10, 4, 7, 11, 13, 6, 4, 4, 7, 4, //
    4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, //
    4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, //
    4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, //
    7, 7, 7, 7, 7, 7, 4, 7, 4, 4, 4, 4, 4, 4, 7, 4, //
    4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, //
    4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, //
    4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, //
    4, 4, 4, 4, 4, 4, 7, 4, 4, 4, 4, 4, 4, 4, 7, 4, //
    5, 10, 10, 10, 10, 11, 7, 11, 5, 10, 10, 4, 10, 17, 7, 11, //
    5, 10, 10, 11, 10, 11, 7, 11, 5, 4, 10, 11, 10, 4, 7, 11, //
    5, 10, 10, 19, 10, 11, 7, 11, 5, 4, 10, 4, 10, 4, 7, 11, //
    5, 10, 10, 4, 10, 11, 7, 11, 5, 6, 10, 4, 10, 4, 7, 11,
];

impl Z80 {
    /// NZ, Z, NC, C, PO, PE, P and M by their numbers.
    #[inline]
    fn condition(&self, number: u8) -> bool {
        const FLAG: [u8; 4] = [ZERO, CARRY, PARITY, SIGN];
        let set = self.r[F] & FLAG[usize::from(number >> 1 & 3)] != 0;
        set == (number & 1 != 0)
    }

    #[inline]
    fn relative_jump<BUS: Z80Bus>(&mut self, bus: &mut BUS, take: bool) {
        let distance = self.fetch(bus) as i8;
        if take {
            let from = self.pc;
            self.pc = from.wrapping_add_signed(distance.into());
            self.wz = self.pc;
            match distance {
                -3 | -5 => self.count_down(bus, -distance as u16 - 2, 12),
                ..0 => self.jumped(bus, from),
                _ => {}
            }
        }
    }

    #[inline]
    fn call<BUS: Z80Bus>(&mut self, bus: &mut BUS, target: u16) {
        self.push(bus, self.pc);
        self.pc = target;
        self.wz = target;
    }

    #[inline]
    pub(super) fn execute<BUS: Z80Bus, const I: usize>(&mut self, bus: &mut BUS, opcode: u8) {
        self.clock += i32::from(CYCLES[usize::from(opcode)]);
        let number = opcode >> 3 & 7;
        match opcode {
            0x00 => {}
            0x01 | 0x11 | 0x21 | 0x31 => {
                let value = self.fetch16(bus);
                self.set_pair_or_sp::<I>(opcode >> 4, value);
            }
            0x02 | 0x12 => {
                let address = self.pair(usize::from(opcode >> 4) * 2);
                bus.write(address, self.r[A], self.clock);
                self.wz = u16::from_be_bytes([self.r[A], (address as u8).wrapping_add(1)]);
            }
            0x0A | 0x1A => {
                let address = self.pair(usize::from(opcode >> 4) * 2);
                self.r[A] = bus.read(address, self.clock);
                self.wz = address.wrapping_add(1);
            }
            0x03 | 0x13 | 0x23 | 0x33 => {
                let value = self.pair_or_sp::<I>(opcode >> 4).wrapping_add(1);
                self.set_pair_or_sp::<I>(opcode >> 4, value);
            }
            0x0B | 0x1B | 0x2B | 0x3B => {
                let value = self.pair_or_sp::<I>(opcode >> 4).wrapping_sub(1);
                self.set_pair_or_sp::<I>(opcode >> 4, value);
            }
            0x09 | 0x19 | 0x29 | 0x39 => {
                let sum = self.add16(self.hl::<I>(), self.pair_or_sp::<I>(opcode >> 4));
                self.set_hl::<I>(sum);
            }
            0x34 | 0x35 => {
                let address = self.operand::<BUS, I>(bus);
                let value = bus.read(address, self.clock);
                let result = if opcode == 0x34 {
                    self.increment(value)
                } else {
                    self.decrement(value)
                };
                bus.write(address, result, self.clock);
            }
            0x36 => {
                let address = self.operand::<BUS, I>(bus);
                if I != HL {
                    self.clock -= 3;
                }
                let value = self.fetch(bus);
                bus.write(address, value, self.clock);
            }
            0x07 | 0x0F | 0x17 | 0x1F => self.rotate_a(number),
            0x08 => {
                std::mem::swap(&mut self.r[A], &mut self.shadow[A]);
                std::mem::swap(&mut self.r[F], &mut self.shadow[F]);
            }
            0x10 => {
                let count = self.r[B];
                let distance = self.fetch(bus);
                let left = if distance == 0xFE && count != 1 {
                    self.delay(bus, count)
                } else {
                    count.wrapping_sub(1)
                };
                self.r[B] = left;
                if left != 0 {
                    self.clock += 5;
                    self.pc = self.pc.wrapping_add_signed((distance as i8).into());
                    self.wz = self.pc;
                }
            }
            0x18 => self.relative_jump(bus, true),
            0x20 | 0x28 | 0x30 | 0x38 => {
                let take = self.condition(number & 3);
                if take {
                    self.clock += 5;
                }
                self.relative_jump(bus, take);
            }
            0x22 => {
                let address = self.fetch16(bus);
                self.write16(bus, address, self.hl::<I>());
                self.wz = address.wrapping_add(1);
            }
            0x2A => {
                let address = self.fetch16(bus);
                let value = self.read16(bus, address);
                self.set_hl::<I>(value);
                self.wz = address.wrapping_add(1);
            }
            0x32 => {
                let address = self.fetch16(bus);
                bus.write(address, self.r[A], self.clock);
                self.wz = u16::from_be_bytes([self.r[A], (address as u8).wrapping_add(1)]);
            }
            0x3A => {
                let address = self.fetch16(bus);
                self.r[A] = bus.read(address, self.clock);
                self.wz = address.wrapping_add(1);
            }
            0x27 => self.decimal_adjust(),
            0x2F => {
                self.r[A] = !self.r[A];
                self.r[F] =
                    self.r[F] & (SIGN | ZERO | PARITY | CARRY) | HALF | SUBTRACT | self.r[A] & XY;
            }
            0x37 => {
                self.r[F] = self.r[F] & (SIGN | ZERO | PARITY) | CARRY | self.r[A] & XY;
            }
            0x3F => {
                let carry = self.r[F] & CARRY;
                self.r[F] = self.r[F] & (SIGN | ZERO | PARITY)
                    | (carry ^ CARRY)
                    | carry << 4
                    | self.r[A] & XY;
            }
            // The rest of the first quarter: INC r, DEC r and LD r,n.
            0x04..=0x3F => match opcode & 7 {
                4 => {
                    let result = self.increment(self.half::<I>(number));
                    self.set_half::<I>(number, result);
                }
                5 => {
                    let result = self.decrement(self.half::<I>(number));
                    self.set_half::<I>(number, result);
                }
                _ => {
                    let value = self.fetch(bus);
                    self.set_half::<I>(number, value);
                }
            },
            0x76 => self.halted = true,
            0x70..=0x77 => {
                // Next to (IX+d), H and L keep their meaning.
                let address = self.operand::<BUS, I>(bus);
                bus.write(address, self.r[usize::from(opcode & 7)], self.clock);
            }
            0x40..=0x7F if opcode & 7 == 6 => {
                let address = self.operand::<BUS, I>(bus);
                self.r[usize::from(number)] = bus.read(address, self.clock);
            }
            0x40..=0x7F => {
                let value = self.half::<I>(opcode & 7);
                self.set_half::<I>(number, value);
            }
            0x80..=0xBF if opcode & 7 == 6 => {
                let address = self.operand::<BUS, I>(bus);
                let value = bus.read(address, self.clock);
                self.arithmetic(number, value);
            }
            0x80..=0xBF => self.arithmetic(number, self.half::<I>(opcode & 7)),
            0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                let value = self.fetch(bus);
                self.arithmetic(number, value);
            }
            0xC0 | 0xC8 | 0xD0 | 0xD8 | 0xE0 | 0xE8 | 0xF0 | 0xF8 => {
                if self.condition(number) {
                    self.clock += 6;
                    self.pc = self.pop(bus);
                    self.wz = self.pc;
                }
            }
            0xC9 => {
                self.pc = self.pop(bus);
                self.wz = self.pc;
            }
            0xC2 | 0xCA | 0xD2 | 0xDA | 0xE2 | 0xEA | 0xF2 | 0xFA | 0xC3 => {
                let target = self.fetch16(bus);
                self.wz = target;
                if opcode == 0xC3 || self.condition(number) {
                    let from = self.pc;
                    self.pc = target;
                    match from.wrapping_sub(target) {
                        length @ (4 | 6) => self.count_down(bus, length - 3, 10),
                        _ => self.jumped(bus, from),
                    }
                }
            }
            0xC4 | 0xCC | 0xD4 | 0xDC | 0xE4 | 0xEC | 0xF4 | 0xFC => {
                let target = self.fetch16(bus);
                self.wz = target;
                if self.condition(number) {
                    self.clock += 7;
                    self.call(bus, target);
                }
            }
            0xCD => {
                let target = self.fetch16(bus);
                self.call(bus, target);
            }
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => {
                self.call(bus, u16::from(opcode & 0x38));
            }
            0xC1 | 0xD1 | 0xE1 => {
                let value = self.pop(bus);
                self.set_pair_or_sp::<I>(opcode >> 4, value);
            }
            0xF1 => {
                [self.r[A], self.r[F]] = self.pop(bus).to_be_bytes();
            }
            0xC5 | 0xD5 | 0xE5 => {
                let value = self.pair_or_sp::<I>(opcode >> 4);
                self.push(bus, value);
            }
            0xF5 => self.push(bus, u16::from_be_bytes([self.r[A], self.r[F]])),
            0xD3 => {
                let low = self.fetch(bus);
                bus.output(u16::from_be_bytes([self.r[A], low]), self.r[A], self.clock);
                self.wz = u16::from_be_bytes([self.r[A], low.wrapping_add(1)]);
            }
            0xDB => {
                let port = u16::from_be_bytes([self.r[A], self.fetch(bus)]);
                self.r[A] = bus.input(port, self.clock);
                self.wz = port.wrapping_add(1);
            }
            0xD9 => {
                for register in [B, 1, D, 3, H, 5] {
                    std::mem::swap(&mut self.r[register], &mut self.shadow[register]);
                }
            }
            0xE3 => {
                let value = self.read16(bus, self.sp);
                self.write16(bus, self.sp, self.hl::<I>());
                self.set_hl::<I>(value);
                self.wz = value;
            }
            0xE9 => self.pc = self.hl::<I>(),
            0xEB => {
                let (de, hl) = (self.pair(D), self.pair(H));
                self.set_pair(D, hl);
                self.set_pair(H, de);
            }
            0xF9 => self.sp = self.hl::<I>(),
            0xF3 | 0xFB => {
                self.iff1 = opcode == 0xFB;
                self.iff2 = self.iff1;
                if self.iff1 {
                    self.ei_clock = self.clock;
                }
            }
            0xCB if I == HL => self.execute_cb(bus),
            0xCB => self.execute_index_cb::<BUS, I>(bus),
            0xED => self.execute_ed(bus),
            0xDD | 0xFD => self.prefixed(bus, opcode),
        }
    }

    fn prefixed<BUS: Z80Bus>(&mut self, bus: &mut BUS, prefix: u8) {
        let opcode = self.fetch_opcode(bus);
        match (opcode, prefix) {
            // Only the last prefix counts: this one was a pause.
            (0xDD | 0xFD, _) => {
                self.pc = self.pc.wrapping_sub(1);
                self.refresh = self.refresh.wrapping_sub(1);
            }
            (_, 0xDD) => self.execute::<BUS, IX>(bus, opcode),
            _ => self.execute::<BUS, IY>(bus, opcode),
        }
    }
}
