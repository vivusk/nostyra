//! The vector unit.
//!
//! 128 registers, eight matrices of 4x4. An instruction names a row or a column of a matrix, or
//! a part of one, by a number of seven bits. The common instructions without prefixes are in
//! `plain.rs`, built from the first functions here; [`run`] can do all of them.
//!
//! Sums are added up from the first element on. The hardware rounds in ways of its own, to
//! about as many digits.

use crate::cpu::{control, Cpu};
use crate::maths;

pub const NAN: u32 = 0x7F80_0001;

/// Where the elements of a vector are: by one less than its size, and its number.
pub static LANES: [[[u8; 4]; 128]; 4] = lanes();

const fn lanes() -> [[[u8; 4]; 128]; 4] {
    let mut all = [[[0; 4]; 128]; 4];
    let mut size = 0;
    while size < 4 {
        let mut register = 0;
        while register < 128 {
            let matrix = register >> 2 & 7;
            let line = register & 3;
            let (is_row, first) = match size {
                0 => (false, register >> 5 & 3),
                2 => (register >> 5 & 1 != 0, register >> 6 & 1),
                _ => (register >> 5 & 1 != 0, register >> 5 & 2),
            };
            let mut i = 0;
            while i < 4 {
                let place = (first + i) & 3;
                let (column, row) = if is_row { (place, line) } else { (line, place) };
                all[size][register][i] = (matrix * 16 + column * 4 + row) as u8;
                i += 1;
            }
            register += 1;
        }
        size += 1;
    }
    all
}

/// A column of a matrix, or a row of one that is named by its rows.
#[inline(always)]
pub const fn line(matrix: usize, i: usize) -> usize {
    matrix & 0x7C | (matrix + i) & 3
}

/// A number as a register. Numbers that are too small for all their digits become 0.
#[inline(always)]
pub fn register(value: f32) -> u32 {
    let bits = value.to_bits();
    if (bits & 0x7FFF_FFFF).wrapping_sub(0x0080_0000) < 0x7F00_0000 {
        bits
    } else {
        unusual(bits)
    }
}

#[inline(never)]
fn unusual(bits: u32) -> u32 {
    if bits & 0x7F80_0000 == 0 {
        bits & 1 << 31
    } else if bits & 0x007F_FFFF != 0 {
        NAN
    } else {
        bits
    }
}

/// `size` is one less than the number of elements that count; there are always four.
#[inline(always)]
pub fn load(v: &[u32; 128], number: usize, size: usize) -> [u32; 4] {
    let lanes = &LANES[size & 3][number & 127];
    [
        v[lanes[0] as usize & 127],
        v[lanes[1] as usize & 127],
        v[lanes[2] as usize & 127],
        v[lanes[3] as usize & 127],
    ]
}

#[inline(always)]
pub fn load_numbers(v: &[u32; 128], number: usize, size: usize) -> [f32; 4] {
    let [a, b, c, d] = load(v, number, size);
    [
        f32::from_bits(a),
        f32::from_bits(b),
        f32::from_bits(c),
        f32::from_bits(d),
    ]
}

#[inline(always)]
pub fn store(v: &mut [u32; 128], number: usize, size: usize, value: &[u32; 4]) {
    let lanes = &LANES[size & 3][number & 127];
    for i in 0..=size & 3 {
        v[lanes[i] as usize & 127] = value[i];
    }
}

/// The sum of the products of the first elements.
#[inline(always)]
pub fn dot(a: &[f32; 4], b: &[f32; 4], size: usize) -> f32 {
    let mut sum = a[0] * b[0];
    for i in 1..=size & 3 {
        sum += a[i] * b[i];
    }
    sum
}

const CONSTANTS: [f32; 8] = [0.0, 1.0, 2.0, 0.5, 3.0, 1.0 / 3.0, 0.25, 1.0 / 6.0];

/// What a prefix makes of a source.
fn prefixed(value: [u32; 4], prefix: u32) -> [u32; 4] {
    std::array::from_fn(|i| {
        let which = (prefix >> (2 * i) & 3) as usize;
        let is_size = prefix >> (8 + i) & 1 != 0;
        let mut bits = if prefix >> (12 + i) & 1 != 0 {
            CONSTANTS[which + if is_size { 4 } else { 0 }].to_bits()
        } else if is_size {
            value[which] & 0x7FFF_FFFF
        } else {
            value[which]
        };
        if prefix >> (16 + i) & 1 != 0 {
            bits ^= 1 << 31;
        }
        bits
    })
}

