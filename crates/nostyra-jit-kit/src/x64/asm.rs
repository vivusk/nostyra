//! The instructions that translators ask for: each does what the ARM64 instruction of that
//! name does. This file has the names, the moves and the jumps; `integers` has the rest.

use super::writer::{Hard, Place, Writer, RSP};
use crate::names::{Cond, Hole, Reg, RAM, SP, ZR};

/// Where a register that a translator names really is. The processor has only 16.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Real {
    Hard(Hard),
    /// In the frame, which is where the stack pointer points while blocks run. A value of
    /// 32 bits has zeros above it there as well.
    Frame(i32),
    /// 32 bits in memory, at a register plus a constant.
    Word(Hard, i32),
    /// Only for addresses: a register plus a constant.
    Near(Hard, i32),
    Zero,
    /// Nobody uses this name.
    Nowhere,
}

/// For values on their way; no name stands for it.
pub const SPARE: Hard = 11;

pub struct Asm {
    pub out: Writer,
    names: &'static [Real; 32],
    /// The last comparison was one of numbers, which leaves other flags.
    pub numbers: bool,
}

/// Loads and stores of `1 << $size` bytes at a register plus a constant.
macro_rules! offset {
    ($($load:ident $store:ident $size:literal)*) => {
        $(pub fn $load(&mut self, t: Reg, n: Reg, at: usize) {
            let from = self.near(n, at);
            self.fill($size, false, t, from);
        }
        pub fn $store(&mut self, t: Reg, n: Reg, at: usize) {
            let to = self.near(n, at);
            self.empty($size, t, to);
        })*
    };
}
/// Loads at the sum of two registers.
macro_rules! loads {
    ($($name:ident $size:literal $signed:literal)*) => {
        $(pub fn $name(&mut self, t: Reg, n: Reg, m: Reg) {
            let from = self.sum(n, m);
            self.fill($size, $signed, t, from);
        })*
    };
}

impl Asm {
    pub fn new(base: usize, names: &'static [Real; 32]) -> Self {
        Self {
            out: Writer {
                code: Vec::new(),
                base,
            },
            names,
            numbers: false,
        }
    }

    pub fn here(&self) -> usize {
        self.out.here()
    }

    // ---- names ----

    pub fn real(&self, reg: Reg) -> Real {
        self.names[reg as usize]
    }

    /// The operand behind a name that is not the one for zero.
    pub fn place(&self, reg: Reg) -> Place {
        match self.real(reg) {
            Real::Hard(hard) => Place::Reg(hard),
            Real::Frame(at) => Place::At(RSP, at),
            Real::Word(base, at) => Place::At(base, at),
            real => unreachable!("{real:?} is no operand"),
        }
    }

    /// The value in a register: its own, or the spare one.
    pub fn hard(&mut self, reg: Reg) -> Hard {
        match self.real(reg) {
            Real::Hard(hard) => hard,
            _ => {
                self.fetch(true, SPARE, reg);
                SPARE
            }
        }
    }

    /// Puts a value into a register of the processor; leaves the flags alone.
    pub fn fetch(&mut self, wide: bool, to: Hard, from: Reg) {
        if from == ZR {
            return self.out.set(to, 0);
        }
        // What is above a word in memory is something else.
        let wide = wide && !matches!(self.real(from), Real::Word(..));
        match self.place(from) {
            Place::Reg(hard) if hard == to && wide => {}
            place if wide => self.out.mov_x(to, place),
            place => self.out.mov(to, place),
        }
    }

    /// The same for a calculation in place: what is above 32 bits may stay.
    pub fn bring(&mut self, wide: bool, to: Hard, from: Reg) {
        if self.real(from) != Real::Hard(to) {
            self.fetch(wide, to, from);
        }
    }

    /// The register to calculate `d` in; `finish` brings it to its place.
    pub fn goal(&self, d: Reg) -> Hard {
        match self.real(d) {
            Real::Hard(hard) => hard,
            _ => SPARE,
        }
    }

    pub fn finish(&mut self, d: Reg, from: Hard) {
        if let Real::Word(base, at) = self.real(d) {
            return self.out.store(2, Place::At(base, at), from);
        }
        match self.place(d) {
            Place::Reg(to) if to == from => {}
            Place::Reg(to) => self.out.mov_x(to, from),
            to => self.out.store(3, to, from),
        }
    }

    /// Memory at a named address plus a constant.
    pub fn near(&self, base: Reg, at: usize) -> Place {
        if base == SP {
            return Place::At(RSP, at as i32);
        }
        match self.real(base) {
            Real::Hard(hard) => Place::At(hard, at as i32),
            Real::Near(hard, by) => Place::At(hard, by + at as i32),
            real => unreachable!("{real:?} is no address"),
        }
    }

    /// Memory at the sum of two named registers; the spare one may be used.
    pub fn sum(&mut self, base: Reg, index: Reg) -> Place {
        let index = self.goal(index);
        debug_assert!(index != SPARE);
        Place::Sum(self.hard(base), index, 0)
    }

    fn fill(&mut self, size: usize, signed: bool, t: Reg, from: Place) {
        let to = self.goal(t);
        self.out.load(size, signed, to, from);
        self.finish(t, to);
    }

