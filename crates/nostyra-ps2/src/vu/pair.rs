//! Two instructions that start together, and what they read and write.

use super::lower::{kind_of, FCSET, FSSET};
use super::upper::Upper;

/// The fields of an instruction word, upper or lower.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Word(pub u32);

impl Word {
    /// Which of x, y, z, w an instruction means; x is the highest bit.
    pub const fn fields(self) -> u32 {
        self.0 >> 21 & 15
    }
    pub const fn ft(self) -> usize {
        (self.0 >> 16 & 31) as usize
    }
    pub const fn fs(self) -> usize {
        (self.0 >> 11 & 31) as usize
    }
    pub const fn fd(self) -> usize {
        (self.0 >> 6 & 31) as usize
    }
    pub const fn it(self) -> usize {
        (self.0 >> 16 & 15) as usize
    }
    pub const fn is(self) -> usize {
        (self.0 >> 11 & 15) as usize
    }
    pub const fn id(self) -> usize {
        (self.0 >> 6 & 15) as usize
    }
    /// The field of the second operand that all fields use, as a place.
    pub const fn one(self) -> usize {
        (self.0 & 3) as usize
    }
    /// The number of an instruction in the two large groups: 0 to 63 in the first, from
    /// 64 on in the second.
    pub const fn number(self) -> u32 {
        let low = self.0 & 63;
        if low < 60 {
            low
        } else {
            64 + (self.0 & 3 | self.0 >> 4 & 0x7C)
        }
    }
    /// A signed distance of 11 bits.
    pub const fn near(self) -> u32 {
        ((self.0 << 21) as i32 >> 21) as u32
    }
    /// The unsigned number of 15 bits in two parts.
    pub const fn long(self) -> u32 {
        self.0 & 0x7FF | self.0 >> 10 & 0x7800
    }
    /// The unsigned number of 12 bits in two parts.
    pub const fn flags(self) -> u32 {
        self.0 & 0x7FF | self.0 >> 10 & 0x800
    }
    /// A field of a register that single-number instructions choose: 0 is x.
    pub const fn fsf(self) -> usize {
        (self.0 >> 21 & 3) as usize
    }
    pub const fn ftf(self) -> usize {
        (self.0 >> 23 & 3) as usize
    }
}

/// Where the lower instruction's group with many members begins in `Lower`.
pub const GROUP: u32 = 0x40;

/// A register with the fields that count, as `Word::fields`.
pub type Use = (u8, u8);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Pair {
    pub upper: u32,
    pub lower: u32,
    /// What is read, unused places with no fields: two by the upper instruction, then
    /// two by the lower one.
    pub reads: [Use; 4],
    /// What the upper and the lower instruction write.
    pub writes: [Use; 2],
    /// Integer registers, one bit each.
    pub integers_read: u16,
    pub integer_written: u16,
    pub what: u16,
    /// The upper instruction taken apart, and `lower::kind_of`.
    pub above: Upper,
    pub below: u8,
    /// All fields of all vectors that are read, a bit each, and those that are written.
    pub fields_read: u128,
    pub fields_written: u128,
}

/// Bits of `Pair::what`.
pub mod what {
    /// The lower word is a number for the I register.
    pub const NUMBER: u16 = 1;
    pub const END: u16 = 1 << 1;
    pub const BRANCH: u16 = 1 << 2;
    /// The upper instruction sets the flags of calculations.
    pub const FLAGS: u16 = 1 << 3;
    pub const CLIPS: u16 = 1 << 4;
    pub const DIVIDES: u16 = 1 << 5;
    pub const WAITS_Q: u16 = 1 << 6;
    pub const ELEMENTARY: u16 = 1 << 7;
    pub const WAITS_P: u16 = 1 << 8;
    /// The integer comes from memory: it takes as long as a calculation.
    pub const LOADS_INTEGER: u16 = 1 << 9;
    pub const LOOKS_AT_MAC: u16 = 1 << 10;
    pub const LOOKS_AT_STATUS: u16 = 1 << 11;
    pub const LOOKS_AT_CLIP: u16 = 1 << 12;
    /// The lower instruction does something else than `Vu::lower` can do.
    pub const APART: u16 = 1 << 13;
}

