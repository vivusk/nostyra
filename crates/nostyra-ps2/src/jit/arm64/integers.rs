//! Which of the machine's registers hold the lower halves of the console's while a block
//! runs, and what is known about them.

use std::mem::offset_of;

use super::asm::{Asm, Reg, ZR};
use super::vectors::{Home, Vectors};
use crate::ee::cpu::Cpu;
use crate::vu::Registers;

pub const CPU: Reg = 19;
/// The registers of the first vector unit.
pub const UNIT: Reg = 21;
const REGISTERS: [Reg; 16] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 26, 27, 28];
/// For constants on their way to memory.
const SPARE: Reg = 17;

/// Names of what a register can hold: 0 to 31 are the lower halves of the general ones.
pub const HI: u8 = 32;
pub const LO: u8 = 33;
pub const HI1: u8 = 34;
pub const LO1: u8 = 35;
pub const FCR31: u8 = 36;
pub const SHIFT: u8 = 37;
/// The first of the vector unit's integer registers.
pub const VI: u8 = 38;

/// Names of what a vector register can hold: 0 to 31 are the general registers.
pub const QUAD_HI: u8 = 32;
pub const QUAD_LO: u8 = 33;
pub const FPR: u8 = 34;
pub const FPU_ACC: u8 = 66;
pub const VF: u8 = 67;
pub const VU_ACC: u8 = 99;
/// Flags in the making, see `flags`; they live in the block's frame.
pub const FLAG_SIGNS: u8 = 100;
pub const FLAG_ZEROS: u8 = 101;
pub const FLAG_LAST: u8 = 102;

/// Where the vectors of a block of the main processor live.
pub fn home(key: u8) -> Home {
    let (base, at, single) = match key {
        0..32 => (CPU, offset_of!(Cpu, gpr) + usize::from(key) * 16, false),
        QUAD_HI => (CPU, offset_of!(Cpu, hi), false),
        QUAD_LO => (CPU, offset_of!(Cpu, lo), false),
        FPR..FPU_ACC => (CPU, offset_of!(Cpu, fpr) + usize::from(key - FPR) * 4, true),
        FPU_ACC => (CPU, offset_of!(Cpu, acc), true),
        VF..VU_ACC => (
            UNIT,
            offset_of!(Registers, vf) + usize::from(key - VF) * 16,
            false,
        ),
        VU_ACC => (UNIT, offset_of!(Registers, acc), false),
        _ => (
            super::asm::SP,
            super::stubs::FLAGS_AT + usize::from(key - FLAG_SIGNS) * 16,
            false,
        ),
    };
    Home {
        base,
        at: at as u32,
        single,
    }
}

/// Where the integers live: base, distance, whether they have only 32 bits.
fn integer_home(key: u8) -> (Reg, usize, bool) {
    let (hi, lo) = (offset_of!(Cpu, hi), offset_of!(Cpu, lo));
    match key {
        0..32 => (CPU, offset_of!(Cpu, gpr) + usize::from(key) * 16, false),
        HI => (CPU, hi, false),
        LO => (CPU, lo, false),
        HI1 => (CPU, hi + 8, false),
        LO1 => (CPU, lo + 8, false),
        FCR31 => (CPU, offset_of!(Cpu, fcr31), true),
        SHIFT => (CPU, offset_of!(Cpu, sa), true),
        _ => (
            UNIT,
            offset_of!(Registers, vi) + usize::from(key - VI) * 4,
            true,
        ),
    }
}

/// The vector register that shares memory with an integer.
fn shared(key: u8) -> Option<u8> {
    match key {
        0..32 => Some(key),
        HI | HI1 => Some(QUAD_HI),
        LO | LO1 => Some(QUAD_LO),
        _ => None,
    }
}

#[derive(Clone, Copy, Default)]
struct Held {
    key: u8,
    used: bool,
    changed: bool,
    /// Only the lower 32 bits are there; the rest is their sign.
    narrow: bool,
    /// The value is a number of 32 bits, extended by its sign.
    signed: bool,
    last_use: u32,
    pinned: bool,
}

const GENERAL: usize = 32;

#[derive(Clone)]
pub struct Integers {
    held: [Held; REGISTERS.len()],
    /// What general registers surely contain, and whether memory does not know it yet.
    constants: [Option<u64>; GENERAL],
    pending: u32,
    clock: u32,
    pub vectors: Vectors,
}

