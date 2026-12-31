//! The instructions that translators ask for: each does what the ARM64 instruction of that
//! name does. Every register they name is a local variable; the page's own compiler finds
//! registers for those. This file has the names, the moves and the jumps; the rest is in
//! `integers`.

use super::code::{Kind, Local, Writer};
use crate::names::{Cond, Hole, Reg, RAM, ZR};

/// More than there are names.
const NAMES: usize = 96;
const NONE: Local = Local::MAX;

/// What was compared last.
#[derive(Clone, Copy)]
pub struct Compared {
    pub kind: Kind,
    pub first: Local,
    pub second: Local,
}

pub struct Asm {
    pub out: Writer,
    /// The address of the console's main memory.
    memory: u32,
    /// Registers that only addresses begin with.
    bases: Vec<(Reg, Near)>,
    integers: [Local; NAMES],
    /// Names that got a value.
    written: u128,
    pub(super) compared: Option<Compared>,
    /// Locals for values on their way.
    spare: Vec<(Kind, Local)>,
}

/// Codes of loads and stores, by size, and what a load does to longer registers.
pub const LOADS: [(u8, u8); 4] = [(0x31, 0), (0x33, 1), (0x35, 2), (0x29, 3)];
const SIGNED_LOADS: [(u8, u8); 4] = [(0x30, 0), (0x32, 1), (0x34, 2), (0x29, 3)];
pub const STORES: [(u8, u8); 4] = [(0x3C, 0), (0x3D, 1), (0x3E, 2), (0x37, 3)];

/// Where a value is in memory: a local with an address or none, and a constant.
#[derive(Clone, Copy)]
pub struct Near(pub Option<Local>, pub u32);

macro_rules! offset {
    ($($load:ident $store:ident $size:literal)*) => {
        $(pub fn $load(&mut self, t: Reg, n: Reg, at: usize) {
            let place = self.near(n, at);
            let by = self.address(place);
            self.out.access(LOADS[$size].0, LOADS[$size].1, by);
            self.put(t);
        }
        pub fn $store(&mut self, t: Reg, n: Reg, at: usize) {
            let place = self.near(n, at);
            let by = self.address(place);
            self.get(t);
            self.out.access(STORES[$size].0, STORES[$size].1, by);
        })*
    };
}
macro_rules! loads {
    ($($name:ident $list:ident $size:literal)*) => {
        $(pub fn $name(&mut self, t: Reg, n: Reg, m: Reg) {
            let by = self.sum(n, m);
            self.out.access($list[$size].0, $list[$size].1, by);
            self.put(t);
        })*
    };
}

impl Asm {
    pub fn new(memory: u32, bases: Vec<(Reg, Near)>) -> Self {
        Self {
            out: Writer::default(),
            memory,
            bases,
            integers: [NONE; NAMES],
            written: 0,
            compared: None,
            spare: Vec::new(),
        }
    }

    pub fn here(&self) -> usize {
        self.out.here()
    }

    // ---- names ----

    pub fn name(&mut self, reg: Reg) -> Local {
        let local = self.integers[reg as usize];
        if local != NONE {
            return local;
        }
        let local = self.out.local(Kind::I64);
        self.integers[reg as usize] = local;
        local
    }

    /// The local of a register that the code uses, and whether it changes it.
    pub fn used(&self, reg: Reg) -> Option<(Local, bool)> {
        let local = self.integers[reg as usize];
        (local != NONE).then_some((local, self.written >> reg & 1 != 0))
    }

    /// A local for values on their way; the same one for the same number.
    pub fn spare(&mut self, kind: Kind, number: usize) -> Local {
        let known = self.spare.iter().filter(|(k, _)| *k == kind).nth(number);
        if let Some((_, local)) = known {
            return *local;
        }
        let local = self.out.local(kind);
        self.spare.push((kind, local));
        self.spare(kind, number)
    }

    /// The value of a register onto the stack, all of it or 32 bits.
    pub fn get(&mut self, reg: Reg) {
        if reg == ZR {
            return self.out.i64(0);
        }
        let local = self.name(reg);
        self.out.get(local);
    }

    pub fn get32(&mut self, reg: Reg) {
        if reg == ZR {
            return self.out.i32(0);
        }
        self.get(reg);
        self.out.op(0xA7);
    }

