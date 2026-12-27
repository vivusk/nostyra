//! Multimedia instructions that multiply and divide, with both multiply units.

use super::cpu::Quad;
use super::interp::divided;
use super::op::Op;
use crate::console::Console;

const fn wide(value: u32) -> u64 {
    value as i32 as i64 as u64
}

impl Console {
    /// `madd`, `maddu` and the same for the second unit.
    pub(super) fn multiply_add(&mut self, op: Op) {
        let cpu = &mut self.cpu;
        let unit = usize::from(op.function() >= 32);
        let (s, t) = (cpu.r32(op.rs()), cpu.r32(op.rt()));
        let product = if op.function() & 1 == 0 {
            (i64::from(s as i32) * i64::from(t as i32)) as u64
        } else {
            u64::from(s) * u64::from(t)
        };
        let before = cpu.hi.0[unit] << 32 | cpu.lo.0[unit] & 0xFFFF_FFFF;
        let sum = before.wrapping_add(product);
        cpu.lo.0[unit] = wide(sum as u32);
        cpu.hi.0[unit] = wide((sum >> 32) as u32);
        cpu.set(op.rd(), wide(sum as u32));
    }

    /// Those that use whole registers.
    pub(super) fn multiply_wide(&mut self, op: Op, s: Quad, t: Quad) {
        let signed = op.function() == 9;
        match op.sa() {
            0 | 4 | 12 => self.multiply_words(op, s, t, signed),
            13 => {
                let (s, t) = (s.words(), t.words());
                for unit in 0..2 {
                    let (a, b) = (s[unit * 2], t[unit * 2]);
                    let (low, high) = if signed {
                        divided(a, b)
                    } else {
                        a.checked_div(b).map_or((u32::MAX, a), |q| (q, a % b))
                    };
                    self.cpu.lo.0[unit] = wide(low);
                    self.cpu.hi.0[unit] = wide(high);
                }
            }
            29 => {
                let by = t.halves()[0] as i16 as i32 as u32;
                let both = s.words().map(|a| divided(a, by));
                self.cpu.lo = Quad::from_words(both.map(|(low, _)| low));
                self.cpu.hi = Quad::from_words(both.map(|(_, high)| high as i16 as i32 as u32));
            }
            _ => self.multiply_halves(op, s, t),
        }
    }

    fn multiply_words(&mut self, op: Op, s: Quad, t: Quad, signed: bool) {
        let cpu = &mut self.cpu;
        let (s, t) = (s.words(), t.words());
        let mut result = [0; 2];
        for (unit, result) in result.iter_mut().enumerate() {
            let (a, b) = (s[unit * 2], t[unit * 2]);
            let product = if signed {
                (i64::from(a as i32) * i64::from(b as i32)) as u64
            } else {
                u64::from(a) * u64::from(b)
            };
            let before = cpu.hi.0[unit] << 32 | cpu.lo.0[unit] & 0xFFFF_FFFF;
            let value = match op.sa() {
                0 => before.wrapping_add(product),
                4 => before.wrapping_sub(product),
                _ => product,
            };
            cpu.lo.0[unit] = wide(value as u32);
            cpu.hi.0[unit] = wide((value >> 32) as u32);
            *result = value;
        }
        cpu.set_quad(op.rd(), Quad(result));
    }

    /// Eight products of 16 bits. The low register holds number 0, 1, 4 and 5, the high
    /// one 2, 3, 6 and 7.
    fn multiply_halves(&mut self, op: Op, s: Quad, t: Quad) {
        let cpu = &mut self.cpu;
        let (s, t) = (s.halves(), t.halves());
        let p: [u32; 8] =
            std::array::from_fn(|i| (i32::from(s[i] as i16) * i32::from(t[i] as i16)) as u32);
        let (mut low, mut high) = (cpu.lo.words(), cpu.hi.words());
        for half in 0..2 {
            let (at, to) = (half * 4, half * 2);
            match op.sa() {
                16 | 20 | 28 => {
                    let onto = |old: u32, product: u32| match op.sa() {
                        16 => old.wrapping_add(product),
                        20 => old.wrapping_sub(product),
                        _ => product,
                    };
                    low[to] = onto(low[to], p[at]);
                    low[to + 1] = onto(low[to + 1], p[at + 1]);
                    high[to] = onto(high[to], p[at + 2]);
                    high[to + 1] = onto(high[to + 1], p[at + 3]);
                }
                // The odd words of both registers are not defined after these two.
                17 => {
                    low[to] = p[at + 1].wrapping_add(p[at]);
                    high[to] = p[at + 3].wrapping_add(p[at + 2]);
                }
                _ => {
                    low[to] = p[at + 1].wrapping_sub(p[at]);
                    high[to] = p[at + 3].wrapping_sub(p[at + 2]);
                }
            }
        }
        cpu.lo = Quad::from_words(low);
        cpu.hi = Quad::from_words(high);
        cpu.set_quad(
            op.rd(),
            Quad::from_words([low[0], high[0], low[2], high[2]]),
        );
    }
}