const ALL: u8 = 15;

const fn field(place: usize) -> u8 {
    8 >> place
}

impl Pair {
    pub fn new(upper: u32, lower: u32) -> Self {
        let mut pair = Self {
            upper,
            lower,
            ..Self::default()
        };
        pair.look_at_upper(Word(upper));
        if upper >> 31 != 0 {
            pair.what |= what::NUMBER;
        } else {
            pair.look_at_lower(Word(lower));
        }
        if upper >> 30 & 1 != 0 {
            pair.what |= what::END;
        }
        // Register 0 never changes.
        for write in &mut pair.writes {
            if write.0 == 0 {
                write.1 = 0;
            }
        }
        pair.above = Upper::new(Word(upper));
        pair.below = kind_of(Word(lower));
        let all = |uses: &[Use]| {
            let fields = |(number, fields): &Use| u128::from(*fields) << (number * 4);
            uses.iter().fold(0, |all, one| all | fields(one))
        };
        // Register 0 is always there.
        pair.fields_read = all(&pair.reads) & !15;
        pair.fields_written = all(&pair.writes);
        const ONE_OF_ALL: u16 = what::NUMBER
            | what::BRANCH
            | what::DIVIDES
            | what::ELEMENTARY
            | what::LOOKS_AT_MAC
            | what::LOOKS_AT_STATUS
            | what::LOOKS_AT_CLIP;
        if pair.is(ONE_OF_ALL) || matches!(pair.below, 164 | 172 | FCSET | FSSET) {
            pair.what |= what::APART;
        }
        pair.integer_written &= !1;
        pair.integers_read &= !1;
        pair
    }

    pub fn is(&self, bits: u16) -> bool {
        self.what & bits != 0
    }

    fn look_at_upper(&mut self, op: Word) {
        let fields = op.fields() as u8;
        let (s, t, d) = (op.fs() as u8, op.ft() as u8, op.fd() as u8);
        let whole = [(s, fields), (t, fields)];
        let one = [(s, fields), (t, field(op.one()))];
        let alone = [(s, fields), (0, 0)];
        let number = op.number();
        let (reads, write, flags) = match number {
            0..=15 | 24..=27 => (one, (d, fields), true),
            16..=23 => (one, (d, fields), false),
            28 | 30 | 32..=39 => (alone, (d, fields), true),
            29 | 31 => (alone, (d, fields), false),
            40..=42 | 44..=46 => (whole, (d, fields), true),
            43 | 47 => (whole, (d, fields), false),
            64..=79 | 88..=91 => (one, (0, 0), true),
            80..=87 | 93 => (alone, (t, fields), false),
            92 | 94 | 96..=103 => (alone, (0, 0), true),
            95 => ([(s, 14), (t, 1)], (0, 0), false),
            104..=106 | 108..=110 => (whole, (0, 0), true),
            _ => ([(0, 0); 2], (0, 0), false),
        };
        self.reads[..2].copy_from_slice(&reads);
        // The outer product reads the other two fields.
        if matches!(number, 46 | 110) {
            self.reads[0].1 = 14;
            self.reads[1].1 = 14;
        }
        self.writes[0] = write;
        if flags {
            self.what |= what::FLAGS;
        }
        if number == 95 {
            self.what |= what::CLIPS;
        }
    }