    /// From the stack into a register.
    pub fn put(&mut self, reg: Reg) {
        self.written |= 1 << reg;
        let local = self.name(reg);
        self.out.set(local);
    }

    pub fn put32(&mut self, reg: Reg) {
        self.out.op(0xAD);
        self.put(reg);
    }

    // ---- memory ----

    /// Memory at a named address plus a constant.
    pub fn near(&self, base: Reg, at: usize) -> Near {
        let known = self.bases.iter().find(|(reg, _)| *reg == base);
        let Some((_, Near(local, by))) = known else {
            unreachable!("{base} is no address");
        };
        Near(*local, by + at as u32)
    }

    /// The part of an address that is not constant, onto the stack; gives the rest.
    pub fn address(&mut self, place: Near) -> u32 {
        match place.0 {
            Some(base) => self.out.get(base),
            None => self.out.i32(0),
        }
        place.1
    }

    /// The same for a register in main memory.
    pub fn sum(&mut self, base: Reg, index: Reg) -> u32 {
        debug_assert!(base == RAM);
        self.get32(index);
        self.memory
    }

    offset! { ldr str 2 ldr_x str_x 3 }
    loads! {
        ldrh_at LOADS 1 ldr_at LOADS 2 ldr_x_at LOADS 3
        ldrsb_at SIGNED_LOADS 0 ldrsh_at SIGNED_LOADS 1 ldrsw_at SIGNED_LOADS 2
    }

    /// Word `m` of a table.
    pub fn ldr_words(&mut self, t: Reg, n: Reg, m: Reg) {
        self.get32(n);
        self.get32(m);
        self.out.i32(2);
        self.out.op(0x74);
        self.out.op(0x6A);
        self.out.access(LOADS[2].0, LOADS[2].1, 0);
        self.put(t);
    }

    pub fn str_at(&mut self, t: Reg, n: Reg, m: Reg) {
        debug_assert!(n == RAM);
        self.store(2, t, m);
    }

    /// Moves of `1 << size` bytes of main memory, up to 8, `at` from its start.
    pub fn load(&mut self, size: usize, to: Reg, at: Reg) {
        let by = self.sum(RAM, at);
        self.out.access(LOADS[size].0, LOADS[size].1, by);
        self.put(to);
    }

    pub fn store(&mut self, size: usize, from: Reg, at: Reg) {
        let by = self.sum(RAM, at);
        self.get(from);
        self.out.access(STORES[size].0, STORES[size].1, by);
    }

    // ---- moves ----

    pub fn mov(&mut self, d: Reg, n: Reg) {
        self.get32(n);
        self.put32(d);
    }

    pub fn mov_x(&mut self, d: Reg, n: Reg) {
        if d != n {
            self.get(n);
            self.put(d);
        }
    }

    pub fn set(&mut self, d: Reg, value: u32) {
        self.set_x(d, value.into());
    }

    pub fn set_x(&mut self, d: Reg, value: u64) {
        self.out.i64(value);
        self.put(d);
    }

    fn longer(&mut self, code: u8, d: Reg, n: Reg) {
        self.get(n);
        self.out.op(code);
        self.put(d);
    }

    pub fn sxtb(&mut self, d: Reg, n: Reg) {
        self.longer(0xC2, d, n);
    }

    pub fn sxth(&mut self, d: Reg, n: Reg) {
        self.longer(0xC3, d, n);
    }

    pub fn sxtw(&mut self, d: Reg, n: Reg) {
        self.longer(0xC4, d, n);
    }

    pub fn uxth(&mut self, d: Reg, n: Reg) {
        self.and_const(d, n, 0xFFFF, ZR);
    }

    // ---- jumps, all of them forward ----

    pub fn b(&mut self) -> Hole {
        Hole(self.out.branch())
    }

    pub fn b_if(&mut self, cond: Cond) -> Hole {
        let start = self.here();
        self.condition(cond);
        Hole(self.out.branch_if(start))
    }

    pub fn cbz(&mut self, n: Reg) -> Hole {
        let start = self.here();
        self.get32(n);
        self.out.op(0x45);
        Hole(self.out.branch_if(start))
    }

    pub fn cbnz(&mut self, n: Reg) -> Hole {
        let start = self.here();
        self.get32(n);
        Hole(self.out.branch_if(start))
    }

    pub fn fill_here(&mut self, hole: Hole) {
        self.out.land(hole.0);
    }
}
