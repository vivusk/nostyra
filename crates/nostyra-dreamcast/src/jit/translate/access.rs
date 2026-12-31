//! Loads and stores. Blocks expect every address in main memory, by its usual name; see
//! `plain.rs` for what else there is.

use std::mem::offset_of;

use super::block::{Cold, Order, Translator};
use super::names::{fr, r, Cond, Hole, Reg, AT, CPU, RAM, SLICE, VALUE, ZR};
use crate::cpu::Cpu;
use crate::jit::machine::asm::Asm;
use crate::memory;
use crate::op::Op;
use crate::plain::{MAIN, PLACE};

/// Where an access goes.
#[derive(Clone, Copy)]
pub(super) enum Address {
    Known(u32),
    In(Reg),
}

/// What an access moves, and in which size: 1, 2, 4 or 8 bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Moved {
    Byte(Reg),
    Half(Reg),
    Word(Reg),
    /// One of the registers for numbers.
    Single(usize),
    /// Two of them, from the bank in use or, from 16 on, the other one.
    Pair(usize),
}

impl Moved {
    pub fn size(self) -> usize {
        match self {
            Self::Byte(_) => 0,
            Self::Half(_) => 1,
            Self::Word(_) | Self::Single(_) => 2,
            Self::Pair(_) => 3,
        }
    }
}

/// An access that a block did not expect.
pub(super) struct Elsewhere {
    /// From the look at the address, if that is not known.
    hole: Option<(Hole, Reg)>,
    /// From the look for code where something is stored.
    marked: Option<Hole>,
    moved: Moved,
    is_store: bool,
    spent: u32,
    /// Where the address is right, and register 0 has the place in main memory.
    resume: usize,
    /// Behind the access itself.
    finish: usize,
    order: Order,
}

/// The upper bits of addresses in the store queues.
pub(super) const QUEUES: u32 = 0xE0 >> 2;

/// Where a register for numbers is in the processor's state.
const fn number_at(n: usize) -> usize {
    offset_of!(Cpu, f) + n * 4
}