/// Numbers in the order in which the hardware compares them: by their bits.
fn order(bits: u32) -> i32 {
    let bits = bits as i32;
    bits ^ ((bits >> 31) as u32 >> 1) as i32
}

fn least(a: u32, b: u32) -> u32 {
    if order(a) < order(b) {
        a
    } else {
        b
    }
}

fn most(a: u32, b: u32) -> u32 {
    if order(a) < order(b) {
        b
    } else {
        a
    }
}

fn saturate(bits: u32, low: f32) -> u32 {
    let value = f32::from_bits(bits);
    if value.is_nan() {
        bits
    } else if value <= low {
        low.to_bits()
    } else if value >= 1.0 {
        1.0_f32.to_bits()
    } else {
        bits
    }
}

/// Constants of `vcst`.
const NAMED: [f32; 20] = [
    0.0,
    f32::MAX,
    std::f32::consts::SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_2_SQRT_PI,
    std::f32::consts::FRAC_2_PI,
    std::f32::consts::FRAC_1_PI,
    std::f32::consts::FRAC_PI_4,
    std::f32::consts::FRAC_PI_2,
    std::f32::consts::PI,
    std::f32::consts::E,
    std::f32::consts::LOG2_E,
    std::f32::consts::LOG10_E,
    std::f32::consts::LN_2,
    std::f32::consts::LN_10,
    2.0 * std::f32::consts::PI,
    std::f32::consts::FRAC_PI_6,
    std::f32::consts::LOG10_2,
    std::f32::consts::LOG2_10,
    0.866_025_4,
];

/// Half precision to single.
fn widen(half: u32) -> u32 {
    let sign = (half & 0x8000) << 16;
    let (exponent, part) = (half >> 10 & 31, half & 0x3FF);
    sign | match (exponent, part) {
        (0, 0) => 0,
        (0, part) => {
            // Exact.
            (part as f32 / (1 << 24) as f32).to_bits()
        }
        (31, 0) => 0x7F80_0000,
        (31, part) => 0x7F80_0000 | part,
        _ => (exponent + 112) << 23 | part << 13,
    }
}

fn narrow(bits: u32) -> u32 {
    let sign = bits >> 16 & 0x8000;
    let exponent = (bits >> 23 & 0xFF) as i32 - 112;
    let part = bits & 0x7F_FFFF;
    sign | match exponent {
        143 if part != 0 => 0x7C01,
        31.. => 0x7C00,
        1..=30 => (exponent as u32) << 10 | part >> 13,
        -9..=0 => (part | 0x80_0000) >> (14 - exponent),
        _ => 0,
    }
}

struct Unit<'a> {
    cpu: &'a mut Cpu,
    opcode: u32,
    /// One less than the number of elements.
    size: usize,
}

