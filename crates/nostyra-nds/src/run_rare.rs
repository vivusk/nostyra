//! What the main loop leaves to functions: block transfers, status registers, exceptions,
//! and arithmetic that only the ARM9 has.

use crate::bios;
use crate::console::Console;
use crate::cpu::{Cpu, THUMB, UNDEFINED, USER};
use crate::decode_arm::{decode_arm, pick};
use crate::decode_thumb::decode_thumb;
use crate::memory::CODE;
use crate::op::{block, shift, Kind, Op};
use crate::run::shifted_with_carry;

impl Cpu {
    /// SMLAxy, SMLAWy, SMULWy, SMLALxy and SMULxy.
    pub fn multiply_halves(&mut self, opcode: u32) {
        let register = |at: u32| (opcode >> at & 15) as u8;
        let half = |value: u32, upper: bool| {
            i64::from(if upper {
                (value >> 16) as i16
            } else {
                value as i16
            })
        };
        let (rd, rn, rs, rm) = (register(16), register(12), register(8), register(0));
        let (x, y) = (opcode >> 5 & 1 != 0, opcode >> 6 & 1 != 0);
        let second = half(self.reg(rs), y);
        let accumulate = |cpu: &mut Self, product: i32| {
            let (sum, over) = product.overflowing_add(cpu.reg(rn) as i32);
            cpu.q |= over;
            cpu.set_reg(rd, sum as u32);
        };
        match opcode >> 21 & 3 {
            0 => accumulate(self, (half(self.reg(rm), x) * second) as i32),
            1 => {
                let product = ((i64::from(self.reg(rm) as i32) * second) >> 16) as i32;
                if x {
                    self.set_reg(rd, product as u32);
                } else {
                    accumulate(self, product);
                }
            }
            2 => {
                let old = u64::from(self.reg(rd)) << 32 | u64::from(self.reg(rn));
                let sum = old.wrapping_add((half(self.reg(rm), x) * second) as u64);
                self.set_reg(rn, sum as u32);
                self.set_reg(rd, (sum >> 32) as u32);
            }
            _ => self.set_reg(rd, (half(self.reg(rm), x) * second) as u32),
        }
    }

    /// QADD, QSUB, QDADD and QDSUB.
    pub fn saturate(&mut self, opcode: u32) {
        let register = |at: u32| (opcode >> at & 15) as u8;
        let first = self.reg(register(0)) as i32;
        let mut second = self.reg(register(16)) as i32;
        if opcode >> 22 & 1 != 0 {
            self.q |= second.checked_mul(2).is_none();
            second = second.saturating_mul(2);
        }
        let (exact, result) = if opcode >> 21 & 1 != 0 {
            (first.checked_sub(second), first.saturating_sub(second))
        } else {
            (first.checked_add(second), first.saturating_add(second))
        };
        self.q |= exact.is_none();
        self.set_reg(register(12), result as u32);
    }
}

impl Console {
    /// Decodes the instruction at a place in the page being run.
    #[inline(never)]
    pub(crate) fn decode_at<const SIDE: usize>(&mut self, at: usize) {
        let address = self.cores[SIDE].code.address(at);
        let thumb = self.cores[SIDE].cpu.thumb;
        let nine = SIDE == 0;
        let place = self.memory.place(SIDE, address);
        let read = |console: &mut Self, address| match place {
            Some(place) => console.memory.word(place),
            None => u32::from_le_bytes(console.load_slowly::<SIDE, 4>(address, 0).0),
        };
        let opcode = read(self, address & !3);
        let mut op = if let Some(service) = bios::service_at(SIDE, address) {
            Op::new(Kind::Service, [0; 4], service)
        } else if thumb {
            decode_thumb((opcode >> (8 * (address & 2))) as u16, address, nine)
        } else {
            decode_arm(opcode, address, nine)
        };
        // Fetching: nothing extra from tightly coupled memory, work RAM of the ARM7 and
        // main memory through the cache.
        let fetch = match address >> 24 {
            0..=1 | 0xFF => 0,
            2 if nine => match self.memory.map.cached[(address >> 18 & 63) as usize] {
                0 => 17 >> u32::from(thumb),
                _ => 0,
            },
            2 => u32::from(!thumb),
            3 if !nine => 0,
            _ if nine => 7 >> u32::from(thumb),
            _ => u32::from(!thumb),
        };
        op.cost = ((u32::from(op.cost) + fetch) << SIDE).min(255) as u8;
        if let Some(place) = place {
            let size = if thumb { 2 } else { 4 };
            self.memory.mark(place, size, CODE[SIDE]);
        }
        let ops = &mut self.cores[SIDE].code.ops;
        ops[at] = op;
        if op.kind == Kind::Careful {
            ops[at + 1] = Op {
                kind: op.inner,
                cost: 0,
                ..op
            };
        }
    }

