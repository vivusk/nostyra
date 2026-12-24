//! Block transfers, searches and block input / output.

use super::alu::{SZ, SZP};
use super::{Z80Bus, A, B, C, CARRY, D, F, H, HALF, PARITY, SIGN, SUBTRACT, XY, Z80, ZERO};

impl Z80 {
    /// ED A0 to BB. Repeating ones start again at the same instruction until done, so
    /// interrupts get their turn.
    pub(super) fn block<BUS: Z80Bus>(&mut self, bus: &mut BUS, opcode: u8) {
        let step = if opcode & 8 == 0 { 1 } else { u16::MAX };
        let repeat = opcode & 0x10 != 0;
        let again = match opcode & 3 {
            0 => self.transfer(bus, step),
            1 => self.search(bus, step),
            2 => self.block_input(bus, step),
            _ => self.block_output(bus, step),
        };
        if repeat && again {
            self.pc = self.pc.wrapping_sub(2);
            self.clock += 5;
            self.r[F] = self.r[F] & !XY | (self.pc >> 8) as u8 & XY;
            self.wz = self.pc.wrapping_add(1);
            if opcode & 2 != 0 {
                self.interrupted_io_flags();
            }
        }
    }

    fn transfer<BUS: Z80Bus>(&mut self, bus: &mut BUS, step: u16) -> bool {
        let (source, target) = (self.pair(H), self.pair(D));
        let value = bus.read(source, self.clock);
        bus.write(target, value, self.clock);
        self.set_pair(H, source.wrapping_add(step));
        self.set_pair(D, target.wrapping_add(step));
        let left = self.pair(B).wrapping_sub(1);
        self.set_pair(B, left);
        let sum = value.wrapping_add(self.r[A]);
        self.r[F] = self.r[F] & (SIGN | ZERO | CARRY)
            | if left != 0 { PARITY } else { 0 }
            | sum & 8
            | (sum & 2) << 4;
        left != 0
    }

    fn search<BUS: Z80Bus>(&mut self, bus: &mut BUS, step: u16) -> bool {
        let source = self.pair(H);
        let value = bus.read(source, self.clock);
        self.set_pair(H, source.wrapping_add(step));
        self.wz = self.wz.wrapping_add(step);
        let left = self.pair(B).wrapping_sub(1);
        self.set_pair(B, left);
        let result = self.r[A].wrapping_sub(value);
        let half = (self.r[A] ^ value ^ result) & HALF;
        let sum = result.wrapping_sub(half >> 4);
        self.r[F] = self.r[F] & CARRY
            | SUBTRACT
            | SZ[usize::from(result)] & (SIGN | ZERO)
            | half
            | if left != 0 { PARITY } else { 0 }
            | sum & 8
            | (sum & 2) << 4;
        left != 0 && result != 0
    }

    fn block_input<BUS: Z80Bus>(&mut self, bus: &mut BUS, step: u16) -> bool {
        let port = self.pair(B);
        let value = bus.input(port, self.clock);
        self.wz = port.wrapping_add(step);
        let target = self.pair(H);
        bus.write(target, value, self.clock);
        self.set_pair(H, target.wrapping_add(step));
        self.r[B] = self.r[B].wrapping_sub(1);
        let other = self.r[C].wrapping_add(step as u8);
        self.block_io_flags(value, other);
        self.r[B] != 0
    }

    fn block_output<BUS: Z80Bus>(&mut self, bus: &mut BUS, step: u16) -> bool {
        let source = self.pair(H);
        let value = bus.read(source, self.clock);
        self.r[B] = self.r[B].wrapping_sub(1);
        let port = self.pair(B);
        bus.output(port, value, self.clock);
        self.wz = port.wrapping_add(step);
        self.set_pair(H, source.wrapping_add(step));
        self.block_io_flags(value, self.pair(H) as u8);
        self.r[B] != 0
    }

    fn block_io_flags(&mut self, value: u8, other: u8) {
        let sum = u16::from(value) + u16::from(other);
        let parity = (sum as u8 & 7) ^ self.r[B];
        self.r[F] = SZ[usize::from(self.r[B])]
            | if value & 0x80 != 0 { SUBTRACT } else { 0 }
            | if sum > 0xFF { HALF | CARRY } else { 0 }
            | SZP[usize::from(parity)] & PARITY;
    }

    /// What the flags look like between two rounds of a repeating input or output.
    fn interrupted_io_flags(&mut self) {
        let b = self.r[B];
        let flags = self.r[F];
        let odd = |value: u8| PARITY ^ SZP[usize::from(value & 7)] & PARITY;
        self.r[F] = if flags & CARRY == 0 {
            flags ^ odd(b)
        } else if flags & SUBTRACT != 0 {
            let half = if b & 0xF == 0 { HALF } else { 0 };
            (flags ^ odd(b.wrapping_sub(1))) & !HALF | half
        } else {
            let half = if b & 0xF == 0xF { HALF } else { 0 };
            (flags ^ odd(b.wrapping_add(1))) & !HALF | half
        };
    }
}
