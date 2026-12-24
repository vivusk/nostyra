//! Moving data.

use super::address::*;
use super::size::{Long, Size, Word};
use super::{M68k, M68kBus, SP};

/// Cycles to write the destination of a MOVE.
const fn store_cycles<S: Size>(mode: u8) -> i32 {
    match mode {
        PREDECREMENT => cycles::<S>(INDIRECT),
        mode => cycles::<S>(mode),
    }
}

impl M68k {
    #[inline]
    pub(super) fn logic_flags<S: Size>(&mut self, result: u32) {
        self.n = S::top(result);
        self.z = self.n;
        self.v = 0;
        self.c = 0;
    }

    pub(super) fn op_move<BUS: M68kBus, S: Size, const FROM: u8, const TO: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(const { 4 + cycles::<S>(FROM) + store_cycles::<S>(TO) });
        let value = self.operand::<BUS, S, FROM>(bus, opcode);
        self.logic_flags::<S>(value);
        if TO == DATA {
            S::merge(&mut self.r[upper(opcode)], value);
        } else {
            let address = self.address::<BUS, S, TO>(bus, opcode >> 9);
            S::write(self, bus, address, value);
        }
    }

    pub(super) fn op_movea<BUS: M68kBus, S: Size, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(const { 4 + cycles::<S>(M) });
        let value = self.operand::<BUS, S, M>(bus, opcode);
        self.r[upper(opcode) | 8] = S::sign_extend(value);
    }

    pub(super) fn op_moveq<BUS: M68kBus>(&mut self, _: &mut BUS, opcode: u16) {
        self.spend(4);
        let value = opcode as i8 as u32;
        self.r[upper(opcode)] = value;
        self.logic_flags::<Long>(value);
    }

    pub(super) fn op_lea<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(
            const {
                match M {
                    INDEXED | PC_INDEXED => 12,
                    mode => cycles::<Word>(mode),
                }
            },
        );
        self.r[upper(opcode) | 8] = self.address::<BUS, Word, M>(bus, opcode);
    }

    pub(super) fn op_pea<BUS: M68kBus, const M: u8>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(
            const {
                match M {
                    INDEXED | PC_INDEXED => 20,
                    mode => 8 + cycles::<Word>(mode),
                }
            },
        );
        let address = self.address::<BUS, Word, M>(bus, opcode);
        self.push32(bus, address);
    }

    /// Several registers to memory.
    pub(super) fn op_movem_store<BUS: M68kBus, S: Size, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let list = self.fetch(bus);
        let count = list.count_ones() as i32;
        self.spend(count * S::BYTES as i32 * 2 + const { movem_cycles(M) });
        if M == PREDECREMENT {
            // The list runs backwards, and so do the addresses.
            let register = usize::from(opcode & 7) | 8;
            let mut address = self.r[register];
            for bit in (0..16).filter(|bit| list >> bit & 1 != 0) {
                address = address.wrapping_sub(S::BYTES);
                S::write(self, bus, address, self.r[15 - bit]);
            }
            self.r[register] = address;
        } else {
            let mut address = self.address::<BUS, S, M>(bus, opcode);
            for register in (0..16).filter(|bit| list >> bit & 1 != 0) {
                S::write(self, bus, address, self.r[register]);
                address = address.wrapping_add(S::BYTES);
            }
        }
    }

    /// Several registers from memory.
    pub(super) fn op_movem_load<BUS: M68kBus, S: Size, const M: u8>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        let list = self.fetch(bus);
        let count = list.count_ones() as i32;
        self.spend(count * S::BYTES as i32 * 2 + const { 4 + movem_cycles(M) });
        let base = usize::from(opcode & 7) | 8;
        let mut address = if M == POSTINCREMENT {
            self.r[base]
        } else {
            self.address::<BUS, S, M>(bus, opcode)
        };
        for register in (0..16).filter(|bit| list >> bit & 1 != 0) {
            let value = S::read(self, bus, address);
            self.r[register] = S::sign_extend(value);
            address = address.wrapping_add(S::BYTES);
        }
        if M == POSTINCREMENT {
            self.r[base] = address;
        }
    }

    /// MOVEP: every other byte of memory.
    pub(super) fn op_movep<BUS: M68kBus, S: Size, const STORE: bool>(
        &mut self,
        bus: &mut BUS,
        opcode: u16,
    ) {
        self.spend(8 + S::BYTES as i32 * 4);
        let address = self.address::<BUS, S, DISPLACED>(bus, opcode);
        let register = upper(opcode);
        let places = (0..S::BYTES).map(|i| (address.wrapping_add(i * 2), S::BITS - 8 - i * 8));
        if STORE {
            let value = self.r[register];
            for (address, shift) in places {
                bus.write8(address, (value >> shift) as u8, &mut self.time);
            }
        } else {
            let value = places.fold(0, |value, (address, shift)| {
                value | u32::from(bus.read8(address, &mut self.time)) << shift
            });
            S::merge(&mut self.r[register], value);
        }
    }

    pub(super) fn op_exg<BUS: M68kBus>(&mut self, _: &mut BUS, opcode: u16) {
        self.spend(6);
        let (x, y) = (upper(opcode), usize::from(opcode & 7));
        let (x, y) = match opcode >> 3 & 0x1F {
            0x08 => (x, y),
            0x09 => (x | 8, y | 8),
            _ => (x, y | 8),
        };
        self.r.swap(x, y);
    }

    pub(super) fn op_swap<BUS: M68kBus>(&mut self, _: &mut BUS, opcode: u16) {
        self.spend(4);
        let register = &mut self.r[usize::from(opcode & 7)];
        *register = register.rotate_left(16);
        let value = *register;
        self.logic_flags::<Long>(value);
    }

    pub(super) fn op_ext_word<BUS: M68kBus>(&mut self, _: &mut BUS, opcode: u16) {
        self.spend(4);
        let register = usize::from(opcode & 7);
        let value = self.r[register] as i8 as u32;
        Word::merge(&mut self.r[register], value);
        self.logic_flags::<Word>(value);
    }

    pub(super) fn op_ext_long<BUS: M68kBus>(&mut self, _: &mut BUS, opcode: u16) {
        self.spend(4);
        let register = usize::from(opcode & 7);
        let value = self.r[register] as i16 as u32;
        self.r[register] = value;
        self.logic_flags::<Long>(value);
    }

    pub(super) fn op_link<BUS: M68kBus>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(16);
        let register = usize::from(opcode & 7) | 8;
        let distance = self.fetch(bus) as i16;
        if register == SP {
            // It pushes the value it already lowered.
            self.push32(bus, self.r[SP].wrapping_sub(4));
        } else {
            self.push32(bus, self.r[register]);
        }
        self.r[register] = self.r[SP];
        self.r[SP] = self.r[SP].wrapping_add_signed(distance.into());
    }

    pub(super) fn op_unlk<BUS: M68kBus>(&mut self, bus: &mut BUS, opcode: u16) {
        self.spend(12);
        let register = usize::from(opcode & 7) | 8;
        self.r[SP] = self.r[register];
        self.r[register] = self.pop32(bus);
    }
}

/// Cycles of a MOVEM to memory without the registers.
const fn movem_cycles(mode: u8) -> i32 {
    match mode {
        INDIRECT | POSTINCREMENT | PREDECREMENT => 8,
        mode => 4 + cycles::<Word>(mode),
    }
}