    /// Any calculation with R15 as its destination. Gives the address to go to.
    pub(crate) fn calculate_pc<const SIDE: usize>(&mut self, opcode: u32) -> u32 {
        let kind = (opcode >> 21 & 15) as u8;
        let register = |at: u32| (opcode >> at & 15) as u8;
        let cpu = &mut self.cores[SIDE].cpu;
        let late = if opcode >> 25 & 1 == 0 && opcode & 0x10 != 0 {
            4
        } else {
            0
        };
        cpu.r[15] = cpu.r[15].wrapping_add(late);
        let carry = cpu.flags.c & 1;
        let second = if opcode >> 25 & 1 != 0 {
            (opcode & 0xFF).rotate_right(opcode >> 7 & 30)
        } else {
            let (form, by) = match (opcode & 0x10 != 0, opcode >> 5 & 3, opcode >> 7 & 31) {
                (true, form, by) => (shift::LEFT_BY + form as u8, by >> 1),
                (_, 0, by) => (shift::LEFT, by),
                (_, 1, by) => (shift::RIGHT, if by == 0 { 32 } else { by }),
                (_, 2, by) => (shift::SIGNED_RIGHT, if by == 0 { 32 } else { by }),
                (_, _, 0) => (shift::ROTATE_CARRY, 1),
                (_, _, by) => (shift::ROTATE, by),
            };
            let op = pick(13, false, Some(form), [0, 0, register(0)], by);
            shifted_with_carry(&cpu.r, carry, &op).0
        };
        let first = cpu.reg(register(16));
        let result = match kind {
            0 => first & second,
            1 => first ^ second,
            2 => first.wrapping_sub(second),
            3 => second.wrapping_sub(first),
            4 => first.wrapping_add(second),
            5 => first.wrapping_add(second).wrapping_add(carry),
            6 => first.wrapping_add(!second).wrapping_add(carry),
            7 => second.wrapping_add(!first).wrapping_add(carry),
            12 => first | second,
            13 => second,
            14 => first & !second,
            _ => !second,
        };
        if opcode >> 20 & 1 != 0 {
            self.restore_status::<SIDE>();
        }
        let thumb = u32::from(self.cores[SIDE].cpu.thumb);
        result & !(3 >> thumb)
    }

    /// Leaves an exception: the saved status comes back. A jump has to follow.
    pub(crate) fn restore_status<const SIDE: usize>(&mut self) {
        let core = &mut self.cores[SIDE];
        if core.cpu.has_spsr() {
            let status = core.cpu.spsr();
            core.cpu.set_cpsr(status);
            core.cpu.thumb = status & THUMB != 0;
            core.code.leave_page();
            self.look_at_interrupts(SIDE);
        }
    }

    pub(crate) fn write_status<const SIDE: usize>(&mut self, bytes: u8, saved: bool, value: u32) {
        let cpu = &mut self.cores[SIDE].cpu;
        let mut mask = (0..4).fold(0, |mask, i| {
            mask | ((u32::from(bytes) >> i & 1) * 0xFF) << (8 * i)
        });
        if saved {
            if cpu.has_spsr() {
                cpu.set_spsr(cpu.spsr() & !mask | value & mask);
            }
            return;
        }
        if cpu.mode == USER {
            mask &= 0xFF00_0000;
        }
        cpu.set_cpsr(cpu.cpsr() & !mask | value & mask & !THUMB);
        self.look_at_interrupts(SIDE);
    }

    pub(crate) fn undefined_instruction<const SIDE: usize>(&mut self, next: u32) {
        let core = &mut self.cores[SIDE];
        core.cpu.except(UNDEFINED, next);
        core.pc = bios::vectors(SIDE) + 4;
    }

    /// The first address of a block transfer, and its base afterwards.
    fn block_range(flags: u8, base: u32, bytes: u32) -> (u32, u32) {
        let up = flags & block::UP != 0;
        let end = if up {
            base.wrapping_add(bytes)
        } else {
            base.wrapping_sub(bytes)
        };
        let lowest = if up { base } else { end };
        let skips = (flags & block::BEFORE != 0) == up;
        (lowest.wrapping_add(if skips { 4 } else { 0 }) & !3, end)
    }

