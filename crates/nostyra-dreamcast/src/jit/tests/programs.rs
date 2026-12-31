//! Random programs.

use std::fmt;

use crate::cpu::fpscr;
use crate::decode::SERVICE;

pub const DATA_AT: u32 = 0x8C01_0000;
pub const HANDLERS_AT: u32 = 0x8C01_1000;
const DATA: usize = 0x200;
const CODE: usize = 256;
const SLEEP: u16 = 0x001B;
/// Where the constants of a program are, behind its instructions.
const POOL: usize = CODE - 40;

pub struct Random(u64);

impl Random {
    pub fn new(seed: u32) -> Self {
        Self((u64::from(seed) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 24) as u32
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u32) as usize]
    }

    /// Bits that are often a floating-point number that needs care.
    fn number(&mut self) -> u32 {
        let bits = self.next();
        match self.below(12) {
            0 => bits & 1 << 31,
            1 => bits & 1 << 31 | 0x7F80_0000,
            2 => bits & 0x807F_FFFF,
            3 => bits | 0x7F80_0000,
            4 => bits & 0x80FF_FFFF | 0x0080_0000,
            5 => bits & 0x807F_FFFF | 0x7F00_0000,
            6 => bits & 0xFF,
            7 => 0x3F80_0000 | bits & 0x8070_0000,
            8 => bits,
            _ => bits & 0x81FF_FFFF | 0x3E00_0000,
        }
    }

    /// An address where something is, most of the time.
    fn address(&mut self, code_at: u32) -> u32 {
        let place = DATA_AT + 0x200 + self.below(0x100) * 4;
        match self.below(40) {
            0 => place + 1 + self.below(3),
            1 => place & 0x1FFF_FFFF,
            2 => place | 0x2000_0000,
            3 => 0xE000_0000 + self.below(0x100) * 4,
            // The program itself.
            4 => code_at + self.below(CODE as u32) * 2,
            // Registers of devices, and memory of the others.
            5 => 0xA05F_6900 + self.below(16) * 4,
            6 => 0xA500_0000 + self.below(64) * 4,
            7 => self.next(),
            8 => self.below(4),
            _ => place,
        }
    }
}

#[derive(Clone)]
pub struct Program {
    /// Everywhere, also over the end of a page: blocks that change all the time at the same
    /// place are given up.
    pub at: u32,
    pub code: [u16; CODE],
    pub data: Vec<u32>,
    pub registers: [u32; 16],
    pub numbers: [u32; 32],
    pub fpscr: u32,
    /// When there are events.
    pub times: Vec<u64>,
    /// From when on somebody looks for loops that only wait.
    pub looks_at: u64,
}

impl fmt::Display for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "FPSCR {:X}, times {:?}", self.fpscr, self.times)?;
        writeln!(f, "R {:X?}\nF {:X?}", self.registers, self.numbers)?;
        for (i, code) in self.code[..POOL].iter().enumerate() {
            if *code != 9 {
                let address = self.at + 2 * i as u32;
                writeln!(f, "{address:08X}: {code:04X}")?;
            }
        }
        write!(f, "pool {:X?}", &self.code[POOL..])
    }
}

/// An ELF file with one part.
pub fn elf(address: u32, bytes: &[u8]) -> Vec<u8> {
    let size = bytes.len() as u32;
    let mut file = b"\x7FELF\x01\x01\x01".to_vec();
    file.resize(16, 0);
    // A program for the SH, where it begins, and one entry of 32 bytes.
    let head = [2 | 42 << 16, 1, address, 52, 0, 0, 52 | 32 << 16, 1, 0];
    let entry = [1, 84, address, address, size, size, 7, 4];
    let words = head.iter().chain(&entry);
    file.extend(words.flat_map(|word: &u32| word.to_le_bytes()));
    file.extend(bytes);
    file
}