pub const fn is_signed(value: u64) -> bool {
    value as i32 as i64 as u64 == value
}

impl Integers {
    pub fn new() -> Self {
        let mut constants = [None; GENERAL];
        constants[0] = Some(0);
        Self {
            held: [Held::default(); REGISTERS.len()],
            constants,
            pending: 0,
            clock: 0,
            vectors: Vectors::new(home),
        }
    }

    fn find(&self, key: u8) -> Option<usize> {
        self.held.iter().position(|h| h.used && h.key == key)
    }

    fn store(&mut self, asm: &mut Asm, place: usize) {
        let held = &mut self.held[place];
        if !held.used || !held.changed {
            return;
        }
        let reg = REGISTERS[place];
        let (base, at, short) = integer_home(held.key);
        if short {
            asm.str(reg, base, at);
        } else {
            if held.narrow {
                asm.sxtw(reg, reg);
                held.narrow = false;
            }
            asm.str_x(reg, base, at);
        }
        held.changed = false;
    }

    fn free_place(&mut self, asm: &mut Asm) -> usize {
        let place = (0..REGISTERS.len())
            .filter(|p| !self.held[*p].pinned)
            .min_by_key(|p| (self.held[*p].used, self.held[*p].last_use))
            .unwrap_or(0);
        self.store(asm, place);
        self.held[place] = Held::default();
        place
    }

    fn touch(&mut self, place: usize) -> Reg {
        self.clock += 1;
        self.held[place].last_use = self.clock;
        self.held[place].pinned = true;
        REGISTERS[place]
    }

    pub fn constant(&self, key: u8) -> Option<u64> {
        self.constants.get(usize::from(key)).copied().flatten()
    }

    /// Whether the value is surely one of 32 bits, extended by its sign.
    pub fn signed(&self, key: u8) -> bool {
        match self.constant(key) {
            Some(value) => is_signed(value),
            None => self
                .find(key)
                .is_some_and(|p| self.held[p].signed || self.held[p].narrow),
        }
    }

    fn place_of(&mut self, asm: &mut Asm, key: u8) -> usize {
        if let Some(place) = self.find(key) {
            return place;
        }
        let place = self.free_place(asm);
        let reg = REGISTERS[place];
        let mut held = Held {
            key,
            used: true,
            ..Held::default()
        };
        if let Some(value) = self.constant(key) {
            asm.set_x(reg, value);
            held.signed = is_signed(value);
            if self.pending >> key & 1 != 0 {
                self.pending &= !(1 << key);
                held.changed = true;
            }
        } else if let Some(vector) = shared(key).filter(|v| self.vectors.holds(*v)) {
            let from = self.vectors.read(asm, vector);
            if matches!(key, HI1 | LO1) {
                asm.umov_x_high(reg, from);
            } else {
                asm.umov_x_low(reg, from);
            }
        } else {
            let (base, at, short) = integer_home(key);
            if short {
                asm.ldr(reg, base, at);
            } else {
                asm.ldr_x(reg, base, at);
            }
        }
        self.held[place] = held;
        place
    }

    /// The register that holds `key`, all 64 bits of it.
    pub fn read(&mut self, asm: &mut Asm, key: u8) -> Reg {
        if key == 0 {
            return ZR;
        }
        let place = self.place_of(asm, key);
        if self.held[place].narrow {
            let reg = REGISTERS[place];
            asm.sxtw(reg, reg);
            self.held[place].narrow = false;
            self.held[place].signed = true;
        }
        self.touch(place)
    }

    /// The same where only the lower 32 bits matter.
    pub fn read32(&mut self, asm: &mut Asm, key: u8) -> Reg {
        if key == 0 {
            return ZR;
        }
        let place = self.place_of(asm, key);
        self.touch(place)
    }

    /// A register for a new value of `key`, which must not be register 0. The old value
    /// is still in it if it was before.
    fn new_value(&mut self, asm: &mut Asm, key: u8, narrow: bool, signed: bool) -> Reg {
        if let Some(vector) = shared(key) {
            self.vectors.save(asm, vector);
            self.vectors.drop(vector);
        }
        if usize::from(key) < GENERAL {
            self.constants[usize::from(key)] = None;
            self.pending &= !(1 << key);
        }
        let place = self.find(key).unwrap_or_else(|| self.free_place(asm));
        self.held[place] = Held {
            key,
            used: true,
            changed: true,
            narrow,
            signed,
            ..Held::default()
        };
        self.touch(place)
    }