    /// LDM. Gives the time of the data beyond one cycle each.
    #[inline(never)]
    pub(crate) fn load_many<const SIDE: usize>(
        &mut self,
        flags: u8,
        base: u8,
        list: u32,
        clock: u64,
    ) -> u64 {
        let from = self.cores[SIDE].cpu.reg(base);
        if list == 0 {
            // Counts as sixteen registers.
            let (_, end) = Self::block_range(flags, from, 0x40);
            self.cores[SIDE].cpu.set_reg(base, end);
            return 0;
        }
        let count = list.count_ones();
        let (mut address, end) = Self::block_range(flags, from, 4 * count);
        let user = flags & block::USER != 0 && list >> 15 == 0;
        let in_list = list >> base & 1 != 0;
        // ARM opcodes of the ARM9 write the base back over what was loaded, unless it was the
        // last of several registers.
        let is_late = list != 1 << base && list >> base == 1;
        let keeps = SIDE == 1 || self.cores[SIDE].cpu.thumb || is_late;
        if flags & block::WRITE_BACK != 0 {
            self.cores[SIDE].cpu.set_reg(base, end);
        }
        let mut left = list;
        let mut time = 0;
        let last = address.wrapping_add(4 * count - 4);
        let place = self.memory.place(SIDE, address);
        match place.filter(|_| address >> 12 == last >> 12 && !user) {
            Some(mut place) => {
                time = self.many_time::<SIDE>(address, count);
                while left != 0 {
                    let value = self.memory.word(place);
                    self.cores[SIDE].cpu.r[left.trailing_zeros() as usize & 15] = value;
                    left &= left - 1;
                    place += 4;
                }
            }
            None => {
                while left != 0 {
                    let (bytes, wait) = self.load_any::<SIDE, 4>(address, clock + time);
                    let (index, value) = (left.trailing_zeros(), u32::from_le_bytes(bytes));
                    if user {
                        self.cores[SIDE].cpu.set_user_reg(index as usize, value);
                    } else {
                        self.cores[SIDE].cpu.set_reg(index as u8, value);
                    }
                    time += if left == list { wait } else { wait >> 3 };
                    left &= left - 1;
                    address = address.wrapping_add(4);
                }
            }
        }
        if in_list && !keeps && flags & block::WRITE_BACK != 0 {
            self.cores[SIDE].cpu.set_reg(base, end);
        }
        time
    }

    /// STM. Gives the time of the data beyond one cycle each.
    #[inline(never)]
    pub(crate) fn store_many<const SIDE: usize>(&mut self, flags: u8, base: u8, list: u32) -> u64 {
        let from = self.cores[SIDE].cpu.reg(base);
        if list == 0 {
            let (_, end) = Self::block_range(flags, from, 0x40);
            self.cores[SIDE].cpu.set_reg(base, end);
            return 0;
        }
        let count = list.count_ones();
        let (mut address, end) = Self::block_range(flags, from, 4 * count);
        let user = flags & block::USER != 0;
        let writes_back = flags & block::WRITE_BACK != 0;
        // The ARM7 stores the new base, unless it is the first register.
        if writes_back && SIDE == 1 && list & ((1 << base) - 1) != 0 {
            self.cores[SIDE].cpu.set_reg(base, end);
        }
        let mut left = list;
        let mut time = 0;
        while left != 0 {
            let index = left.trailing_zeros() as usize;
            let cpu = &self.cores[SIDE].cpu;
            let value = if user {
                cpu.user_reg(index)
            } else {
                cpu.r[index & 15]
            };
            // The clock goes on by itself when this starts a transfer.
            let now = self.cores[SIDE].clock + time;
            let wait = self.store_any::<SIDE, 4>(address, value.to_le_bytes(), now);
            time += if left == list { wait } else { wait >> 3 };
            left &= left - 1;
            address = address.wrapping_add(4);
        }
        if writes_back {
            self.cores[SIDE].cpu.set_reg(base, end);
        }
        time
    }

    fn many_time<const SIDE: usize>(&self, address: u32, count: u32) -> u64 {
        let wait = self
            .memory
            .load::<SIDE, 4>(address)
            .map_or(0, |(_, wait)| wait);
        wait + (wait >> 3) * u64::from(count - 1)
    }
}
