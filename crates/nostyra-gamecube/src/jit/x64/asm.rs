//! Writes x86-64 instructions: the forms, moves and jumps. Encodings from Intel's
//! architecture manual, volume 2. For the rest see `arithmetic` and `vector`.

use crate::jit::regs::Reg;

pub const RAX: Reg = 0;
pub const RCX: Reg = 1;
pub const RDX: Reg = 2;
pub const RBX: Reg = 3;
pub const RSP: Reg = 4;
pub const RBP: Reg = 5;
pub const RSI: Reg = 6;
pub const RDI: Reg = 7;

/// The operand of an instruction that may be in memory.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    Reg(Reg),
    /// At a register plus a constant.
    At(Reg, i32),
    /// At the sum of two registers and a constant.
    Sum(Reg, Reg, i32),
    /// In the code memory, counted from its start.
    Code(usize),
}

impl From<Reg> for Place {
    fn from(reg: Reg) -> Self {
        Self::Reg(reg)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Cond {
    Below = 2,
    NotBelow = 3,
    Equal = 4,
    NotEqual = 5,
    NotAbove = 6,
    Above = 7,
    Parity = 10,
    NoParity = 11,
    Less = 12,
    NotLess = 13,
    NotGreater = 14,
    Greater = 15,
}

impl Cond {
    pub fn not(self) -> Self {
        use Cond::*;
        match self {
            Below => NotBelow,
            NotBelow => Below,
            Equal => NotEqual,
            NotEqual => Equal,
            NotAbove => Above,
            Above => NotAbove,
            Parity => NoParity,
            NoParity => Parity,
            Less => NotLess,
            NotLess => Less,
            NotGreater => Greater,
            Greater => NotGreater,
        }
    }
}

/// What an instruction of the older form has besides its opcode and operands.
#[derive(Clone, Copy)]
pub(super) struct Form {
    prefix: Option<u8>,
    /// 64 bits instead of 32.
    wide: bool,
    /// The register of which 8 bits are meant, or 0.
    byte: Reg,
    /// Bytes that follow the operands.
    after: usize,
}

pub(super) const WORD: Form = Form {
    prefix: None,
    wide: false,
    byte: 0,
    after: 0,
};
pub(super) const WIDE: Form = Form { wide: true, ..WORD };
const HALF: Form = Form {
    prefix: Some(0x66),
    ..WORD
};
/// Named after what this prefix means elsewhere.
pub(super) const REPEATED: Form = Form {
    prefix: Some(0xF3),
    ..WORD
};

impl Form {
    pub(super) fn byte(self, byte: Reg) -> Self {
        Self { byte, ..self }
    }

    fn byte_at(self, place: Place) -> Self {
        match place {
            Place::Reg(reg) => self.byte(reg),
            _ => self,
        }
    }

    pub(super) fn after(self, after: usize) -> Self {
        Self { after, ..self }
    }
}

/// The first bytes of an instruction of the newer form: what older ones have as a prefix,
/// by its number, and the table that the opcode is from.
#[derive(Clone, Copy)]
pub struct Vex {
    prefix: u8,
    table: u8,
    wide: bool,
}

impl Vex {
    pub const fn new(prefix: u8, table: u8) -> Self {
        Self {
            prefix,
            table,
            wide: false,
        }
    }

    pub const fn wide(self, wide: bool) -> Self {
        Self { wide, ..self }
    }
}

/// A jump whose goal is not known yet: the place of its distance.
#[derive(Clone, Copy, Debug)]
pub struct Hole(pub usize);

#[derive(Default)]
pub struct Asm {
    pub code: Vec<u8>,
    /// Where the code will lie, from the start of the code memory.
    pub base: usize,
}

impl Asm {
    pub fn new(base: usize) -> Self {
        Self {
            code: Vec::new(),
            base,
        }
    }

    pub fn here(&self) -> usize {
        self.code.len()
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }

    // Forms.

    /// The operand bytes: `reg` beside `place`. `after` bytes of the instruction follow.
    fn operands(&mut self, reg: Reg, place: Place, after: usize) {
        let reg = (reg as u8 & 7) << 3;
        let (base, index, by) = match place {
            Place::Reg(other) => return self.code.push(0xC0 | reg | other as u8 & 7),
            Place::Code(goal) => {
                self.code.push(reg | 5);
                let next = self.base + self.here() + 4 + after;
                return self.bytes(&distance(next, goal));
            }
            Place::At(base, by) => (base, None, by),
            Place::Sum(base, index, by) => (base, Some(index), by),
        };
        let low = base as u8 & 7;
        // A base of 5 without a constant would mean something else.
        let form = match by {
            0 if low != 5 => 0,
            -128..=127 => 0x40,
            _ => 0x80,
        };
        match index {
            Some(index) => {
                debug_assert!(index != RSP);
                self.bytes(&[form | reg | 4, (index as u8 & 7) << 3 | low]);
            }
            None if low == 4 => self.bytes(&[form | reg | 4, 0x24]),
            None => self.code.push(form | reg | low),
        }
        match form {
            0 => {}
            0x40 => self.code.push(by as u8),
            _ => self.bytes(&by.to_le_bytes()),
        }
    }

    /// An instruction of the older form.
    pub(super) fn plain(&mut self, form: Form, opcode: &[u8], reg: Reg, place: Place) {
        self.code.extend(form.prefix);
        let (x, b) = high_bits(place);
        let rex = u8::from(form.wide) << 3 | (reg as u8 >> 3) << 2 | x << 1 | b;
        // Without this byte, the numbers 4 to 7 are other registers of 8 bits.
        if rex != 0 || (4..8).contains(&form.byte) {
            self.code.push(0x40 | rex);
        }
        self.bytes(opcode);
        self.operands(reg, place, form.after);
    }

    /// An instruction of the newer form with up to three operands; `middle` is the one that
    /// is always a register, 0 if there is none.
    pub fn vex(&mut self, vex: Vex, opcode: u8, d: Reg, middle: Reg, place: Place, after: usize) {
        let (x, b) = high_bits(place);
        let r = d as u8 >> 3;
        let rest = (!middle as u8 & 15) << 3 | vex.prefix;
        if x | b == 0 && !vex.wide && vex.table == 1 {
            self.bytes(&[0xC5, (r ^ 1) << 7 | rest, opcode]);
        } else {
            let high = (r ^ 1) << 7 | (x ^ 1) << 6 | (b ^ 1) << 5 | vex.table;
            self.bytes(&[0xC4, high, u8::from(vex.wide) << 7 | rest, opcode]);
        }
        self.operands(d, place, after);
    }

    // Moves.

    /// A register or 4 bytes of memory.
    pub fn mov(&mut self, d: Reg, from: impl Into<Place>) {
        match from.into() {
            Place::Reg(from) if from == d => {}
            from => self.plain(WORD, &[0x8B], d, from),
        }
    }

    pub fn mov_x(&mut self, d: Reg, from: impl Into<Place>) {
        self.plain(WIDE, &[0x8B], d, from.into());
    }

    /// The lowest `1 << size` bytes of a register into memory.
    pub fn store(&mut self, size: usize, to: Place, from: Reg) {
        match size {
            0 => self.plain(WORD.byte(from), &[0x88], from, to),
            1 => self.plain(HALF, &[0x89], from, to),
            2 => self.plain(WORD, &[0x89], from, to),
            _ => self.plain(WIDE, &[0x89], from, to),
        }
    }

    /// `1 << size` bytes of memory; zeros go before them.
    pub fn load(&mut self, size: usize, d: Reg, from: Place) {
        match size {
            0 => self.zero_byte(d, from),
            1 => self.plain(WORD, &[0x0F, 0xB7], d, from),
            2 => self.mov(d, from),
            _ => self.mov_x(d, from),
        }
    }

    /// A constant into 4 bytes of memory.
    pub fn store_const(&mut self, to: Place, value: u32) {
        self.plain(WORD.after(4), &[0xC7], 0, to);
        self.bytes(&value.to_le_bytes());
    }

    /// A constant into a register; leaves the flags alone.
    pub fn set(&mut self, d: Reg, value: u32) {
        self.short(0xB8, d);
        self.bytes(&value.to_le_bytes());
    }

    pub fn set_x(&mut self, d: Reg, value: u64) {
        self.bytes(&[0x48 | d as u8 >> 3, 0xB8 | d as u8 & 7]);
        self.bytes(&value.to_le_bytes());
    }

    /// Bytes and halves, made longer with zeros or with their sign.
    pub fn zero_byte(&mut self, d: Reg, from: impl Into<Place>) {
        let from = from.into();
        self.plain(WORD.byte_at(from), &[0x0F, 0xB6], d, from);
    }

    pub fn zero_half(&mut self, d: Reg, from: Reg) {
        self.plain(WORD, &[0x0F, 0xB7], d, from.into());
    }

    pub fn sign_byte(&mut self, d: Reg, from: Reg) {
        self.plain(WORD.byte(from), &[0x0F, 0xBE], d, from.into());
    }

    pub fn sign_half(&mut self, d: Reg, from: Reg) {
        self.plain(WORD, &[0x0F, 0xBF], d, from.into());
    }

    /// 32 bits to 64 with the sign.
    pub fn sign_word(&mut self, d: Reg, from: Reg) {
        self.plain(WIDE, &[0x63], d, from.into());
    }

    /// Loads and stores of `1 << size` bytes, from 1 on, that turn their order. A load of
    /// two leaves the rest of the register.
    pub fn load_turned(&mut self, size: usize, d: Reg, from: Place) {
        self.plain(turned(size), &[0x0F, 0x38, 0xF0], d, from);
    }

    pub fn store_turned(&mut self, size: usize, to: Place, from: Reg) {
        self.plain(turned(size), &[0x0F, 0x38, 0xF1], from, to);
    }

    /// Turns the order of the lowest `1 << size` bytes of a register.
    pub fn turn(&mut self, size: usize, d: Reg) {
        match size {
            0 => {}
            1 => {
                self.plain(HALF.after(1), &[0xC1], 0, d.into());
                self.code.push(8);
            }
            2 => {
                if d >= 8 {
                    self.code.push(0x41);
                }
                self.bytes(&[0x0F, 0xC8 | d as u8 & 7]);
            }
            _ => self.bytes(&[0x48 | d as u8 >> 3, 0x0F, 0xC8 | d as u8 & 7]),
        }
    }

    pub fn push(&mut self, reg: Reg) {
        self.short(0x50, reg);
    }

    pub fn pop(&mut self, reg: Reg) {
        self.short(0x58, reg);
    }

    /// Instructions with the register in the opcode.
    fn short(&mut self, opcode: u8, reg: Reg) {
        if reg >= 8 {
            self.code.push(0x41);
        }
        self.code.push(opcode | reg as u8 & 7);
    }

    /// The address itself, cut to 32 bits. Leaves the flags alone.
    pub fn lea(&mut self, d: Reg, of: Place) {
        self.plain(WORD, &[0x8D], d, of);
    }

    pub fn lea_x(&mut self, d: Reg, of: Place) {
        self.plain(WIDE, &[0x8D], d, of);
    }

    // Jumps.

    fn distance_to(&mut self, goal: usize) {
        let next = self.base + self.here() + 4;
        self.bytes(&distance(next, goal));
    }

    /// To a known place in the code memory.
    pub fn jump(&mut self, goal: usize) {
        self.code.push(0xE9);
        self.distance_to(goal);
    }

    pub fn call(&mut self, goal: usize) {
        self.code.push(0xE8);
        self.distance_to(goal);
    }

    pub fn jump_if(&mut self, cond: Cond) -> Hole {
        self.bytes(&[0x0F, 0x80 | cond as u8, 0, 0, 0, 0]);
        Hole(self.here() - 4)
    }

    pub fn jump_reg(&mut self, to: Reg) {
        self.plain(WORD, &[0xFF], 4, to.into());
    }

    pub fn call_reg(&mut self, to: Reg) {
        self.plain(WORD, &[0xFF], 2, to.into());
    }

    pub fn ret(&mut self) {
        self.code.push(0xC3);
    }

    /// The goal is counted from the start of the code memory.
    pub fn fill(&mut self, hole: Hole, goal: usize) {
        let distance = distance(self.base + hole.0 + 4, goal);
        self.code[hole.0..hole.0 + 4].copy_from_slice(&distance);
    }

    pub fn fill_here(&mut self, hole: Hole) {
        self.fill(hole, self.base + self.here());
    }

    /// Up to a multiple of `to` bytes, with instructions that stop a program.
    pub fn align(&mut self, to: usize) {
        while !(self.base + self.here()).is_multiple_of(to) {
            self.code.push(0xCC);
        }
    }
}

/// The distance from the end of an instruction to its goal.
pub fn distance(next: usize, goal: usize) -> [u8; 4] {
    ((goal as i64 - next as i64) as i32).to_le_bytes()
}

fn turned(size: usize) -> Form {
    match size {
        1 => HALF,
        2 => WORD,
        _ => WIDE,
    }
}

/// The highest bits of the numbers of an operand's registers: index and base.
fn high_bits(place: Place) -> (u8, u8) {
    match place {
        Place::Reg(reg) | Place::At(reg, _) => (0, reg as u8 >> 3),
        Place::Sum(base, index, _) => (index as u8 >> 3, base as u8 >> 3),
        Place::Code(_) => (0, 0),
    }
}
