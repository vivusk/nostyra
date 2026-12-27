//! Translated code against the interpreter, with the values that processors treat in their
//! own ways: the edges of ranges, infinity, numbers that are none.
//!
//! Without AVX and the like there is no translated code. Apple's Rosetta hides them, unless
//! `ROSETTA_ADVERTISE_AVX=1` is set.
#![cfg(any(
    target_arch = "x86_64",
    target_arch = "wasm32",
    all(target_arch = "aarch64", unix)
))]

use nostyra_gamecube_libretro::console::Console;

mod common;
use common::{translator, NOTHING_COMPARED};

const PROGRAM: u32 = 0x8000_4000;
const DATA: u32 = 0x8010_0000;

/// The same program in a console without and one with translated code.
struct Both {
    consoles: [Console; 2],
    /// A number made from all results so far.
    print: u64,
}

impl Both {
    fn new(program: &[u32]) -> Self {
        let mut both = [Console::new(), Console::new()];
        for console in &mut both {
            // Address translation and the floating-point unit are on.
            console.cpu.msr = 0x2032;
            for (i, code) in program.iter().enumerate() {
                console.write32(PROGRAM + 4 * i as u32, *code);
            }
            // The end is a branch to itself.
            console.write32(PROGRAM + 4 * program.len() as u32, 0x4800_0000);
            console.longest_slice = program.len() as u64 + 8;
        }
        both[1].jit = translator();
        // Looking for loops that wait begins with the interpreter.
        both[1].rounds.off = true;
        if both[1].jit.is_none() {
            eprintln!("{NOTHING_COMPARED}");
        }
        Self {
            consoles: both,
            print: 0,
        }
    }

    /// Runs with registers that `prepare` sets and tells what differs.
    fn run(&mut self, prepare: impl Fn(&mut Console)) -> Option<String> {
        for console in &mut self.consoles {
            prepare(console);
            console.cpu.pc = PROGRAM;
            console.run_slice();
        }
        let [slow, fast] = &self.consoles;
        let (a, b) = (&slow.cpu, &fast.cpu);
        let end = |console: &Console| console.code_at(console.cpu.pc) == Some(0x4800_0000);
        assert!(end(slow), "stopped at {:08X}", a.pc);
        let state = |cpu: &nostyra_gamecube_libretro::cpu::Cpu| {
            (cpu.gpr, cpu.cr, cpu.xer(), cpu.pc, cpu.slice, cpu.fpscr)
        };
        if state(a) != state(b) {
            return Some(format!("{:X?}\n{:X?}", state(a), state(b)));
        }
        for i in 0..64 {
            let (a, b) = (a.ps[i / 2][i % 2], b.ps[i / 2][i % 2]);
            if !same(a, b) {
                let bits = (a.to_bits(), b.to_bits());
                return Some(format!("f{}.{}: {a:?} {b:?} {bits:X?}", i / 2, i % 2));
            }
        }
        let data = (DATA & 0x3FFF_FFFF) as usize..(DATA & 0x3FFF_FFFF) as usize + 0x400;
        let (a, b) = (&slow.ram[data.clone()], &fast.ram[data]);
        let words = b.as_chunks::<8>().0.iter().map(|b| u64::from_be_bytes(*b));
        for value in words.chain(fast.cpu.ps.iter().flatten().map(|n| n.to_bits())) {
            self.print = (self.print ^ value)
                .wrapping_mul(0x0100_0000_01B3)
                .rotate_left(23);
        }
        let at = a.iter().zip(b).position(|(a, b)| a != b)?;
        Some(format!("memory {at:X}: {:02X} {:02X}", a[at], b[at]))
    }
}

/// On ARM several values that are no numbers may come out in any order.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || cfg!(target_arch = "aarch64") && a.is_nan() && b.is_nan()
}

#[test]
fn integers() {
    const VALUES: [u32; 16] = [
        0,
        1,
        2,
        5,
        31,
        32,
        33,
        63,
        64,
        0x7FFF,
        0x8000,
        0x7FFF_FFFF,
        0x8000_0000,
        0x8000_0001,
        0xFFFF_8000,
        u32::MAX,
    ];
    // Registers 3 and 4, the result in 5 with condition field 0, which is kept in 6 up.
    let kinds = [
        8, 10, 11, 24, 26, 28, 40, 60, 75, 104, 124, 136, 138, 200, 202, 232, 234, 235, 266, 284,
        316, 412, 444, 459, 476, 491, 536, 792, 922, 954,
    ];
    for kind in kinds {
        let arithmetic = matches!(kind & 0x1FF, 8 | 10 | 11 | 40 | 75 | 104 | 136 | 138)
            || matches!(kind, 200 | 202 | 232 | 234 | 235 | 266 | 459 | 491);
        let three = if arithmetic {
            5 << 21 | 3 << 16 | 4 << 11
        } else {
            3 << 21 | 5 << 16 | 4 << 11
        };
        // The same with a register that is both, on either side.
        let over = |goal: u32| {
            if arithmetic {
                goal << 21 | 3 << 16 | 4 << 11
            } else {
                3 << 21 | goal << 16 | 4 << 11
            }
        };
        let mfcr = 7 << 21 | 19 << 1;
        let mut both = Both::new(&[
            31 << 26 | three | kind << 1 | 1,
            31 << 26 | mfcr,
            // Keeps a and b: r8 = r3, r9 = r4.
            0x7C68_1B78,
            0x7C89_2378,
            31 << 26 | over(3) | kind << 1 | 1,
            0x7C6A_1B78,
            0x7D03_4378,
            31 << 26 | over(4) | kind << 1,
        ]);
        for a in VALUES {
            for b in VALUES {
                for carry in 0..2 {
                    let found = both.run(|console| {
                        console.cpu.gpr[3] = a;
                        console.cpu.gpr[4] = b;
                        console.cpu.ca = carry;
                        console.cpu.so = u8::from(a == b);
                    });
                    assert_eq!(found, None, "{kind} of {a:X} and {b:X}, carry {carry}");
                }
            }
        }
    }
}