impl Unit<'_> {
    fn s_as(&self, size: usize) -> [u32; 4] {
        let number = self.opcode as usize >> 8 & 127;
        prefixed(
            load(&self.cpu.v, number, size),
            self.cpu.vc[control::PREFIX_S],
        )
    }
    fn t_as(&self, size: usize) -> [u32; 4] {
        let number = self.opcode as usize >> 16 & 127;
        prefixed(
            load(&self.cpu.v, number, size),
            self.cpu.vc[control::PREFIX_T],
        )
    }
    fn s(&self) -> [u32; 4] {
        self.s_as(self.size)
    }
    fn t(&self) -> [u32; 4] {
        self.t_as(self.size)
    }

    fn write_as(&mut self, value: [u32; 4], size: usize) {
        let prefix = self.cpu.vc[control::PREFIX_D];
        let lanes = LANES[size][self.opcode as usize & 127];
        for i in 0..=size {
            if prefix >> (8 + i) & 1 != 0 {
                continue;
            }
            let bits = match prefix >> (2 * i) & 3 {
                1 => saturate(value[i], 0.0),
                3 => saturate(value[i], -1.0),
                _ => value[i],
            };
            self.cpu.v[usize::from(lanes[i]) & 127] = bits;
        }
    }
    fn write(&mut self, value: [u32; 4]) {
        self.write_as(value, self.size);
    }
    fn write_numbers(&mut self, value: [f32; 4]) {
        self.write(value.map(register));
    }

    fn each(&mut self, what: impl Fn(f32) -> f32) {
        let mut value = self.s();
        for bits in &mut value[..=self.size] {
            *bits = register(what(f32::from_bits(*bits)));
        }
        self.write(value);
    }
    fn each_two(&mut self, what: impl Fn(f32, f32) -> f32) {
        let (s, t) = (self.s().map(f32::from_bits), self.t().map(f32::from_bits));
        self.write_numbers(std::array::from_fn(|i| what(s[i], t[i])));
    }
    fn each_bits(&mut self, what: impl Fn(u32) -> u32) {
        let value = self.s().map(what);
        self.write(value);
    }

    fn compare(&mut self) {
        let (s, t) = (self.s(), self.t());
        let how = self.opcode & 15;
        let mut result = 0;
        for i in 0..=self.size {
            let (a, b) = (f32::from_bits(s[i]), f32::from_bits(t[i]));
            let holds = match how & 7 {
                _ if how < 8 => match how {
                    0 => false,
                    1 => a == b,
                    2 => a < b,
                    3 => a <= b,
                    4 => true,
                    5 => a != b,
                    6 => a >= b,
                    _ => a > b,
                },
                kind => {
                    let is = match kind & 3 {
                        0 => a == 0.0,
                        1 => a.is_nan(),
                        2 => a.is_infinite(),
                        _ => a.is_nan() || a.is_infinite(),
                    };
                    is != (kind & 4 != 0)
                }
            };
            result |= u32::from(holds) << i;
        }
        let lanes = (2 << self.size) - 1;
        let any = u32::from(result != 0) << 4;
        let all = u32::from(result == lanes) << 5;
        let cc = &mut self.cpu.vc[control::CC];
        *cc = *cc & !(lanes | 0x30) | result | any | all;
    }

    /// 0x34, by bits 16 to 25.
    fn one_source(&mut self) {
        let which = self.opcode >> 16 & 31;
        match self.opcode >> 21 & 31 {
            0 => self.calculate(which),
            1 => self.convert(which),
            2 => self.arrange(which),
            3 => {
                let value = NAMED.get(which as usize).copied().unwrap_or(0.0);
                self.write([value.to_bits(); 4]);
            }
            how @ 16..=19 => {
                let scale = f64::from(1_u32 << which);
                self.each_bits(|bits| {
                    let value = f32::from_bits(bits);
                    if value.is_nan() {
                        return 0x7FFF_FFFF;
                    }
                    let value = f64::from(value) * scale;
                    let whole = match how {
                        16 => value.round_ties_even(),
                        17 => value.trunc(),
                        18 => value.ceil(),
                        _ => value.floor(),
                    };
                    whole as i32 as u32
                });
            }
            20 => {
                let scale = 1.0 / (1_u32 << which) as f32;
                self.each_bits(|bits| register(bits as i32 as f32 * scale));
            }
            21 => {
                let cc = self.cpu.vc[control::CC];
                let wanted = u32::from(which & 8 == 0);
                let s = self.s();
                // What stays is written again, with the prefix.
                let old = load(&self.cpu.v, self.opcode as usize & 127, self.size);
                let bit = |i: usize| if which & 7 == 6 { i as u32 } else { which & 7 };
                self.write(std::array::from_fn(|i| {
                    if cc >> bit(i) & 1 == wanted {
                        s[i]
                    } else {
                        old[i]
                    }
                }));
            }
            // vwbn: brings numbers into a range that repeats.
            24..=31 => {
                let exponent = self.opcode >> 16 & 0xFF;
                self.each_bits(|bits| {
                    let range = f64::from(f32::from_bits(exponent.clamp(1, 254) << 23));
                    let value = f64::from(f32::from_bits(bits));
                    if !value.is_finite() {
                        return bits;
                    }
                    let rest = value - range * (value / range).trunc();
                    register((rest + range.copysign(value)) as f32)
                });
            }
            _ => {}
        }
    }

    fn calculate(&mut self, which: u32) {
        const ONE: u32 = 0x3F80_0000;
        match which {
            0 => self.each_bits(|bits| bits),
            1 => self.each_bits(|bits| bits & 0x7FFF_FFFF),
            2 => self.each_bits(|bits| bits ^ 1 << 31),
            3 => {
                let line = self.opcode as usize & if self.size == 1 { 1 } else { 3 };
                self.write(std::array::from_fn(|i| if i == line { ONE } else { 0 }));
            }
            4 => self.each_bits(|bits| saturate(bits, 0.0)),
            5 => self.each_bits(|bits| saturate(bits, -1.0)),
            6 => self.write([0; 4]),
            7 => self.write([ONE; 4]),
            16 => self.each(|x| 1.0 / x),
            17 => self.each(|x| 1.0 / x.sqrt()),
            18 => self.each(maths::sine),
            19 => self.each(maths::cosine),
            20 => self.each(maths::exp2),
            21 => self.each(maths::log2),
            22 => self.each(|x| x.abs().sqrt()),
            23 => self.each(maths::arcsine),
            24 => self.each(|x| -1.0 / x),
            26 => self.each(|x| -maths::sine(x)),
            28 => self.each(|x| maths::exp2(-x)),
            _ => {}
        }
    }

    fn random(&mut self) -> u32 {
        // The hardware's own numbers are not documented.
        let state = &mut self.cpu.vc[control::RANDOM];
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *state ^ *state >> 16
    }

    fn convert(&mut self, which: u32) {
        let s = self.s();
        let shorts = |i: usize| s[i / 2] >> (16 * (i % 2)) & 0xFFFF;
        let twice = if self.size == 0 { 1 } else { 3 };
        let half = self.size / 2;
        match which {
            0 => self.cpu.vc[control::RANDOM] = s[0],
            1 => {
                let value = std::array::from_fn(|_| self.random());
                self.write(value);
            }
            2 => {
                let value = std::array::from_fn(|_| self.random() >> 9 | 0x3F80_0000);
                self.write(value);
            }
            3 => {
                let value = std::array::from_fn(|_| self.random() >> 9 | 0x4000_0000);
                self.write(value);
            }
            0x12 => {
                let s = s.map(narrow);
                self.write_as([s[0] | s[1] << 16, s[2] | s[3] << 16, 0, 0], half);
            }
            0x13 => self.write_as(std::array::from_fn(|i| widen(shorts(i))), twice),
            0x16 => self.each_bits(|bits| {
                if bits & 0x7F80_0000 == 0 {
                    bits
                } else {
                    bits & 0x007F_FFFF | 0x3F80_0000
                }
            }),
            0x17 => self.each_bits(|bits| match bits >> 23 & 0xFF {
                0 => 0xFF80_0000,
                exponent => register(exponent as f32 - 127.0),
            }),
            0x18 => {
                let bytes = s[0].to_le_bytes();
                self.write_as(bytes.map(|byte| (u32::from(byte) * 0x0101_0101) >> 1), 3);
            }
            0x19 => {
                let bytes = s[0].to_le_bytes();
                self.write_as(bytes.map(|byte| u32::from(byte) << 24), 3);
            }
            0x1A => self.write_as(std::array::from_fn(|i| shorts(i) << 15), twice),
            0x1B => self.write_as(std::array::from_fn(|i| shorts(i) << 16), twice),
            0x1C | 0x1D => {
                let bytes = s.map(|value| {
                    if which == 0x1C {
                        ((value as i32).max(0) >> 23) as u8
                    } else {
                        (value >> 24) as u8
                    }
                });
                self.write_as([u32::from_le_bytes(bytes), 0, 0, 0], 0);
            }
            0x1E | 0x1F => {
                let s = s.map(|value| {
                    if which == 0x1E {
                        ((value as i32).max(0) >> 15) as u32
                    } else {
                        value >> 16
                    }
                });
                self.write_as([s[0] | s[1] << 16, s[2] | s[3] << 16, 0, 0], half);
            }
            _ => {}
        }
    }

    fn arrange(&mut self, which: u32) {
        let s = self.s();
        let [x, y, z, w] = s;
        let [a, b, c, d] = s.map(f32::from_bits);
        match which {
            0 => self.write([least(x, y), most(x, y), least(z, w), most(z, w)]),
            1 => self.write([least(x, w), least(y, z), most(y, z), most(x, w)]),
            2 => self.write_numbers([a + b, a - b, c + d, c - d]),
            3 => self.write_numbers([a + c, b + d, a - c, b - d]),
            4 => self.write_numbers([1.0 - a, 1.0 - b, 1.0 - c, 1.0 - d]),
            5 => {
                let part = |value: f32| saturate(register(value), 0.0);
                let size = if self.size == 0 { 1 } else { 3 };
                self.write_as([part(1.0 - a), part(a), part(1.0 - b), part(b)], size);
            }
            6 | 7 => {
                let values = [a, b, c, d];
                let mut sum = values[0];
                for value in &values[1..=self.size] {
                    sum += value;
                }
                if which == 7 {
                    sum *= [1.0, 0.5, 1.0 / 3.0, 0.25][self.size];
                }
                self.write_as([register(sum), 0, 0, 0], 0);
            }
            8 => self.write([most(x, y), least(x, y), most(z, w), least(z, w)]),
            9 => self.write([most(x, w), most(y, z), least(y, z), least(x, w)]),
            10 => self.each_bits(|bits| match bits & 0x7FFF_FFFF {
                0 => 0,
                _ => bits & 1 << 31 | 0x3F80_0000,
            }),
            16 => {
                let value = self.cpu.vc[self.opcode as usize >> 8 & 15];
                self.write_as([value, 0, 0, 0], 0);
            }
            17 => self.cpu.vc[self.opcode as usize & 15] = self.s_as(0)[0],
            0x19..=0x1B => {
                let colors = s.map(|color| {
                    let [red, green, blue, alpha] = color.to_le_bytes().map(u32::from);
                    match which {
                        0x19 => red >> 4 | green >> 4 << 4 | blue >> 4 << 8 | alpha >> 4 << 12,
                        0x1A => red >> 3 | green >> 3 << 5 | blue >> 3 << 10 | alpha >> 7 << 15,
                        _ => red >> 3 | green >> 2 << 5 | blue >> 3 << 11,
                    }
                });
                let packed = [
                    colors[0] | colors[1] << 16,
                    colors[2] | colors[3] << 16,
                    0,
                    0,
                ];
                self.write_as(packed, 1);
            }
            _ => {}
        }
    }

    fn matrix(&self, at: u32) -> usize {
        self.opcode as usize >> at & 127
    }

    /// 0x3C.
    fn matrices(&mut self) {
        let size = self.size;
        let [d, s, t] = [0, 8, 16].map(|at| self.matrix(at));
        let v = &self.cpu.v;
        let row = |i: usize| load_numbers(v, line(s, i), size);
        match self.opcode >> 23 & 7 {
            0 => {
                let rows: [_; 4] = std::array::from_fn(row);
                let columns: [_; 4] = std::array::from_fn(|i| load_numbers(v, line(t, i), size));
                for (i, column) in columns.iter().enumerate().take(size + 1) {
                    let value = std::array::from_fn(|j| register(dot(&rows[j], column, size)));
                    store(&mut self.cpu.v, line(d, i), size, &value);
                }
            }
            order @ 1..=3 => {
                let order = order as usize;
                let mut t = load_numbers(v, t, order);
                if size < order {
                    t[order] = 1.0;
                }
                let value = std::array::from_fn(|i| {
                    register(dot(&load_numbers(v, line(s, i), order), &t, order))
                });
                self.write_as(value, order);
            }
            4 => {
                let factor = f32::from_bits(load(v, t, 0)[0]);
                let columns: [_; 4] = std::array::from_fn(row);
                for (i, column) in columns.iter().enumerate().take(size + 1) {
                    let value = column.map(|value| register(value * factor));
                    store(&mut self.cpu.v, line(d, i), size, &value);
                }
            }
            5 => {
                let [a, b, c, e] = self.s().map(f32::from_bits);
                let [x, y, z, w] = self.t().map(f32::from_bits);
                self.write_numbers(if size == 2 {
                    [b * z - c * y, c * x - a * z, a * y - b * x, 0.0]
                } else {
                    [
                        a * w + b * z - c * y + e * x,
                        -a * z + b * w + c * x + e * y,
                        a * y - b * x + c * w + e * z,
                        -a * x - b * y - c * z + e * w,
                    ]
                });
            }
            7 if self.opcode >> 21 & 3 == 1 => {
                let angle = f32::from_bits(load(v, s, 0)[0]);
                let how = self.opcode >> 16 & 31;
                let (at_cosine, at_sine) = ((how & 3) as usize, (how >> 2 & 3) as usize);
                let mut sine = register(maths::sine(angle));
                if how & 16 != 0 {
                    sine ^= 1 << 31;
                }
                let mut value = [if at_cosine == at_sine { sine } else { 0 }; 4];
                value[at_sine] = sine;
                value[at_cosine] = register(maths::cosine(angle));
                self.write(value);
            }
            7 => {
                let which = self.opcode >> 16 & 15;
                let source: [_; 4] = std::array::from_fn(|i| load(v, line(s, i), size));
                for (i, column) in source.iter().enumerate().take(size + 1) {
                    let one = 1.0_f32.to_bits();
                    let value = match which {
                        0 => *column,
                        3 => std::array::from_fn(|j| if i == j { one } else { 0 }),
                        6 => [0; 4],
                        7 => [one; 4],
                        _ => return,
                    };
                    store(&mut self.cpu.v, line(d, i), size, &value);
                }
            }
            _ => {}
        }
    }

    fn run(&mut self) {
        let which = self.opcode >> 23 & 7;
        match (self.opcode >> 26, which) {
            (0x18, 0) => self.each_two(|a, b| a + b),
            (0x18, 1) => self.each_two(|a, b| a - b),
            (0x18, 2) => {
                // vsbn: another exponent.
                let (s, t) = (self.s(), self.t());
                self.write(std::array::from_fn(|i| {
                    let exponent = (t[i] as i32).clamp(-126, 127) + 127;
                    if s[i] & 0x7FFF_FFFF == 0 {
                        s[i]
                    } else {
                        s[i] & 0x807F_FFFF | (exponent as u32) << 23
                    }
                }));
            }
            (0x18, 7) => self.each_two(|a, b| a / b),
            (0x19, 0) => self.each_two(|a, b| a * b),
            (0x19, 1 | 4) => {
                let mut s = self.s().map(f32::from_bits);
                let t = self.t().map(f32::from_bits);
                if which == 4 {
                    s[self.size] = 1.0;
                }
                let sum = register(dot(&s, &t, self.size));
                self.write_as([sum, 0, 0, 0], 0);
            }
            (0x19, 2) => {
                let factor = f32::from_bits(self.t_as(0)[0]);
                self.each(|value| value * factor);
            }
            (0x19, 5) => {
                let s = self.s().map(f32::from_bits);
                let t = self.t().map(f32::from_bits);
                self.write_numbers([s[1] * t[2], s[2] * t[0], s[0] * t[1], 0.0]);
            }
            (0x19, 6) => {
                let s = self.s().map(f32::from_bits);
                let t = self.t().map(f32::from_bits);
                self.write_as([register(s[0] * t[1] - s[1] * t[0]), 0, 0, 0], 0);
            }
            (0x1B, 0) => self.compare(),
            (0x1B, 2 | 3) => {
                let (s, t) = (self.s(), self.t());
                let choose = if which == 2 { least } else { most };
                self.write(std::array::from_fn(|i| choose(s[i], t[i])));
            }
            (0x1B, 5) => self.each_two(|a, b| f32::from(i8::from(a > b) - i8::from(a < b))),
            (0x1B, 6) => self.each_two(|a, b| f32::from(u8::from(a >= b))),
            (0x1B, 7) => self.each_two(|a, b| f32::from(u8::from(a < b))),
            (0x34, _) => self.one_source(),
            (0x3C, _) => self.matrices(),
            _ => {}
        }
    }
}

