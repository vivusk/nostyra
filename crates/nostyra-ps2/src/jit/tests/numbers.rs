//! Numbers for which a result lies right beside another one, where rounding twice or to
//! the wrong side shows: every calculation, by both processors.

use super::processor::{console, run, Random};
use super::unit::{unit, IDLE, NOP};
use crate::console::Way;
use crate::jit::units::Units;

fn number(random: &mut Random, exponent: u32) -> f32 {
    let any = random.next() as u32;
    // Few digits make results that are exact, or nearly.
    let digits = match random.below(4) {
        0 => any & 0x7F_FFFF,
        1 => any & 0x7F_F000,
        2 => (any & 0xF) | 0x7F_FFF0,
        _ => any & 0xF,
    };
    f32::from_bits(any & 1 << 31 | exponent << 23 | digits)
}

fn beside(random: &mut Random, value: f32) -> f32 {
    let step = random.below(5).wrapping_sub(2);
    f32::from_bits(value.to_bits().wrapping_add(step))
}

/// Two operands and what is added to their product.
fn operands(random: &mut Random) -> [f32; 3] {
    let near = |random: &mut Random| 127 - 30 + random.below(60);
    let any = |random: &mut Random| 1 + random.below(254);
    let (e, f) = (near(random), near(random));
    let (a, b) = (number(random, e), number(random, f));
    let (a, b) = match random.below(7) {
        // A quotient beside a number, and a root.
        0 => (beside(random, a * b), b),
        1 => (beside(random, a * a), beside(random, a * a)),
        // A sum where one is only just too small, or cancels the other.
        2 => {
            let below = e.saturating_sub(20 + random.below(12)).max(1);
            (a, number(random, below))
        }
        3 => (a, -beside(random, a)),
        // Results that are too large or too small, or only just not.
        4 => {
            let sum = [127, 128, 126, 381, 382, 380][random.below(6) as usize];
            let e = (sum / 2 + random.below(80)).clamp(1, 254);
            let f = (sum - e.min(sum - 1)).clamp(1, 254);
            (number(random, e), number(random, f))
        }
        5 => {
            let (e, f) = (any(random), any(random));
            (number(random, e), number(random, f))
        }
        _ => (a, b),
    };
    let c = match random.below(4) {
        0 => -beside(random, a * b),
        1 => {
            let far = (a * b).to_bits() >> 23 & 0xFF;
            let far = far + 14 + random.below(24);
            number(random, far.clamp(1, 254))
        }
        2 => {
            let low = 1 + random.below(30);
            number(random, low)
        }
        _ => number(random, e),
    };
    [a, b, c]
}

#[test]
fn the_units_round_the_same() {
    super::try_parts(6000, |numbers| {
        let mut units = Units::new().expect("memory for code");
        let xyzw = 15 << 21;
        let (s, t) = (1 << 11, 2 << 16);
        let to = |d: u32| d << 6;
        let special = |n: u32| 60 | n & 3 | ((n - 64) >> 2) << 6;
        let mut pairs = vec![[IDLE, xyzw | s | t | to(3) | 40]];
        // sub, mul; the products that are added need `acc` before each.
        pairs.extend([44, 42].map(|n| [IDLE, xyzw | s | t | to(n - 38) | n]));
        pairs.extend([41, 45].map(|n| [IDLE, xyzw | s | t | to(n - 33) | n]));
        // mulx to mulw, maddx and msubw.
        pairs.extend([24, 25, 26, 27].map(|n| [IDLE, xyzw | s | t | to(n - 11) | n]));
        pairs.extend([(8, 17), (15, 18)].map(|(n, d)| [IDLE, xyzw | s | t | to(d) | n]));
        // madda, and an outer product.
        pairs.push([IDLE, xyzw | s | t | special(105)]);
        pairs.push([IDLE, 14 << 21 | s | t | to(19) | 46]);
        // div, sqrt and rsqrt of each part; Q is waited for and taken by addq.
        for part in 0..4u32 {
            for (i, kind) in [184, 185, 186].into_iter().enumerate() {
                let fields = part << 23 | part << 21;
                let code = 0x40 << 25 | fields | t | s | special(kind);
                let d = 20 + part * 3 + i as u32;
                pairs.push([code, NOP]);
                pairs.push([0x40 << 25 | special(187), NOP]);
                pairs.push([IDLE, xyzw | to(d.min(31)) | 32]);
            }
        }
        for &seed in numbers {
            let mut random = Random(seed);
            let all: [[f32; 3]; 4] = std::array::from_fn(|_| operands(&mut random));
            let new = || {
                let mut vu = unit(&mut Random(seed), &pairs, 4 << 10);
                for (i, [a, b, c]) in all.iter().enumerate() {
                    vu.reg.vf[1][i] = a.to_bits();
                    vu.reg.vf[2][i] = b.to_bits();
                    vu.reg.acc[i] = c.to_bits();
                }
                vu
            };
            let (mut a, mut b) = (new(), new());
            a.run(0, &mut |_, _| ());
            units.contents[0] = None;
            units.run(0, &mut b, 0, &mut |_, _| ());
            if a.reg != b.reg {
                let differ: Vec<String> = (0..32)
                    .filter(|&i| a.reg.vf[i] != b.reg.vf[i])
                    .map(|i| format!("vf{i} {:08X?} {:08X?}", a.reg.vf[i], b.reg.vf[i]))
                    .collect();
                let bits = all.map(|part| part.map(f32::to_bits));
                return Some(format!("{bits:08X?}\n{}", differ.join("\n")));
            }
        }
        None
    });
}

#[test]
fn the_main_processor_rounds_the_same() {
    super::try_parts(2000, |numbers| {
        numbers.iter().find_map(|&seed| {
            let mut random = Random(seed);
            let sets: [[f32; 3]; 4] = std::array::from_fn(|_| operands(&mut random));
            let mut program = Vec::new();
            for set in 0..4u32 {
                let (s, t) = (set * 3, set * 3 + 1);
                let code = |d: u32, n: u32| 17 << 26 | 16 << 21 | t << 16 | s << 11 | d << 6 | n;
                // adda, so that `acc` is c; madd and msub; the simple ones and the roots.
                program.push(17 << 26 | 16 << 21 | 31 << 16 | (set * 3 + 2) << 11 | 24);
                for (i, n) in [28, 29, 0, 1, 2].into_iter().enumerate() {
                    program.push(code(12 + set * 4 + i as u32 % 4, n));
                    // What was calculated goes to a register for integers.
                    let from = 12 + set * 4 + i as u32 % 4;
                    program.push(17 << 26 | (1 + i as u32 + set * 6) << 16 | from << 11);
                }
                for n in [3, 4, 22] {
                    program.push(code(12 + set * 4 + n % 3, n));
                }
            }
            let mut both = [Way::Interpreter, Way::Translated].map(|way| {
                let mut console = console(&mut Random(seed), &program);
                for (i, value) in sets.iter().flatten().enumerate() {
                    console.cpu.fpr[i] = value.to_bits();
                }
                console.cpu.fpr[31] = 0;
                run(&mut console, Some(way), program.len() as i32 * 40);
                console.cpu
            });
            let bits = sets.map(|set| set.map(f32::to_bits));
            let [a, b] = &mut both;
            (a != b).then(|| {
                format!(
                    "{bits:08X?}\n{:08X?}\n{:08X?}\n{:X?}\n{:X?}",
                    a.fpr, b.fpr, a.gpr, b.gpr
                )
            })
        })
    });
}