/// `srawi`, `rlwinm`, `rlwimi` and comparisons with every shift and many masks.
#[test]
fn shifts_and_masks() {
    for by in 0..32 {
        let mut program = vec![31 << 26 | 3 << 21 | 5 << 16 | by << 11 | 824 << 1 | 1];
        program.push(31 << 26 | 6 << 21 | 1 << 16 | 339 << 1);
        for (i, (begin, end)) in [
            (0, 31),
            (0, 31 - by),
            (32 - by.max(1), 31),
            (24, 31),
            (16, 31),
            (5, 17),
            (20, 3),
            (31, 31),
            (0, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let how = by << 11 | begin << 6 | end << 1;
            program.push(21 << 26 | 3 << 21 | (7 + i as u32) << 16 | how | 1);
            program.push(20 << 26 | 3 << 21 | (17 + i as u32) << 16 | how);
        }
        let mut both = Both::new(&program);
        for value in [0, 1, 0x8000_0000, 0xFFFF_FFFF, 0x9234_5678, 0x7000_0001] {
            let found = both.run(|console| {
                console.cpu.gpr[3] = value;
                console.cpu.ca = 1;
                for i in 17..27 {
                    console.cpu.gpr[i] = 0xA5A5_5A5A;
                }
            });
            assert_eq!(found, None, "{value:X} by {by}");
        }
    }
}

const NUMBERS: [u64; 26] = [
    0,
    1 << 63,
    0x3FF0_0000_0000_0000, // 1
    0xBFF0_0000_0000_0000, // -1
    0x3FF8_0000_0000_0000, // 1.5
    0xC004_0000_0000_0000, // -2.5
    0x4059_0666_6666_6666, // 100.1, which no single is
    0x7FF0_0000_0000_0000, // infinity
    0xFFF0_0000_0000_0000,
    0x7FF8_0000_0000_0000, // no numbers: this machine's own, another, one that signals
    0xFFF8_0000_0000_0000,
    0x7FFC_1234_6000_0000,
    0x7FF0_0000_2000_0000,
    0x41DF_FFFF_FFC0_0000, // the largest integer, and a little more
    0x41E0_0000_0000_0000,
    0xC1E0_0000_0000_0000, // the smallest, and a little less
    0xC1E0_0000_0020_0000,
    0x40EF_FFE0_0000_0000, // 65535
    0x406F_F000_0000_0000, // 255.5
    0xC060_1000_0000_0000, // -128.5
    0x47EF_FFFF_E000_0000, // the largest single
    0x47EF_FFFF_F000_0000, // half a step over it
    0x3810_0000_0000_0000, // the smallest normal single
    0x380F_FFFF_FFFF_FFFF, // a little below
    0x36A0_0000_0000_0000, // the smallest single of all
    0x0000_0000_0000_0001, // the smallest double
];

#[test]
fn calculations() {
    let numbers = |d: u32| d << 21 | 1 << 16 | 2 << 11 | 3 << 6;
    let mut program = Vec::new();
    for (i, kind) in [18, 20, 21, 25, 28, 29, 30, 31].into_iter().enumerate() {
        program.push(63 << 26 | numbers(4 + i as u32) | kind << 1);
        program.push(59 << 26 | numbers(12 + i as u32) | kind << 1);
        program.push(4 << 26 | numbers(20 + i as u32) | kind << 1);
    }
    let mut second = Vec::new();
    for (i, kind) in [10, 11, 12, 13, 14, 15, 23, 24, 26].into_iter().enumerate() {
        second.push(4 << 26 | numbers(4 + i as u32) | kind << 1);
    }
    for (i, kind) in [40, 136, 264, 528, 560, 592, 624].into_iter().enumerate() {
        second.push(4 << 26 | (13 + i as u32) << 21 | 1 << 16 | 2 << 11 | kind << 1);
    }
    second.extend([23, 26].map(|kind| 63 << 26 | numbers(kind - 3) | kind << 1));
    second.push(59 << 26 | numbers(24) | 24 << 1);
    // Over an operand.
    second.push(4 << 26 | numbers(1) | 21 << 1);
    second.push(63 << 26 | numbers(3) | 29 << 1);
    let mut programs = [Both::new(&program), Both::new(&second)];
    for a in NUMBERS {
        for b in NUMBERS {
            for (i, c) in NUMBERS.into_iter().enumerate() {
                let other = NUMBERS[(i * 7 + 3) % NUMBERS.len()];
                for both in &mut programs {
                    let found = both.run(|console| {
                        let ps = &mut console.cpu.ps;
                        ps[1] = [a, c].map(f64::from_bits);
                        ps[2] = [b, other].map(f64::from_bits);
                        ps[3] = [c, a].map(f64::from_bits);
                    });
                    assert_eq!(found, None, "{a:X} {b:X} {c:X}, second of b {other:X}");
                }
            }
        }
    }
    // The same on every machine, so that saved states go on alike.
    let prints = programs.map(|both| both.print);
    assert_eq!(
        prints,
        [0x2DD9_3FA5_FBE7_B94E, 0x371A_0540_840C_42B8],
        "{prints:X?}"
    );
}

/// One rounding: sums in which nearly everything of the product goes away show the rest.
#[test]
fn fused_calculations() {
    let numbers = |d: u32| d << 21 | 1 << 16 | 2 << 11 | 3 << 6;
    let mut program = Vec::new();
    for (i, kind) in [28, 29, 30, 31].into_iter().enumerate() {
        program.push(63 << 26 | numbers(4 + i as u32) | kind << 1);
        program.push(59 << 26 | numbers(8 + i as u32) | kind << 1);
        program.push(4 << 26 | numbers(12 + i as u32) | kind << 1);
    }
    let mut both = Both::new(&program);
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        // From about a millionth to a million, with either sign.
        let exponent = 1003 + (state >> 52) % 41;
        f64::from_bits(state & 0x800F_FFFF_FFFF_FFFF | exponent << 52)
    };
    for i in 0..20_000u64 {
        let (a, c, other) = (random(), random(), random());
        let near = f64::from_bits((a * c).to_bits() + i % 5);
        let b = [near, -near, other, near * 1e-290][i as usize % 4];
        let found = both.run(|console| {
            console.cpu.ps[1] = [a, c];
            console.cpu.ps[2] = [b, -b];
            console.cpu.ps[3] = [c, a];
        });
        assert_eq!(found, None, "{a:?} {b:?} {c:?}");
    }
}