/// Runs an instruction of the vector unit that needs nothing of main memory.
#[inline(never)]
pub fn run(cpu: &mut Cpu, opcode: u32) {
    let first = opcode >> 26;
    if first == 0x37 {
        match opcode >> 24 & 3 {
            3 => {
                // An integer, or half precision.
                let value = if opcode >> 23 & 1 == 0 {
                    f32::from(opcode as i16).to_bits()
                } else {
                    widen(opcode & 0xFFFF)
                };
                let place = LANES[0][opcode as usize >> 16 & 127][0];
                cpu.v[usize::from(place) & 127] = value;
            }
            which => {
                cpu.vc[which as usize] = opcode & 0xF_FFFF;
                return;
            }
        }
    } else if first == 0x12 {
        // Control registers, from and to those of the processor.
        let (register, which) = (opcode as usize >> 16 & 31, opcode as usize & 15);
        if opcode >> 21 & 31 == 7 {
            cpu.vc[which] = cpu.r[register];
        } else if register != 0 {
            cpu.r[register] = cpu.vc[which];
        }
        return;
    } else {
        let size = (opcode >> 7 & 1 | opcode >> 14 & 2) as usize;
        Unit { cpu, opcode, size }.run();
    }
    cpu.vc[..3].copy_from_slice(&control::NO_PREFIXES);
}

/// Where the parts of `lvl.q`, `lvr.q`, `svl.q` and `svr.q` go: pairs of an element, and the
/// address of its word. `is_right` starts at the address and goes up, the others go down.
pub fn partial(address: u32, is_right: bool) -> impl Iterator<Item = (usize, u32)> {
    let offset = (address >> 2 & 3) as usize;
    let start = address & !15;
    let words = if is_right { offset..4 } else { 0..offset + 1 };
    words.map(move |word| {
        let element = if is_right {
            word - offset
        } else {
            word + 3 - offset
        };
        (element, start + 4 * word as u32)
    })
}