    fn look_at_lower(&mut self, op: Word) {
        let fields = op.fields() as u8;
        let (s, t) = (op.fs() as u8, op.ft() as u8);
        let (is, it, id) = (1 << op.is(), 1 << op.it(), 1 << op.id());
        let mut first = (0, 0);
        let mut second = (0, 0);
        let mut write = (0, 0);
        let (read, written, bits) = match op.0 >> 25 {
            0x00 => {
                write = (t, fields);
                (is, 0, 0)
            }
            0x01 => {
                first = (s, fields);
                (it, 0, 0)
            }
            0x04 => (is, it, what::LOADS_INTEGER),
            0x05 => (is | it, 0, 0),
            0x08 | 0x09 => (is, it, 0),
            0x10 | 0x12 | 0x13 => (0, 2, what::LOOKS_AT_CLIP),
            0x1C => (0, it, what::LOOKS_AT_CLIP),
            0x14 | 0x16 | 0x17 => (0, it, what::LOOKS_AT_STATUS),
            0x18 | 0x1A | 0x1B => (is, it, what::LOOKS_AT_MAC),
            0x20 => (0, 0, what::BRANCH),
            0x21 => (0, it, what::BRANCH),
            0x24 => (is, 0, what::BRANCH),
            0x25 => (is, it, what::BRANCH),
            0x28 | 0x29 => (is | it, 0, what::BRANCH),
            0x2C..=0x2F => (is, 0, what::BRANCH),
            GROUP => match op.number() {
                48 | 49 | 52 | 53 => (is | it, id, 0),
                50 => (is, it, 0),
                112 => {
                    first = (s, fields);
                    write = (t, fields);
                    (0, 0, 0)
                }
                113 => {
                    // Each field gets its neighbour's.
                    first = (s, fields << 3 & 8 | fields >> 1);
                    write = (t, fields);
                    (0, 0, 0)
                }
                116 | 118 => {
                    write = (t, fields);
                    (is, is, 0)
                }
                117 | 119 => {
                    first = (s, fields);
                    (it, it, 0)
                }
                120 | 122 => {
                    first = (s, field(op.fsf()));
                    second = (t, field(op.ftf()));
                    (0, 0, what::DIVIDES)
                }
                121 => {
                    second = (t, field(op.ftf()));
                    (0, 0, what::DIVIDES)
                }
                123 => (0, 0, what::WAITS_Q),
                124 => {
                    first = (s, field(op.fsf()));
                    (0, it, 0)
                }
                125 => {
                    write = (t, fields);
                    (is, 0, 0)
                }
                126 => (is, it, what::LOADS_INTEGER),
                127 => (is | it, 0, 0),
                128 | 129 | 164 => {
                    write = (t, fields);
                    (0, 0, 0)
                }
                130 | 131 => {
                    first = (s, field(op.fsf()));
                    (0, 0, 0)
                }
                168 | 169 => (0, it, 0),
                172 => (is, 0, 0),
                176..=179 => {
                    first = (s, 14);
                    (0, 0, what::ELEMENTARY)
                }
                180 => {
                    first = (s, 12);
                    (0, 0, what::ELEMENTARY)
                }
                181 => {
                    first = (s, 10);
                    (0, 0, what::ELEMENTARY)
                }
                182 => {
                    first = (s, ALL);
                    (0, 0, what::ELEMENTARY)
                }
                184..=186 | 188..=190 => {
                    first = (s, field(op.fsf()));
                    (0, 0, what::ELEMENTARY)
                }
                187 => (0, 0, what::WAITS_P),
                _ => (0, 0, 0),
            },
            _ => (0, 0, 0),
        };
        self.reads[2] = first;
        self.reads[3] = second;
        self.writes[1] = write;
        self.integers_read = read;
        self.integer_written = written;
        self.what |= bits;
    }

    /// Cycles until an elementary function's result is there.
    pub fn elementary_cycles(&self) -> u32 {
        match Word(self.lower).number() {
            176 => 11,
            177 | 178 | 185 => 18,
            179 => 24,
            180 | 181 | 189 => 54,
            188 => 29,
            190 => 44,
            _ => 12,
        }
    }

    /// Cycles until a quotient is there.
    pub fn division_cycles(&self) -> u32 {
        if Word(self.lower).number() == 122 {
            13
        } else {
            7
        }
    }
}
