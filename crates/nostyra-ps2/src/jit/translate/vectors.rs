//! Which of the machine's vector registers hold which of the console's while a block runs,
//! and calculations on them by the rules of `crate::float`.

use super::names::{Lanes::Words, Reg};
use crate::jit::machine::asm::Asm;

/// The base register and the distance at which memory holds a register.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Home {
    pub base: Reg,
    pub at: u32,
    /// Only four bytes long.
    pub single: bool,
}

/// Never given out: two for results in the making, and the bounds of numbers.
pub const V0: Reg = 0;
pub const V1: Reg = 1;
pub const V2: Reg = 2;
pub const V3: Reg = 3;
/// 0x7F7FFFFF and 0xFF7FFFFF in all words.
pub const HIGHEST: Reg = 4;
pub const LOWEST: Reg = 5;
/// Q of a running program of a vector unit, and the next one beside it.
pub const QUOTIENTS: Reg = 6;
const FIRST: Reg = 7;
const COUNT: usize = crate::jit::machine::VECTORS;

#[derive(Clone, Copy, Default)]
struct Held {
    key: u8,
    used: bool,
    changed: bool,
    /// Words that surely are numbers in range, x the lowest bit.
    clean: u8,
    last_use: u32,
    pinned: bool,
}

#[derive(Clone)]
pub struct Vectors {
    held: [Held; COUNT],
    homes: fn(u8) -> Home,
    clock: u32,
}

impl Vectors {
    pub fn new(homes: fn(u8) -> Home) -> Self {
        Self {
            held: [Held::default(); COUNT],
            homes,
            clock: 0,
        }
    }

    fn find(&self, key: u8) -> Option<usize> {
        self.held.iter().position(|h| h.used && h.key == key)
    }

    fn store(&mut self, asm: &mut Asm, place: usize) {
        let held = &mut self.held[place];
        if held.used && held.changed {
            let home = (self.homes)(held.key);
            let reg = FIRST + place as Reg;
            if home.single {
                asm.str_s(reg, home.base, home.at as usize);
            } else {
                asm.str_q(reg, home.base, home.at as usize);
            }
            held.changed = false;
        }
    }

    fn free_place(&mut self, asm: &mut Asm) -> usize {
        let place = (0..COUNT)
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
        FIRST + place as Reg
    }

    /// The register that holds `key`, with its value.
    pub fn read(&mut self, asm: &mut Asm, key: u8) -> Reg {
        if let Some(place) = self.find(key) {
            return self.touch(place);
        }
        let place = self.free_place(asm);
        let home = (self.homes)(key);
        self.held[place].key = key;
        self.held[place].used = true;
        let reg = self.touch(place);
        if home.single {
            asm.ldr_s(reg, home.base, home.at as usize);
        } else {
            asm.ldr_q(reg, home.base, home.at as usize);
        }
        reg
    }

    /// A register for a new value of `key`; whoever asks fills all of it.
    pub fn write(&mut self, asm: &mut Asm, key: u8, clean: u8) -> Reg {
        let place = self.find(key).unwrap_or_else(|| {
            let place = self.free_place(asm);
            self.held[place].key = key;
            self.held[place].used = true;
            place
        });
        self.held[place].changed = true;
        self.held[place].clean = clean;
        self.touch(place)
    }

    /// The value of `key` is changed in place.
    pub fn change(&mut self, asm: &mut Asm, key: u8) -> Reg {
        let reg = self.read(asm, key);
        self.held[(reg - FIRST) as usize].changed = true;
        reg
    }

    pub fn holds(&self, key: u8) -> bool {
        self.find(key).is_some()
    }

    pub fn clean(&self, key: u8) -> u8 {
        self.find(key).map_or(0, |place| self.held[place].clean)
    }

    pub fn set_clean(&mut self, key: u8, clean: u8) {
        if let Some(place) = self.find(key) {
            self.held[place].clean = clean;
        }
    }

    /// The instruction is over.
    pub fn unpin(&mut self) {
        for held in &mut self.held {
            held.pinned = false;
        }
    }

    /// Writes one register back, if it changed.
    pub fn save(&mut self, asm: &mut Asm, key: u8) {
        if let Some(place) = self.find(key) {
            self.store(asm, place);
        }
    }

    /// Forgets a register without writing it back.
    pub fn drop(&mut self, key: u8) {
        if let Some(place) = self.find(key) {
            self.held[place] = Held::default();
        }
    }

    pub fn save_all(&mut self, asm: &mut Asm) {
        for place in 0..COUNT {
            self.store(asm, place);
        }
    }

    /// The value of `key` as an operand of a calculation: numbers in range in the words
    /// `wanted`. May be put into `spare`.
    pub fn operand(&mut self, asm: &mut Asm, key: u8, wanted: u8, spare: Reg) -> Reg {
        let reg = self.read(asm, key);
        if self.clean(key) & wanted == wanted {
            return reg;
        }
        hold(asm, spare, reg);
        spare
    }
}

/// Numbers with the highest exponent become the largest ones.
pub fn hold(asm: &mut Asm, to: Reg, from: Reg) {
    asm.smin(Words, to, from, HIGHEST);
    asm.umin(Words, to, to, LOWEST);
}