impl Translator<'_> {
    /// The address in a register plus a number.
    pub(super) fn at(&mut self, n: usize, plus: u32) -> Address {
        match self.known[n] {
            Some(base) => Address::Known(base.wrapping_add(plus)),
            None if plus == 0 => Address::In(r(n)),
            None => {
                self.asm.add_const(AT, r(n), plus, 0);
                Address::In(AT)
            }
        }
    }

    /// The same plus R0.
    pub(super) fn at_index(&mut self, n: usize) -> Address {
        match self.known[0] {
            Some(plus) => self.at(n, plus),
            None => {
                self.asm.add(AT, r(n), r(0));
                Address::In(AT)
            }
        }
    }

    pub(super) fn at_gbr(&mut self, plus: u32) -> Address {
        self.asm.ldr(AT, CPU, offset_of!(Cpu, gbr));
        self.asm.add_const(AT, AT, plus, 0);
        Address::In(AT)
    }

    /// An address that is stored to and kept: the one in a register minus some bytes.
    pub(super) fn at_before(&mut self, n: usize, size: usize) -> Address {
        self.asm
            .add_const(AT, r(n), (1_u32 << size).wrapping_neg(), 0);
        match self.known[n] {
            Some(base) => Address::Known(base.wrapping_sub(1 << size)),
            None => Address::In(AT),
        }
    }

    pub(super) fn load(&mut self, op: Op, at: Address, to: Moved, finish: impl FnOnce(&mut Self)) {
        self.access(op, at, to, false, finish);
    }

    pub(super) fn store(
        &mut self,
        op: Op,
        at: Address,
        from: Moved,
        finish: impl FnOnce(&mut Self),
    ) {
        self.access(op, at, from, true, finish);
    }

    /// `finish` is what the instruction does behind the access. The interpreter does all of
    /// it where the access is a rare one.
    fn access(
        &mut self,
        op: Op,
        at: Address,
        moved: Moved,
        is_store: bool,
        finish: impl FnOnce(&mut Self),
    ) {
        let mask = (1 << moved.size()) - 1;
        let hole = match at {
            Address::Known(address) if (address ^ MAIN) & (PLACE | mask) == 0 => {
                self.asm.set(0, address & (memory::RAM as u32 - 1));
                None
            }
            Address::Known(address)
                if is_store
                    && moved.size() >= 2
                    && address >> 26 == QUEUES
                    && address & mask == 0 =>
            {
                self.put_queue(moved, address as usize >> 2 & 15);
                // The interpreter looks at events after it. It may store once more.
                self.asm.cmp_const(SLICE, self.spent, ZR);
                let hole = self.asm.b_if(Cond::Le);
                finish(self);
                return self.rarely(vec![hole], op);
            }
            Address::Known(_) => return self.execute(op),
            Address::In(reg) => Some((self.asm.reach(reg, mask), reg)),
        };
        let resume = self.asm.here();
        let marked = is_store.then(|| self.asm.if_marked());
        if is_store {
            self.put(moved);
        } else {
            self.take(moved);
        }
        let done = self.asm.here();
        let mut access = Elsewhere {
            hole,
            marked,
            moved,
            is_store,
            spent: self.spent,
            resume,
            finish: done,
            order: self.order(op),
        };
        finish(self);
        if hole.is_some() || is_store {
            access.order.done = self.asm.here();
            self.later(Cold::Access(access));
        }
    }

    /// Loads from place 0 of main memory.
    fn take(&mut self, moved: Moved) {
        let asm = &mut self.asm;
        match moved {
            Moved::Byte(to) => asm.ldrsb_w_at(to, RAM, 0),
            Moved::Half(to) => asm.ldrsh_w_at(to, RAM, 0),
            Moved::Word(to) => asm.ldr_at(to, RAM, 0),
            Moved::Single(n) => asm.ldr_s_at(fr(n), RAM, 0),
            Moved::Pair(n) if n < 16 => asm.ldr_pair_at(fr(n), fr(n + 1), RAM, 0),
            Moved::Pair(n) => {
                asm.load(3, VALUE, 0);
                asm.str(VALUE, CPU, number_at(n));
                asm.lsr_x_const(VALUE, VALUE, 32);
                asm.str(VALUE, CPU, number_at(n + 1));
            }
        }
    }

    fn put(&mut self, moved: Moved) {
        match moved {
            Moved::Byte(from) => self.asm.store(0, from, 0),
            Moved::Half(from) => self.asm.store(1, from, 0),
            Moved::Word(from) => self.asm.store(2, from, 0),
            Moved::Single(n) => self.asm.str_s_at(fr(n), RAM, 0),
            Moved::Pair(n) if n < 16 => self.asm.str_pair_at(fr(n), fr(n + 1), RAM, 0),
            Moved::Pair(_) => {
                self.value(moved);
                self.asm.store(3, VALUE, 0);
            }
        }
    }

    /// Stores to a word of the store queues, or two.
    fn put_queue(&mut self, moved: Moved, word: usize) {
        let at = offset_of!(Cpu, queues) + word * 4;
        let asm = &mut self.asm;
        match moved {
            Moved::Byte(from) | Moved::Half(from) | Moved::Word(from) => asm.str(from, CPU, at),
            Moved::Single(n) => asm.str_s(fr(n), CPU, at),
            Moved::Pair(n) => {
                for i in 0..2 {
                    if n < 16 {
                        asm.str_s(fr(n + i), CPU, at + 4 * i);
                    } else {
                        asm.ldr(VALUE, CPU, number_at(n + i));
                        asm.str(VALUE, CPU, at + 4 * i);
                    }
                }
            }
        }
    }

    /// What is stored, as a number in `VALUE`. Register 1 is used.
    fn value(&mut self, moved: Moved) {
        let asm = &mut self.asm;
        match moved {
            Moved::Byte(VALUE) | Moved::Half(VALUE) | Moved::Word(VALUE) => {}
            Moved::Byte(from) | Moved::Half(from) | Moved::Word(from) => asm.mov(VALUE, from),
            Moved::Single(n) => asm.fmov_w_s(VALUE, fr(n)),
            Moved::Pair(n) => {
                if n < 16 {
                    asm.fmov_w_s(VALUE, fr(n));
                    asm.fmov_w_s(1, fr(n + 1));
                } else {
                    asm.ldr(VALUE, CPU, number_at(n));
                    asm.ldr(1, CPU, number_at(n + 1));
                }
                asm.orr_x_shifted(VALUE, VALUE, 1, 32);
            }
        }
    }

    pub(super) fn elsewhere(&mut self, access: Elsewhere) {
        let mut rare = Vec::from_iter(access.marked);
        if let Some((hole, reg)) = access.hole {
            self.asm.fill_here(hole);
            if reg != AT {
                self.asm.mov(AT, reg);
            }
            let size = access.moved.size();
            let is_long_store = access.is_store && size >= 2;
            if is_long_store {
                self.value(access.moved);
                self.asm.call(self.stubs.stores[size - 2]);
            } else {
                self.asm.call(self.stubs.places[size]);
            }
            let other = self.asm.cbnz(1);
            self.asm.jump_back(access.resume);
            self.asm.fill_here(other);
            if is_long_store {
                self.asm.cmp_const(1, QUEUED, ZR);
                rare.push(self.asm.b_if(Cond::Ne));
                // The interpreter looks at events after it. It may store once more.
                self.asm.cmp_const(SLICE, access.spent, ZR);
                rare.push(self.asm.b_if(Cond::Le));
                self.asm.jump_back(access.finish);
            }
        }
        for hole in rare {
            self.asm.fill_here(hole);
        }
        self.run_order(access.order);
    }
}

/// What the code for other names of main memory gives in register 1; it is 0 where it has
/// found the place, and anything else where there is none.
const QUEUED: u32 = 1;
const NOWHERE: u32 = 2;

/// Code that blocks call: the place in main memory of an access under another name, for
/// `1 << size` bytes. Stores may go to the store queues, too; the value is in `VALUE`.
pub fn other_place(asm: &mut Asm, size: usize, with_queues: bool) {
    let mask = (1 << size) - 1;
    asm.set(1, MAIN);
    asm.eor(1, 1, AT);
    asm.test_run(1, PLACE);
    let mut others = vec![asm.b_if(Cond::Ne)];
    if mask != 0 {
        asm.test_run(1, mask);
        others.push(asm.b_if(Cond::Ne));
    }
    asm.and_const(0, AT, memory::RAM as u32 - 1, 0);
    asm.set(1, 0);
    asm.ret();
    for hole in others.drain(..) {
        asm.fill_here(hole);
    }
    if with_queues {
        asm.lsr_const(0, AT, 26);
        asm.cmp_const(0, QUEUES, ZR);
        others.push(asm.b_if(Cond::Ne));
        asm.test_run(AT, mask);
        others.push(asm.b_if(Cond::Ne));
        asm.and_const(0, AT, 0x3C, 0);
        asm.add_x(1, CPU, 0);
        let queues = offset_of!(Cpu, queues);
        asm.str(VALUE, 1, queues);
        if size == 3 {
            asm.lsr_x_const(VALUE, VALUE, 32);
            asm.str(VALUE, 1, queues + 4);
        }
        asm.set(1, QUEUED);
        asm.ret();
        for hole in others {
            asm.fill_here(hole);
        }
    }
    asm.set(1, NOWHERE);
    asm.ret();
}
