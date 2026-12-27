//! The multimedia instructions, on registers of 128 bits.

use super::cpu::Quad;
use super::op::Op;
use crate::console::Console;

type Halves = [u16; 8];
type Bytes = [u8; 16];

fn words(a: Quad, b: Quad, f: impl Fn(u32, u32) -> u32) -> Quad {
    let (a, b) = (a.words(), b.words());
    Quad::from_words(std::array::from_fn(|i| f(a[i], b[i])))
}

fn halves(a: Quad, b: Quad, f: impl Fn(u16, u16) -> u16) -> Quad {
    let (a, b) = (a.halves(), b.halves());
    Quad::from_halves(std::array::from_fn(|i| f(a[i], b[i])))
}

fn bytes(a: Quad, b: Quad, f: impl Fn(u8, u8) -> u8) -> Quad {
    let (a, b) = (a.bytes(), b.bytes());
    Quad::from_bytes(std::array::from_fn(|i| f(a[i], b[i])))
}

/// All ones or all zeros.
macro_rules! mask {
    ($holds:expr, $type:ty) => {
        if $holds {
            <$type>::MAX
        } else {
            0
        }
    };
}

impl Console {
    pub(super) fn media(&mut self, op: Op) {
        let cpu = &mut self.cpu;
        let (rs, rt, rd, sa) = (op.rs(), op.rt(), op.rd(), op.sa());
        let (s, t) = (cpu.gpr[rs], cpu.gpr[rt]);
        let result = match op.function() {
            0 | 1 | 32 | 33 => return self.multiply_add(op),
            4 => {
                let count = |x: u32| (x ^ (x as i32 >> 31) as u32).leading_zeros() - 1;
                let [low, high, ..] = s.words();
                let both = u64::from(count(low)) | u64::from(count(high)) << 32;
                return cpu.set(rd, both);
            }
            8 => return self.media0(op, s, t),
            9 => return self.media2(op, s, t),
            16 => return cpu.set(rd, cpu.hi.0[1]),
            17 => return cpu.hi.0[1] = s.0[0],
            18 => return cpu.set(rd, cpu.lo.0[1]),
            19 => return cpu.lo.0[1] = s.0[0],
            24..=27 => return self.multiply_unit(op, 1),
            40 => return self.media1(op, s, t),
            41 => return self.media3(op, s, t),
            48 => return self.both_operands(op),
            49 => {
                let ([a, b, c, d], mut low, mut high) = (s.words(), cpu.lo.words(), cpu.hi.words());
                (low[0], high[0], low[2], high[2]) = (a, b, c, d);
                cpu.lo = Quad::from_words(low);
                return cpu.hi = Quad::from_words(high);
            }
            52 => halves(t, t, |x, _| x << (sa & 15)),
            54 => halves(t, t, |x, _| x >> (sa & 15)),
            55 => halves(t, t, |x, _| (x as i16 >> (sa & 15)) as u16),
            60 => words(t, t, |x, _| x << sa),
            62 => words(t, t, |x, _| x >> sa),
            63 => words(t, t, |x, _| (x as i32 >> sa) as u32),
            _ => return self.stray(op.0),
        };
        cpu.set_quad(rd, result);
    }