/// Comparisons, conversions and stores.
#[test]
fn single_numbers() {
    let mut program = vec![
        0xFC01_1000, // fcmpu cr0, f1, f2
        0xFC81_1040, // fcmpo cr1, f1, f2
        0x1101_1080, // ps_cmpu1 cr2, f1, f2
        0xFC60_0818, // frsp f3, f1
        0xFC80_081C, // fctiw f4, f1
        0xFCA0_081E, // fctiwz f5, f1
        0xFCC0_0850, // fneg f6, f1
        0xD023_0000, // stfs f1, 0(r3)
        0xD823_0008, // stfd f1, 8(r3)
        0xD043_0010, // stfs f2, 16(r3)
    ];
    for format in 0..8 {
        for one in 0..2 {
            let at = 32 + format * 16 + one * 8;
            program.push(60 << 26 | 1 << 21 | 3 << 16 | one << 15 | format << 12 | at);
            let d = 8 + format * 2 + one;
            program.push(56 << 26 | d << 21 | 3 << 16 | one << 15 | format << 12 | at);
        }
    }
    let mut prints = Vec::new();
    for scale in [0u32, 1, 7, 31, 32, 60, 63] {
        let mut both = Both::new(&program);
        for a in NUMBERS {
            for b in NUMBERS {
                let found = both.run(|console| {
                    let cpu = &mut console.cpu;
                    cpu.gpr[3] = DATA;
                    cpu.ps[1] = [a, b].map(f64::from_bits);
                    cpu.ps[2] = [b, a].map(f64::from_bits);
                    for (kind, format) in cpu.gqr.iter_mut().enumerate() {
                        let half = scale << 8 | kind as u32;
                        *format = half << 16 | half;
                    }
                });
                assert_eq!(found, None, "{a:X} {b:X}, scale {scale}");
            }
        }
        prints.push(both.print);
    }
    let everywhere = [
        0xB165_8898_6148_AD41,
        0x096D_2B0C_3B00_5D7F,
        0xAD09_08CC_69DB_03CD,
        0x7CEF_ACEB_8933_9CBC,
        0x9595_D15E_E943_DAD0,
        0x9905_E102_66EB_2177,
        0xA4EE_D809_AEF6_58EF,
    ];
    assert_eq!(prints, everywhere, "{prints:X?}");
}