    fn empty(&mut self, size: usize, t: Reg, to: Place) {
        if t == ZR {
            return self.out.store_zero(size, to);
        }
        let from = self.hard(t);
        self.out.store(size, to, from);
    }

    // ---- moves ----

    pub fn mov(&mut self, d: Reg, n: Reg) {
        let to = self.goal(d);
        self.fetch(false, to, n);
        self.finish(d, to);
    }

    pub fn mov_x(&mut self, d: Reg, n: Reg) {
        if d != n {
            let to = self.goal(d);
            self.fetch(true, to, n);
            self.finish(d, to);
        }
    }

    pub fn set(&mut self, d: Reg, value: u32) {
        self.set_x(d, value.into());
    }

    pub fn set_x(&mut self, d: Reg, value: u64) {
        let to = self.goal(d);
        self.out.set_x(to, value);
        self.finish(d, to);
    }

    offset! { ldr str 2 ldr_x str_x 3 }
    loads! {
        ldrh_at 1 false ldr_at 2 false ldr_x_at 3 false
        ldrsb_at 0 true ldrsh_at 1 true ldrsw_at 2 true
    }

    pub fn str_at(&mut self, t: Reg, n: Reg, m: Reg) {
        // The base is always in a register here, so the spare one is free for the value.
        let to = self.sum(n, m);
        self.empty(2, t, to);
    }

    /// Word `m` of a table.
    pub fn ldr_words(&mut self, t: Reg, n: Reg, m: Reg) {
        let index = self.hard(m);
        let from = Place::Words(self.goal(n), index);
        self.fill(2, false, t, from);
    }

    /// Moves of `1 << size` bytes of main memory, up to 8, `at` from its start.
    pub fn load(&mut self, size: usize, to: Reg, at: Reg) {
        let from = self.sum(RAM, at);
        self.fill(size, false, to, from);
    }

    pub fn store(&mut self, size: usize, from: Reg, at: Reg) {
        let to = self.sum(RAM, at);
        self.empty(size, from, to);
    }

    fn longer(&mut self, size: usize, signed: bool, d: Reg, n: Reg) {
        // Four registers have no name for their lowest byte that memory would not have.
        let from = self.hard(n);
        self.fill(size, signed, d, from.into());
    }

    pub fn sxtb(&mut self, d: Reg, n: Reg) {
        self.longer(0, true, d, n);
    }

    pub fn sxth(&mut self, d: Reg, n: Reg) {
        self.longer(1, true, d, n);
    }

    pub fn sxtw(&mut self, d: Reg, n: Reg) {
        self.longer(2, true, d, n);
    }

    /// The same to 32 bits, with zeros above them.
    fn signed_word(&mut self, size: usize, d: Reg, from: Place) {
        let to = self.goal(d);
        self.out.load_signed(size, to, from);
        self.finish(d, to);
    }

    pub fn sxtb_w(&mut self, d: Reg, n: Reg) {
        let from = self.hard(n);
        self.signed_word(0, d, from.into());
    }

    pub fn sxth_w(&mut self, d: Reg, n: Reg) {
        let from = self.hard(n);
        self.signed_word(1, d, from.into());
    }

    pub fn ldrsb_w_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let from = self.sum(n, m);
        self.signed_word(0, t, from);
    }

    pub fn ldrsh_w_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let from = self.sum(n, m);
        self.signed_word(1, t, from);
    }

    pub fn uxth(&mut self, d: Reg, n: Reg) {
        self.longer(1, false, d, n);
    }

    // ---- jumps ----

    /// Goes to a place in the code memory.
    pub fn jump(&mut self, goal: usize) {
        self.out.jump(goal);
    }

    /// Goes back to a place in this code.
    pub fn jump_back(&mut self, here: usize) {
        self.out.jump(self.out.base + here);
    }

    pub fn call(&mut self, goal: usize) {
        self.out.call(goal);
    }

    /// A jump to a place in the code memory, or one that gets its goal later, see `link`:
    /// until then it goes on behind itself. Gives the place of its distance.
    pub fn jump_later(&mut self, goal: Option<usize>) -> usize {
        match goal {
            Some(goal) => self.out.jump(goal),
            None => {
                self.out.jump_somewhere();
            }
        }
        self.out.base + self.here() - 4
    }

    pub fn b(&mut self) -> Hole {
        Hole(self.out.jump_somewhere())
    }

    pub fn b_if(&mut self, cond: Cond) -> Hole {
        let test = self.test(cond);
        Hole(self.out.jump_if(test))
    }

    pub fn cbz(&mut self, n: Reg) -> Hole {
        self.compare_const(false, n, 0);
        self.b_if(Cond::Eq)
    }

    pub fn cbnz(&mut self, n: Reg) -> Hole {
        self.compare_const(false, n, 0);
        self.b_if(Cond::Ne)
    }

    pub fn br(&mut self, n: Reg) {
        let to = self.hard(n);
        self.out.jump_reg(to);
    }

    pub fn ret(&mut self) {
        self.out.ret();
    }

    pub fn fill_here(&mut self, hole: Hole) {
        self.out.land(hole.0);
    }
}
