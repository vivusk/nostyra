//! Writes x86-64 instructions as bytes, with the processor's own registers. Encodings from
//! Intel's architecture manual, volume 2.

/// A register of the processor, of either kind.
pub type Hard = u32;

pub const RAX: Hard = 0;
pub const RCX: Hard = 1;
pub const RDX: Hard = 2;
pub const RBX: Hard = 3;
pub const RSP: Hard = 4;
pub const RBP: Hard = 5;
pub const RSI: Hard = 6;
pub const RDI: Hard = 7;

/// The operand of an instruction that may be in memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Reg(Hard),
    /// At a register plus a constant.
    At(Hard, i32),
    /// At the sum of two registers and a constant.
    Sum(Hard, Hard, i32),
    /// At a register plus four times another one.
    Words(Hard, Hard),
    /// In the code memory, counted from its start.
    Code(usize),
}

impl From<Hard> for Place {
    fn from(reg: Hard) -> Self {
        Self::Reg(reg)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Test {
    Below = 2,
    NotBelow = 3,
    Equal = 4,
    NotEqual = 5,
    NotAbove = 6,
    Above = 7,
    Sign = 8,
    NoSign = 9,
    /// After a comparison of numbers: one of them was none.
    Unordered = 10,
    Less = 12,
    NotLess = 13,
    NotGreater = 14,
    Greater = 15,
}

/// Operations with a common form, by their numbers there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Alu {
    Add = 0,
    Or = 1,
    And = 4,
    Sub = 5,
    Xor = 6,
    Cmp = 7,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Shift {
    TurnRight = 1,
    Left = 4,
    Right = 5,
    RightSigned = 7,
}

/// What an instruction of the older form has besides its opcode and operands.
#[derive(Clone, Copy)]
pub struct Form {
    prefix: Option<u8>,
    /// 64 bits instead of 32.
    wide: bool,
    /// The register of which 8 bits are meant, or 0.
    byte: Hard,
    /// Bytes that follow the operands.
    after: usize,
}

pub const WORD: Form = Form {
    prefix: None,
    wide: false,
    byte: 0,
    after: 0,
};
pub const WIDE: Form = Form { wide: true, ..WORD };
const HALF: Form = Form {
    prefix: Some(0x66),
    ..WORD
};
/// Named after what this prefix means elsewhere.
const REPEATED: Form = Form {
    prefix: Some(0xF3),
    ..WORD
};

impl Form {
    pub fn wide(self, wide: bool) -> Self {
        Self { wide, ..self }
    }

    fn after(self, after: usize) -> Self {
        Self { after, ..self }
    }

    fn byte_at(self, place: Place) -> Self {
        match place {
            Place::Reg(byte) => Self { byte, ..self },
            _ => self,
        }
    }
}

/// The first bytes of an instruction of the newer form: what older ones have as a prefix,
/// by its number, and the table that the opcode is from.
#[derive(Clone, Copy)]
pub struct Vex {
    pub prefix: u8,
    pub table: u8,
    pub wide: bool,
}

#[derive(Default)]
pub struct Writer {
    pub code: Vec<u8>,
    /// Where the code will lie, from the start of the code memory.
    pub base: usize,
}

impl Writer {
    pub fn here(&self) -> usize {
        self.code.len()
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }

    // ---- forms ----

    /// The operand bytes: `reg` beside `place`. `after` bytes of the instruction follow.
    fn operands(&mut self, reg: Hard, place: Place, after: usize) {
        let reg = (reg as u8 & 7) << 3;
        let (base, index, by) = match place {
            Place::Reg(other) => return self.code.push(0xC0 | reg | other as u8 & 7),
            Place::Code(goal) => {
                self.code.push(reg | 5);
                let next = self.base + self.here() + 4 + after;
                return self.bytes(&distance(next, goal));
            }
            Place::At(base, by) => (base, None, by),
            Place::Sum(base, index, by) => (base, Some((index, 0)), by),
            Place::Words(base, index) => (base, Some((index, 2)), 0),
        };
        let low = base as u8 & 7;
        // A base of 5 without a constant would mean something else.
        let form = match by {
            0 if low != 5 => 0,
            -128..=127 => 0x40,
            _ => 0x80,
        };
        match index {
            Some((index, scale)) => {
                debug_assert!(index != RSP);
                self.bytes(&[form | reg | 4, scale << 6 | (index as u8 & 7) << 3 | low]);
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
    pub fn plain(&mut self, form: Form, opcode: &[u8], reg: Hard, place: Place) {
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
    pub fn vex(&mut self, vex: Vex, opcode: u8, d: Hard, middle: Hard, place: Place, after: usize) {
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

    // ---- moves; they leave the flags alone ----

    /// 4 bytes; the upper half of a register becomes zero.
    pub fn mov(&mut self, d: Hard, from: impl Into<Place>) {
        self.plain(WORD, &[0x8B], d, from.into());
    }

    pub fn mov_x(&mut self, d: Hard, from: impl Into<Place>) {
        self.plain(WIDE, &[0x8B], d, from.into());
    }

    /// The lowest `1 << size` bytes of a register into memory.
    pub fn store(&mut self, size: usize, to: Place, from: Hard) {
        match size {
            0 => self.plain(WORD.byte_at(from.into()), &[0x88], from, to),
            1 => self.plain(HALF, &[0x89], from, to),
            2 => self.plain(WORD, &[0x89], from, to),
            _ => self.plain(WIDE, &[0x89], from, to),
        }
    }

    /// `1 << size` bytes of zero.
    pub fn store_zero(&mut self, size: usize, to: Place) {
        match size {
            0 => self.plain(WORD.after(1), &[0xC6], 0, to),
            1 => self.plain(HALF.after(2), &[0xC7], 0, to),
            2 => self.plain(WORD.after(4), &[0xC7], 0, to),
            _ => self.plain(WIDE.after(4), &[0xC7], 0, to),
        }
        self.bytes(&[0; 4][..(1 << size).min(4)]);
    }

    /// `1 << size` bytes, made longer with zeros or, to 64 bits, with their sign.
    pub fn load(&mut self, size: usize, signed: bool, d: Hard, from: Place) {
        match (size, signed) {
            (0, false) => self.plain(WORD.byte_at(from), &[0x0F, 0xB6], d, from),
            (1, false) => self.plain(WORD, &[0x0F, 0xB7], d, from),
            (2, false) => self.mov(d, from),
            (0, true) => self.plain(WIDE, &[0x0F, 0xBE], d, from),
            (1, true) => self.plain(WIDE, &[0x0F, 0xBF], d, from),
            (2, true) => self.plain(WIDE, &[0x63], d, from),
            _ => self.mov_x(d, from),
        }
    }

    /// One or two bytes, made longer to 32 bits with their sign.
    pub fn load_signed(&mut self, size: usize, d: Hard, from: Place) {
        let form = if size == 0 { WORD.byte_at(from) } else { WORD };
        self.plain(form, &[0x0F, 0xBE | size as u8], d, from);
    }

    pub fn set(&mut self, d: Hard, value: u32) {
        self.short(0xB8, d);
        self.bytes(&value.to_le_bytes());
    }

    pub fn set_x(&mut self, d: Hard, value: u64) {
        if value >> 32 == 0 {
            self.set(d, value as u32);
        } else if value as i32 as i64 as u64 == value {
            self.plain(WIDE.after(4), &[0xC7], 0, d.into());
            self.bytes(&(value as u32).to_le_bytes());
        } else {
            self.bytes(&[0x48 | d as u8 >> 3, 0xB8 | d as u8 & 7]);
            self.bytes(&value.to_le_bytes());
        }
    }

    pub fn push(&mut self, reg: Hard) {
        self.short(0x50, reg);
    }

    pub fn pop(&mut self, reg: Hard) {
        self.short(0x58, reg);
    }

    /// Instructions with the register in the opcode.
    fn short(&mut self, opcode: u8, reg: Hard) {
        if reg >= 8 {
            self.code.push(0x41);
        }
        self.code.push(opcode | reg as u8 & 7);
    }

    /// The address itself.
    pub fn lea(&mut self, wide: bool, d: Hard, of: Place) {
        self.plain(WORD.wide(wide), &[0x8D], d, of);
    }

    /// 1 or 0 into a whole register.
    pub fn set_if(&mut self, test: Test, d: Hard) {
        self.plain(
            WORD.byte_at(d.into()),
            &[0x0F, 0x90 | test as u8],
            0,
            d.into(),
        );
        self.load(0, false, d, d.into());
    }

    pub fn mov_if(&mut self, test: Test, wide: bool, d: Hard, from: Place) {
        self.plain(WORD.wide(wide), &[0x0F, 0x40 | test as u8], d, from);
    }

    // ---- integers; these change the flags ----

    pub fn alu(&mut self, what: Alu, wide: bool, d: Hard, with: impl Into<Place>) {
        self.plain(WORD.wide(wide), &[(what as u8) << 3 | 3], d, with.into());
    }

    /// With a register, on memory.
    pub fn alu_store(&mut self, what: Alu, wide: bool, d: Place, with: Hard) {
        self.plain(WORD.wide(wide), &[(what as u8) << 3 | 1], with, d);
    }

    pub fn alu_const(&mut self, what: Alu, wide: bool, d: impl Into<Place>, value: i32) {
        let form = WORD.wide(wide);
        if let Ok(short) = i8::try_from(value) {
            self.plain(form.after(1), &[0x83], what as Hard, d.into());
            self.code.push(short as u8);
        } else {
            self.plain(form.after(4), &[0x81], what as Hard, d.into());
            self.bytes(&value.to_le_bytes());
        }
    }

    /// Whether a register is zero, or below it.
    pub fn test(&mut self, wide: bool, a: Hard) {
        self.plain(WORD.wide(wide), &[0x85], a, a.into());
    }

    pub fn compare_byte(&mut self, a: Place, value: u8) {
        self.plain(WORD.byte_at(a).after(1), &[0x80], Alu::Cmp as Hard, a);
        self.code.push(value);
    }

    pub fn test_const(&mut self, a: Place, value: u32) {
        self.plain(WORD.after(4), &[0xF7], 0, a);
        self.bytes(&value.to_le_bytes());
    }

    pub fn not(&mut self, wide: bool, d: Hard) {
        self.plain(WORD.wide(wide), &[0xF7], 2, d.into());
    }

    pub fn neg(&mut self, d: Hard) {
        self.plain(WORD, &[0xF7], 3, d.into());
    }

    /// `rdx:rax / by`; the quotient goes into `rax`, the rest into `rdx`.
    pub fn div(&mut self, signed: bool, by: Hard) {
        self.plain(WORD, &[0xF7], 6 + Hard::from(signed), by.into());
    }

    /// The sign of `rax` into all of `rdx`.
    pub fn sign_into_rdx(&mut self) {
        self.code.push(0x99);
    }

    pub fn mul(&mut self, wide: bool, d: Hard, by: Place) {
        self.plain(WORD.wide(wide), &[0x0F, 0xAF], d, by);
    }

    pub fn shift_const(&mut self, how: Shift, wide: bool, d: Hard, by: u32) {
        self.plain(WORD.wide(wide).after(1), &[0xC1], how as Hard, d.into());
        self.code.push(by as u8);
    }

    /// Shifts by the lowest 5 or 6 bits of a register. These leave the flags alone.
    pub fn shift_by(&mut self, how: Shift, wide: bool, d: Hard, from: Place, by: Hard) {
        let prefix = match how {
            Shift::Left => 1,
            Shift::RightSigned => 2,
            Shift::Right => 3,
            Shift::TurnRight => unreachable!("there is no such instruction"),
        };
        let vex = Vex {
            prefix,
            table: 2,
            wide,
        };
        self.vex(vex, 0xF7, d, by, from, 0);
    }

    pub fn leading_zeros(&mut self, d: Hard, from: Hard) {
        self.plain(REPEATED, &[0x0F, 0xBD], d, from.into());
    }

    /// The rounding of the machine, from and to memory.
    pub fn store_rounding(&mut self, to: Place) {
        self.plain(WORD, &[0x0F, 0xAE], 3, to);
    }

    pub fn load_rounding(&mut self, from: Place) {
        self.plain(WORD, &[0x0F, 0xAE], 2, from);
    }

    // ---- jumps ----

    /// To a known place in the code memory.
    pub fn jump(&mut self, goal: usize) {
        self.code.push(0xE9);
        self.distance_to(goal);
    }

    pub fn call(&mut self, goal: usize) {
        self.code.push(0xE8);
        self.distance_to(goal);
    }

    fn distance_to(&mut self, goal: usize) {
        let next = self.base + self.here() + 4;
        self.bytes(&distance(next, goal));
    }

    /// Gives the place of the distance, as the next one does.
    pub fn jump_somewhere(&mut self) -> usize {
        self.bytes(&[0xE9, 0, 0, 0, 0]);
        self.here() - 4
    }

    pub fn jump_if(&mut self, test: Test) -> usize {
        self.bytes(&[0x0F, 0x80 | test as u8, 0, 0, 0, 0]);
        self.here() - 4
    }

    /// The jump goes to the next instruction to come.
    pub fn land(&mut self, hole: usize) {
        let by = distance(hole + 4, self.here());
        self.code[hole..hole + 4].copy_from_slice(&by);
    }

    pub fn jump_reg(&mut self, to: Hard) {
        self.plain(WORD, &[0xFF], 4, to.into());
    }

    pub fn call_reg(&mut self, to: Hard) {
        self.plain(WORD, &[0xFF], 2, to.into());
    }

    pub fn ret(&mut self) {
        self.code.push(0xC3);
    }
}

/// The distance from the end of an instruction to its goal.
pub fn distance(next: usize, goal: usize) -> [u8; 4] {
    ((goal as i64 - next as i64) as i32).to_le_bytes()
}

/// The highest bits of the numbers of an operand's registers: index and base.
fn high_bits(place: Place) -> (u8, u8) {
    match place {
        Place::Reg(reg) | Place::At(reg, _) => (0, reg as u8 >> 3),
        Place::Sum(base, index, _) | Place::Words(base, index) => {
            (index as u8 >> 3, base as u8 >> 3)
        }
        Place::Code(_) => (0, 0),
    }
}