fn empty(random: &mut Random) -> Program {
    let at = 0x8C10_0000 + random.below(0x2000) * 4;
    let mut code = [SLEEP; CODE];
    for i in (POOL..CODE).step_by(2) {
        let value = if random.below(4) == 0 {
            random.number()
        } else {
            random.address(at)
        };
        (code[i], code[i + 1]) = (value as u16, (value >> 16) as u16);
    }
    let modes = [
        fpscr::TO_ZERO,
        0,
        fpscr::TO_ZERO | fpscr::PAIRS,
        fpscr::PAIRS,
        fpscr::DOUBLE,
        fpscr::DOUBLE | fpscr::TO_ZERO,
    ];
    let index = [random.pick(&[0, 1, 3, 4, 5, 11, 12]), random.below(8)];
    let more = random.below(7) as usize;
    let mut time = 0;
    let times = (0..4).map(|_| {
        time += u64::from([20, 200, 2000][random.below(3) as usize] + random.below(60));
        time
    });
    let times = times.collect();
    let mut registers: [u32; 16] = std::array::from_fn(|_| random.address(at));
    if random.below(2) == 0 {
        registers[0] = random.below(64) * 4;
    }
    Program {
        at,
        code,
        data: (0..DATA).map(|_| random.number()).collect(),
        registers,
        numbers: std::array::from_fn(|_| random.number()),
        fpscr: modes.get(more).copied().unwrap_or(fpscr::TO_ZERO) | (index[1] & 1) << 21,
        times,
        looks_at: match random.below(4) {
            0 => u64::from(random.below(400)),
            _ => u64::MAX,
        },
    }
}

/// One instruction of any kind, some place in a row of others that do nothing.
pub fn single(random: &mut Random) -> Program {
    let mut program = empty(random);
    program.code[..60].fill(9);
    for i in 0..4 {
        let code = random.next() as u16;
        program.code[2 + 10 * i] = if code == SERVICE { 9 } else { code };
    }
    program
}

/// An instruction that calculates with integers or numbers.
fn calculate(random: &mut Random) -> u16 {
    let (n, m) = (random.below(16) as u16, random.below(16) as u16);
    let byte = random.below(256) as u16;
    let two = |upper: u16, lower: u16| upper << 12 | n << 8 | m << 4 | lower;
    let one = |lower: u16| 0x4000 | n << 8 | lower;
    let real = |lower: u16| 0xF000 | n << 8 | lower;
    match random.below(20) {
        0 | 1 => {
            let which = [0, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15];
            two(3, random.pick(&which))
        }
        2 => two(2, random.pick(&[7, 8, 9, 10, 11, 12, 13, 14, 15])),
        3 => two(6, random.pick(&[3, 7, 8, 9, 10, 11, 12, 13, 14, 15])),
        4 | 5 => one(random.pick(&[
            0x00, 0x01, 0x04, 0x05, 0x08, 0x09, 0x10, 0x11, 0x15, 0x18, 0x19, 0x20, 0x21, 0x24,
            0x25, 0x28, 0x29,
        ])),
        6 => 0x7000 | n << 8 | byte,
        7 => 0xE000 | n << 8 | byte,
        8 => 0xC800 | random.pick(&[0, 0x100, 0x200, 0x300]) | byte,
        9 => two(4, random.pick(&[12, 13])),
        10 => random.pick(&[
            0x0008,
            0x0018,
            0x0028,
            0x0048,
            0x0058,
            0x0019,
            0x8800 | byte,
        ]),
        11 => random.pick(&[0x000A, 0x001A, 0x002A, 0x005A, 0x006A, 0x0029]) | n << 8,
        12 => one(random.pick(&[0x0A, 0x1A, 0x2A, 0x5A, 0x1E])),
        13..=15 => two(15, random.pick(&[0, 1, 2, 3, 4, 5, 12, 14])),
        16 | 17 => real(random.pick(&[0x0D, 0x1D, 0x2D, 0x3D, 0x4D, 0x5D, 0x6D, 0x8D, 0x9D])),
        18 => random.pick(&[
            0xF0ED | n << 8,
            0xF1FD | (n & 12) << 8,
            0xF0FD | (n & 14) << 8,
        ]),
        _ => random.pick(&[0xFBFD, 0xF3FD, real(0x7D), 0xC700 | byte]),
    }
}

