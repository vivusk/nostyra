//! Random instructions, for the tests of the processor and for whole programs.

/// xorshift64*.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }
    pub fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }
    /// A register, but not those that hold addresses.
    fn register(&mut self) -> u32 {
        self.below(14)
    }
    /// Numbers of which some are special.
    pub fn float(&mut self) -> u32 {
        match self.below(16) {
            0 => 0,
            1 => 1 << 31,
            2 => 0x7F80_0000,
            3 => 0x7FC0_1234,
            4 => self.next(),
            5 => self.next() & 0x807F_FFFF,
            _ => (self.below(200) as f32 / 7.0 - 9.0).to_bits(),
        }
    }
}

/// The register with the address of data.
pub const DATA_REGISTER: u32 = 20;

/// Whether it sets a prefix for the next instruction of the vector unit.
pub fn is_prefix(opcode: u32) -> bool {
    opcode >> 26 == 0x37 && opcode >> 24 & 3 != 3
}

pub fn is_vector(opcode: u32) -> bool {
    matches!(opcode >> 26, 0x18 | 0x19 | 0x1B | 0x34 | 0x37 | 0x3C)
}

pub fn is_jump(opcode: u32) -> bool {
    match opcode >> 26 {
        1..=7 | 0x14..=0x17 => true,
        0x11 | 0x12 => opcode >> 21 & 31 == 8,
        _ => false,
    }
}

pub fn vector_opcode(random: &mut Random) -> u32 {
    let size = random.below(4);
    let base = (size & 1) << 7 | (size >> 1) << 15 | random.next() & 0x007F_7F7F;
    match random.below(12) {
        0 => 0x18 << 26 | random.below(2) << 23 | base,
        1 | 2 => 0x19 << 26 | [0, 1, 2, 4][random.below(4) as usize] << 23 | base,
        3 => 0x1B << 26 | [0, 2, 3, 5, 6, 7][random.below(6) as usize] << 23 | base,
        4 => 0x34 << 26 | base & 0xFFFF | random.below(32) << 16,
        5 => 0x34 << 26 | base & 0xFFFF | random.below(0x60) << 16,
        6 => 0x34 << 26 | base & 0xFFFF | (16 + random.below(6)) << 21 | random.below(31) << 16,
        7 => 0xDC00_0000 | random.next() & 0xF_FFFF | random.below(3) << 24,
        8 => 0xDF00_0000 | random.next() & 0xFF_FFFF,
        9 => 0x3C << 26 | random.below(4) << 23 | base | 0x8000,
        10 => 0x3C << 26 | 0x808080 & 0x8080 | base & 0x7F_7F7F,
        _ => 0x3C << 26 | [4, 5][random.below(2) as usize] << 23 | base | 0x8000,
    }
}

/// Instruction `at` of `length`. `start` is the address of the first one, in words.
fn opcode(random: &mut Random, at: usize, length: usize, start: u32) -> u32 {
    let (d, s, t) = (random.register(), random.register(), random.register());
    let immediate = random.next() & 0xFFFF;
    let offset = random.below(64) * 4;
    let memory = |op: u32, offset: u32| op << 26 | DATA_REGISTER << 21 | t << 16 | offset;
    match random.below(20) {
        0..=2 => {
            let function = [
                0x00, 0x02, 0x03, 0x04, 0x06, 0x07, 0x0A, 0x0B, 0x10, 0x11, 0x12, 0x13, 0x16, 0x17,
                0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27,
                0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F,
            ][random.below(34) as usize];
            let shift = random.below(32);
            s << 21 | t << 16 | d << 11 | shift << 6 | function
        }
        3..=5 => (8 + random.below(8)) << 26 | s << 21 | t << 16 | immediate,
        6 => {
            let (low, size) = (random.below(32), random.below(32));
            let ins = random.below(2);
            let high = if ins == 1 { low.max(size) } else { size };
            0x1F << 26 | s << 21 | t << 16 | high << 11 | low << 6 | (ins * 4)
        }
        7 => {
            let what = [2, 3, 0x10, 0x14, 0x18][random.below(5) as usize];
            0x1F << 26 | t << 16 | d << 11 | what << 6 | 0x20
        }
        8 | 9 => memory(
            [0x23, 0x2B, 0x31, 0x39, 0x23][random.below(5) as usize],
            offset,
        ),
        10 => memory(
            [
                0x20, 0x21, 0x22, 0x24, 0x25, 0x26, 0x28, 0x29, 0x2A, 0x2E, 0x38, 0x30,
            ][random.below(12) as usize],
            offset
                + if random.below(4) == 0 {
                    0
                } else {
                    random.below(4) & !1
                },
        ),
        11 => memory([0x32, 0x3A][random.below(2) as usize], offset),
        12 => {
            let op = [0x36, 0x3E, 0x35, 0x3D][random.below(4) as usize];
            memory(op, offset & if op & 1 == 0 { !15 } else { !0 }) | random.below(2)
        }
        13 | 14 => {
            let function = [0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 36][random.below(13) as usize];
            0x11 << 26 | 16 << 21 | t << 16 | s << 11 | d << 6 | function
        }
        15 => match random.below(6) {
            0 => 0x11 << 26 | t << 16 | s << 11,
            1 => 0x11 << 26 | 4 << 21 | t << 16 | s << 11,
            2 => 0x11 << 26 | 20 << 21 | s << 11 | d << 6 | 32,
            3 => 0x12 << 26 | [3, 7][random.below(2) as usize] << 21 | t << 16 | random.below(256),
            _ => 0x11 << 26 | 16 << 21 | t << 16 | s << 11 | 48 | random.below(16),
        },
        16 | 17 => vector_opcode(random),
        _ => {
            // Only forward, so that every program ends.
            let left = length - at;
            let distance = 1 + random.below(left.min(12) as u32);
            let branch = match random.below(10) {
                0..=5 => ([4, 5, 6, 7, 0x14, 0x15, 0x16, 0x17][random.below(8) as usize]) << 26,
                6 => {
                    let how = [0, 1, 2, 3, 16, 17][random.below(6) as usize];
                    return 1 << 26 | s << 21 | how << 16 | distance;
                }
                7 => return 0x11 << 26 | 8 << 21 | random.below(4) << 16 | distance,
                8 => return 0x12 << 26 | 8 << 21 | random.below(24) << 16 | distance,
                _ => {
                    let target = start + at as u32 + 1 + distance;
                    return (2 + random.below(2)) << 26 | target & 0x03FF_FFFF;
                }
            };
            let t = if branch >> 27 & 1 != 0 { 0 } else { t };
            branch | s << 21 | if random.below(2) == 0 { t << 16 } else { 0 } | distance
        }
    }
}

/// Instructions that begin at the address `start` and always reach what comes behind them.
pub fn body(random: &mut Random, length: usize, start: u32) -> Vec<u32> {
    let start = start / 4;
    let mut program = Vec::new();
    for at in 0..length {
        let mut op = opcode(random, at, length, start);
        let before = program.last().copied().unwrap_or(0);
        // Jumps behind jumps are not defined.
        while is_jump(before) && is_jump(op) {
            op = opcode(random, at, length, start);
        }
        // Prefixes stand right in front of what they change: the decoder relies on it.
        while is_prefix(before) && !is_vector(op) {
            op = vector_opcode(random);
        }
        program.push(op);
    }
    // Uses up a prefix at the end: vzero.s.
    program.push(0xD006_0000);
    program.extend([0; 14]);
    program
}