    pub fn write(&mut self, asm: &mut Asm, key: u8) -> Reg {
        self.new_value(asm, key, false, false)
    }

    /// For a value of 64 bits that is one of 32 bits with its sign.
    pub fn write_signed(&mut self, asm: &mut Asm, key: u8) -> Reg {
        self.new_value(asm, key, false, true)
    }

    /// For a value of 32 bits of which the sign is still to be extended.
    pub fn write32(&mut self, asm: &mut Asm, key: u8) -> Reg {
        self.new_value(asm, key, true, true)
    }

    /// The value of one of the short registers is changed in place.
    pub fn write_changed(&mut self, asm: &mut Asm, key: u8) -> Reg {
        let place = self.place_of(asm, key);
        self.held[place].changed = true;
        self.touch(place)
    }

    pub fn set_constant(&mut self, asm: &mut Asm, key: u8, value: u64) {
        if key == 0 {
            return;
        }
        if let Some(vector) = shared(key) {
            self.vectors.save(asm, vector);
            self.vectors.drop(vector);
        }
        if let Some(place) = self.find(key) {
            self.held[place] = Held::default();
        }
        self.constants[usize::from(key)] = Some(value);
        self.pending |= 1 << key;
    }

    // ---- whole registers ----

    /// The vector register that holds the whole of a general one, or of `hi` and `lo`.
    pub fn read_quad(&mut self, asm: &mut Asm, key: u8) -> Reg {
        if self.vectors.holds(key) {
            return self.vectors.read(asm, key);
        }
        let (low, high) = match key {
            QUAD_HI => (HI, Some(HI1)),
            QUAD_LO => (LO, Some(LO1)),
            _ => (key, None),
        };
        self.save_pending(asm, key);
        let changed = |this: &Self, key: u8| {
            this.find(key)
                .filter(|p| this.held[*p].changed)
                .map(|p| (p, this.held[p].narrow))
        };
        let reg = self.vectors.read(asm, key);
        for (key, part) in [(Some(low), 0), (high, 1)] {
            let Some((place, narrow)) = key.and_then(|key| changed(self, key)) else {
                continue;
            };
            let from = REGISTERS[place];
            if narrow {
                asm.sxtw(from, from);
                self.held[place].narrow = false;
            }
            asm.ins_x(reg, part, from);
        }
        reg
    }

    /// A vector register for a new value of a whole register, not number 0.
    pub fn write_quad(&mut self, asm: &mut Asm, key: u8) -> Reg {
        let parts = match key {
            QUAD_HI => [HI, HI1],
            QUAD_LO => [LO, LO1],
            _ => [key, key],
        };
        for part in parts {
            if let Some(place) = self.find(part) {
                self.held[place] = Held::default();
            }
        }
        if usize::from(key) < GENERAL {
            self.constants[usize::from(key)] = None;
            self.pending &= !(1 << key);
        }
        self.vectors.write(asm, key, 0)
    }

    // ---- the end of an instruction, and of a block ----

    pub fn unpin(&mut self) {
        for held in &mut self.held {
            held.pinned = false;
        }
        self.vectors.unpin();
    }

    /// Writes a constant that only the translator knows so far.
    fn save_pending(&mut self, asm: &mut Asm, key: u8) {
        if usize::from(key) >= GENERAL || self.pending >> key & 1 == 0 {
            return;
        }
        self.pending &= !(1 << key);
        let value = self.constant(key).unwrap_or(0);
        let from = if value == 0 {
            ZR
        } else {
            asm.set_x(SPARE, value);
            SPARE
        };
        let (base, at, _) = integer_home(key);
        asm.str_x(from, base, at);
    }

    /// Writes everything that changed. Changes no flags; uses x17.
    pub fn save_all(&mut self, asm: &mut Asm) {
        self.vectors.save_all(asm);
        for place in 0..REGISTERS.len() {
            self.store(asm, place);
        }
        for key in 0..GENERAL as u8 {
            self.save_pending(asm, key);
        }
    }

    /// Nothing is known any more; everything must have been saved.
    pub fn forget(&mut self) {
        *self = Self::new();
    }
}