    fn media0(&mut self, op: Op, s: Quad, t: Quad) {
        let ([s0, s1, ..], [t0, t1, ..]) = (s.words(), t.words());
        let result = match op.sa() {
            0 => words(s, t, u32::wrapping_add),
            1 => words(s, t, u32::wrapping_sub),
            2 => words(s, t, |a, b| mask!(a as i32 > b as i32, u32)),
            3 => words(s, t, |a, b| (a as i32).max(b as i32) as u32),
            4 => halves(s, t, u16::wrapping_add),
            5 => halves(s, t, u16::wrapping_sub),
            6 => halves(s, t, |a, b| mask!(a as i16 > b as i16, u16)),
            7 => halves(s, t, |a, b| (a as i16).max(b as i16) as u16),
            8 => bytes(s, t, u8::wrapping_add),
            9 => bytes(s, t, u8::wrapping_sub),
            10 => bytes(s, t, |a, b| mask!(a as i8 > b as i8, u8)),
            16 => words(s, t, |a, b| (a as i32).saturating_add(b as i32) as u32),
            17 => words(s, t, |a, b| (a as i32).saturating_sub(b as i32) as u32),
            18 => Quad::from_words([t0, s0, t1, s1]),
            19 => {
                let (s, t) = (s.words(), t.words());
                Quad::from_words([t[0], t[2], s[0], s[2]])
            }
            20 => halves(s, t, |a, b| (a as i16).saturating_add(b as i16) as u16),
            21 => halves(s, t, |a, b| (a as i16).saturating_sub(b as i16) as u16),
            22 => between(s.halves(), t.halves(), 0),
            23 => {
                let both = [t.halves(), s.halves()].concat();
                Quad::from_halves(std::array::from_fn(|i| both[i * 2]))
            }
            24 => bytes(s, t, |a, b| (a as i8).saturating_add(b as i8) as u8),
            25 => bytes(s, t, |a, b| (a as i8).saturating_sub(b as i8) as u8),
            26 => between_bytes(s.bytes(), t.bytes(), 0),
            27 => {
                let both = [t.bytes(), s.bytes()].concat();
                Quad::from_bytes(std::array::from_fn(|i| both[i * 2]))
            }
            30 => words(t, t, |x, _| {
                (x & 0x1F) << 3 | (x & 0x3E0) << 6 | (x & 0x7C00) << 9 | (x & 0x8000) << 16
            }),
            31 => words(t, t, |x, _| {
                x >> 3 & 0x1F | x >> 6 & 0x3E0 | x >> 9 & 0x7C00 | x >> 16 & 0x8000
            }),
            _ => return self.stray(op.0),
        };
        self.cpu.set_quad(op.rd(), result);
    }

    fn media1(&mut self, op: Op, s: Quad, t: Quad) {
        let result = match op.sa() {
            1 => words(t, t, |x, _| (x as i32).saturating_abs() as u32),
            2 => words(s, t, |a, b| mask!(a == b, u32)),
            3 => words(s, t, |a, b| (a as i32).min(b as i32) as u32),
            4 => {
                let (s, t) = (s.halves(), t.halves());
                Quad::from_halves(std::array::from_fn(|i| {
                    if i < 4 {
                        s[i].wrapping_sub(t[i])
                    } else {
                        s[i].wrapping_add(t[i])
                    }
                }))
            }
            5 => halves(t, t, |x, _| (x as i16).saturating_abs() as u16),
            6 => halves(s, t, |a, b| mask!(a == b, u16)),
            7 => halves(s, t, |a, b| (a as i16).min(b as i16) as u16),
            10 => bytes(s, t, |a, b| mask!(a == b, u8)),
            16 => words(s, t, u32::saturating_add),
            17 => words(s, t, u32::saturating_sub),
            18 => {
                let (s, t) = (s.words(), t.words());
                Quad::from_words([t[2], s[2], t[3], s[3]])
            }
            20 => halves(s, t, u16::saturating_add),
            21 => halves(s, t, u16::saturating_sub),
            22 => between(s.halves(), t.halves(), 4),
            24 => bytes(s, t, u8::saturating_add),
            25 => bytes(s, t, u8::saturating_sub),
            26 => between_bytes(s.bytes(), t.bytes(), 8),
            27 => {
                let both = [t.bytes(), s.bytes()].concat();
                let by = self.cpu.sa as usize & 15;
                Quad::from_bytes(std::array::from_fn(|i| both[i + by]))
            }
            _ => return self.stray(op.0),
        };
        self.cpu.set_quad(op.rd(), result);
    }