/// An instruction with an address.
fn access(random: &mut Random) -> u16 {
    let (n, m) = (random.below(16) as u16, random.below(16) as u16);
    let byte = random.below(256) as u16;
    let two = |upper: u16, lower: u16| upper << 12 | n << 8 | m << 4 | lower;
    match random.below(12) {
        0 => two(2, random.pick(&[0, 1, 2, 4, 5, 6])),
        1 | 2 => two(6, random.pick(&[0, 1, 2, 4, 5, 6])),
        3 => two(random.pick(&[1, 5]), byte & 15),
        4 => 0x8000 | random.pick(&[0, 0x100, 0x400, 0x500]) | byte,
        5 => two(0, random.pick(&[4, 5, 6, 12, 13, 14, 15])),
        6 => 0xC000 | random.pick(&[0, 0x100, 0x200, 0x400, 0x500, 0x600]) | byte & 63,
        7..=9 => two(15, random.pick(&[6, 7, 8, 9, 10, 11])),
        10 => 0x4000 | n << 8 | random.pick(&[2, 0x12, 0x22, 0x52, 6, 0x16, 0x26, 0x56, 0x13]),
        _ => n << 8 | random.pick(&[0x83, 0x83, 0x93, 0xC3, 0x401B]),
    }
}

/// A number from behind the program goes to a register.
fn load_constant(random: &mut Random, at: usize) -> u16 {
    let goal = (POOL / 2 + random.below(20) as usize) - (at + 2) / 2;
    0xD000 | (random.below(16) as u16) << 8 | goal as u16
}

pub fn calculation(random: &mut Random) -> Program {
    let mut program = empty(random);
    let length = 20 + random.below(150) as usize;
    for i in 0..length {
        program.code[i] = calculate(random);
        if program.code[i] == 0xF3FD && random.below(3) != 0 {
            program.code[i] = 9;
        }
    }
    for register in &mut program.registers {
        *register = random.number();
    }
    program
}

pub fn mixed(random: &mut Random) -> Program {
    let mut program = empty(random);
    let length = 10 + random.below(POOL as u32 - 30) as usize;
    for i in 0..length {
        let to =
            |random: &mut Random| (random.below(length as u32 + 4) as i32 - i as i32 - 2) as u16;
        program.code[i] = match random.below(32) {
            0..=9 => calculate(random),
            10..=20 => access(random),
            21..=24 => load_constant(random, i),
            // BT, BF, BT/S and BF/S.
            25 | 26 => {
                let kind = random.pick(&[0x8900, 0x8B00, 0x8D00, 0x8F00]);
                kind | to(random).clamp_byte()
            }
            27 => random.pick(&[0xA000, 0xB000]) | to(random) & 0xFFF,
            28 => 0x4010 | (random.below(16) as u16) << 8,
            // RTS, JMP, JSR, BRAF, BSRF, RTE and TRAPA.
            29 => {
                let n = (random.below(16) as u16) << 8;
                random.pick(&[
                    0x0B,
                    0x402B | n,
                    0x400B | n,
                    0x0023 | n,
                    0x0003 | n,
                    0x2B,
                    0xC310,
                ])
            }
            // SR and FPSCR.
            30 => {
                let n = (random.below(16) as u16) << 8;
                random.pick(&[0x406A | n, 0x4066 | n, 0x4062 | n, 0x000E | n, 0x4007 | n])
            }
            _ => 9,
        };
    }
    program
}

trait Clamp {
    /// A distance in the lower byte.
    fn clamp_byte(self) -> u16;
}

impl Clamp for u16 {
    fn clamp_byte(self) -> u16 {
        (self as i16).clamp(-128, 127) as u16 & 0xFF
    }
}

/// Nothing but random bits.
pub fn noise(random: &mut Random) -> Program {
    let mut program = empty(random);
    for code in &mut program.code[..POOL] {
        *code = random.next() as u16;
        if *code == SERVICE {
            *code = 9;
        }
    }
    program
}