    fn media2(&mut self, op: Op, s: Quad, t: Quad) {
        let result = match op.sa() {
            0 | 4 | 12 | 13 | 16 | 17 | 20 | 21 | 28 | 29 => return self.multiply_wide(op, s, t),
            2 | 3 => {
                let (s, t) = (s.words(), t.words());
                let shifted = |i: usize| {
                    let by = s[i] & 31;
                    let value = if op.sa() == 2 { t[i] << by } else { t[i] >> by };
                    value as i32 as u64
                };
                Quad([shifted(0), shifted(2)])
            }
            8 => self.cpu.hi,
            9 => self.cpu.lo,
            10 => {
                let (s, t) = (s.halves(), t.halves());
                Quad::from_halves(std::array::from_fn(|i| {
                    if i % 2 == 0 {
                        t[i / 2]
                    } else {
                        s[4 + i / 2]
                    }
                }))
            }
            14 => Quad([t.0[0], s.0[0]]),
            18 => Quad([s.0[0] & t.0[0], s.0[1] & t.0[1]]),
            19 => Quad([s.0[0] ^ t.0[0], s.0[1] ^ t.0[1]]),
            26 => {
                let h = t.halves();
                Quad::from_halves([h[2], h[1], h[0], h[3], h[6], h[5], h[4], h[7]])
            }
            27 => {
                let h = t.halves();
                Quad::from_halves([h[3], h[2], h[1], h[0], h[7], h[6], h[5], h[4]])
            }
            30 => {
                let w = t.words();
                Quad::from_words([w[2], w[1], w[0], w[3]])
            }
            31 => {
                let w = t.words();
                Quad::from_words([w[1], w[2], w[0], w[3]])
            }
            _ => return self.stray(op.0),
        };
        self.cpu.set_quad(op.rd(), result);
    }

    fn media3(&mut self, op: Op, s: Quad, t: Quad) {
        let result = match op.sa() {
            0 | 12 | 13 => return self.multiply_wide(op, s, t),
            3 => {
                let (s, t) = (s.words(), t.words());
                let shifted = |i: usize| (t[i] as i32 >> (s[i] & 31)) as u64;
                Quad([shifted(0), shifted(2)])
            }
            8 => return self.cpu.hi = s,
            9 => return self.cpu.lo = s,
            10 => {
                let (s, t) = (s.halves(), t.halves());
                Quad::from_halves(std::array::from_fn(|i| {
                    if i % 2 == 0 {
                        t[i]
                    } else {
                        s[i - 1]
                    }
                }))
            }
            14 => Quad([s.0[1], t.0[1]]),
            18 => Quad([s.0[0] | t.0[0], s.0[1] | t.0[1]]),
            19 => Quad([!(s.0[0] | t.0[0]), !(s.0[1] | t.0[1])]),
            26 => {
                let h = t.halves();
                Quad::from_halves([h[0], h[2], h[1], h[3], h[4], h[6], h[5], h[7]])
            }
            27 => {
                let h = t.halves();
                Quad::from_halves(std::array::from_fn(|i| h[i & 4]))
            }
            30 => {
                let w = t.words();
                Quad::from_words([w[0], w[2], w[1], w[3]])
            }
            _ => return self.stray(op.0),
        };
        self.cpu.set_quad(op.rd(), result);
    }

    /// `pmfhl`: both multiply units' results into one register.
    fn both_operands(&mut self, op: Op) {
        let (low, high) = (self.cpu.lo.words(), self.cpu.hi.words());
        let (l, h) = (self.cpu.lo.halves(), self.cpu.hi.halves());
        let result = match op.sa() {
            0 => Quad::from_words([low[0], high[0], low[2], high[2]]),
            1 => Quad::from_words([low[1], high[1], low[3], high[3]]),
            2 => {
                let held = |i: usize| {
                    let value = (u64::from(high[i]) << 32 | u64::from(low[i])) as i64;
                    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as u64
                };
                Quad([held(0), held(2)])
            }
            3 => Quad::from_halves([l[0], l[2], h[0], h[2], l[4], l[6], h[4], h[6]]),
            4 => {
                let held = |x: u32| (x as i32).clamp(-0x8000, 0x7FFF) as u16;
                Quad::from_halves(
                    [
                        low[0], low[1], high[0], high[1], low[2], low[3], high[2], high[3],
                    ]
                    .map(held),
                )
            }
            _ => return self.stray(op.0),
        };
        self.cpu.set_quad(op.rd(), result);
    }
}

/// The halves of two registers in turn, from `from` on.
fn between(s: Halves, t: Halves, from: usize) -> Quad {
    Quad::from_halves(std::array::from_fn(|i| {
        let list = if i % 2 == 0 { &t } else { &s };
        list[from + i / 2]
    }))
}

fn between_bytes(s: Bytes, t: Bytes, from: usize) -> Quad {
    Quad::from_bytes(std::array::from_fn(|i| {
        let list = if i % 2 == 0 { &t } else { &s };
        list[from + i / 2]
    }))
}
