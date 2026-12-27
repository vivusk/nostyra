//! Translated code against the interpreter, with programs made at random.
#![cfg(any(
    target_arch = "x86_64",
    target_arch = "wasm32",
    all(target_arch = "aarch64", unix)
))]

use nostyra_gamecube_libretro::console::Console;

mod common;
use common::{translator, translator_of, NOTHING_COMPARED};
use nostyra_gamecube_libretro::jit::Jit;
use nostyra_gamecube_libretro::model::Model;

const PROGRAM: u32 = 0x8000_4000;
const NOTHING: u32 = 0x6000_0000;
const DATA: u32 = 0x8010_0000;
/// The Wii's second memory begins here.
const MORE: u32 = 0x1000_0000;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    fn below(&mut self, end: u32) -> u32 {
        self.next() % end
    }

    fn pick(&mut self, list: &[u32]) -> u32 {
        list[self.below(list.len() as u32) as usize]
    }
}

/// Registers 3 to 6 hold addresses and 7 a small index; the others may change.
fn instruction(random: &mut Random) -> u32 {
    let d = 8 + random.below(24);
    let (a, b, c) = (3 + random.below(29), 3 + random.below(29), random.below(32));
    let record = random.below(4) / 3;
    let three = d << 21 | a << 16 | b << 11;
    let base = 3 + random.below(4);
    // No program loads pairs from hardware, where register 5 may lead.
    let pair_base = if base == 5 { 4 } else { base };
    let near = random.next() & 0x7F8;
    let other = d << 16 | a << 21 | b << 11;
    match random.below(16) {
        // Immediate arithmetic, logic and comparisons.
        0 => {
            random.pick(&[7, 8, 12, 13, 14, 15]) << 26 | d << 21 | a << 16 | random.next() & 0xFFFF
        }
        1 => (24 + random.below(6)) << 26 | a << 21 | d << 16 | random.next() & 0xFFFF,
        2 if random.below(8) == 0 => {
            // Many registers at once, and loads and stores that move the address on.
            match random.below(3) {
                0 => (46 + random.below(2)) << 26 | (20 + a % 12) << 21 | base << 16 | near,
                1 => {
                    let kind = random.pick(&[33, 35, 37, 39, 41, 43, 45, 49, 51, 53, 55]);
                    kind << 26 | d << 21 | base << 16 | near & 0x1F
                }
                _ => random.pick(&[57, 61]) << 26 | d << 21 | pair_base << 16 | near & 0x701F,
            }
        }
        2 => {
            (10 + random.below(2)) << 26 | random.below(8) << 23 | a << 16 | random.next() & 0xFFFF
        }
        // Rotates.
        3 | 4 => {
            let kind = random.pick(&[20, 21, 21, 23]);
            kind << 26 | other & !0xF800 | b << 11 | random.next() & 0x7FE | record
        }
        // Arithmetic with registers.
        5 | 6 => {
            let kind = random.pick(&[
                8, 10, 40, 104, 136, 138, 200, 202, 232, 234, 266, 235, 459, 491, 11, 75, 778, 522,
            ]);
            31 << 26 | three | kind << 1 | record
        }
        // Logic, shifts and extensions.
        7 | 8 => {
            let kind = random.pick(&[
                24, 536, 792, 824, 26, 28, 60, 124, 284, 316, 412, 444, 476, 922, 954,
            ]);
            31 << 26 | other | kind << 1 | record
        }
        // Conditions and special registers.
        9 => match random.below(6) {
            0 => 31 << 26 | random.below(8) << 23 | a << 16 | b << 11 | random.pick(&[0, 32]) << 1,
            1 => 31 << 26 | d << 21 | 19 << 1,
            2 => 31 << 26 | a << 21 | (random.next() & 0xFF) << 12 | 144 << 1,
            3 => 19 << 26 | random.below(8) << 23 | random.below(8) << 18,
            4 => 31 << 26 | d << 21 | random.pick(&[1, 8, 9]) << 16 | 339 << 1,
            _ => {
                let kind = random.pick(&[33, 129, 193, 225, 257, 289, 417, 449]);
                let bit = random.below(32);
                let other = random.pick(&[bit, bit, b]);
                19 << 26 | c << 21 | bit << 16 | other << 11 | kind << 1
            }
        },
        // Loads and stores.
        10 | 11 => {
            let kind = random.pick(&[32, 34, 36, 38, 40, 42, 44, 48, 50, 52, 54]);
            kind << 26 | d << 21 | base << 16 | near
        }
        12 => {
            let kind = random.pick(&[
                23, 87, 151, 215, 279, 343, 407, 534, 662, 790, 918, 535, 599, 663, 727, 983, 1014,
            ]);
            31 << 26 | d << 21 | base << 16 | 7 << 11 | kind << 1
        }
        // A skip forward over nothing: a branch out if taken. Some count as well.
        13 => 16 << 26 | random.pick(&[4, 12, 4, 12, 0, 2, 8, 10, 18]) << 21 | c << 16 | 0x100,
        // Floating point.
        14 => {
            let numbers = d << 21 | a << 16 | b << 11 | c << 6;
            match random.below(4) {
                0 => 59 << 26 | numbers | random.pick(&[18, 20, 21, 24, 25, 28, 29, 30, 31]) << 1,
                1 => {
                    63 << 26 | numbers | random.pick(&[18, 20, 21, 23, 25, 26, 28, 29, 30, 31]) << 1
                }
                2 => {
                    let kind = random.pick(&[12, 14, 15, 40, 72, 136, 264, 583]);
                    63 << 26 | d << 21 | b << 11 | kind << 1
                }
                _ => {
                    63 << 26
                        | random.below(8) << 23
                        | a << 16
                        | b << 11
                        | random.pick(&[0, 32]) << 1
                }
            }
        }
        // Paired singles.
        _ => {
            let numbers = d << 21 | a << 16 | b << 11 | c << 6;
            let format = random.below(8) << 12 | random.below(2) << 15;
            match random.below(4) {
                0 | 1 => {
                    let kind = random.pick(&[
                        10, 11, 12, 13, 14, 15, 18, 20, 21, 23, 24, 25, 26, 28, 29, 30, 31,
                    ]);
                    4 << 26 | numbers | kind << 1
                }
                2 => {
                    let kind = random.pick(&[40, 72, 136, 264, 528, 560, 592, 624]);
                    4 << 26 | d << 21 | a << 16 | b << 11 | kind << 1
                }
                _ => random.pick(&[56, 60]) << 26 | d << 21 | pair_base << 16 | format | near,
            }
        }
    }
}

/// A console with program `seed`, where the instructions in `without` do nothing.
fn console(model: Model, seed: u64, without: &[bool]) -> Console {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut console = Console::of(model);
    // On a Wii everything is in the second memory, or half of it.
    let [program, data] = match (model, random.0 & 0x300) {
        (Model::GameCube, _) => [PROGRAM, DATA],
        (Model::Wii, 0) => [PROGRAM, DATA | MORE],
        (Model::Wii, _) => [PROGRAM | MORE, DATA | MORE],
    };
    // Address translation and the floating-point unit are on.
    console.cpu.msr = 0x2032;
    let count = 20 + random.below(300);
    for i in 0..count {
        let mut code = instruction(&mut random);
        if without.get(i as usize).copied().unwrap_or(false) {
            code = NOTHING;
        }
        console.write32(program + 4 * i, code);
    }
    // Every way out ends in branches to themselves.
    for i in count..count + 200 {
        console.write32(program + 4 * i, 0x4800_0000);
    }
    for i in 0..0x1000 {
        // Small numbers of both kinds beside bits that mean nothing.
        let value = match random.below(3) {
            0 => (random.below(2000) as f32 / 16.0 - 60.0).to_bits(),
            1 => random.below(0x1_0000),
            _ => random.next(),
        };
        console.write32(data + 4 * i, value);
    }
    let cpu = &mut console.cpu;
    for register in cpu.gpr.iter_mut() {
        *register = random.next() >> random.below(32);
    }
    for i in 3..7 {
        cpu.gpr[i] = data + 0x400 * i as u32;
    }
    cpu.gpr[7] = random.below(64) * 8;
    // Now and then the gather pipe and the locked cache.
    if random.below(4) == 0 {
        cpu.gpr[5] = 0xCC00_8000;
    }
    if random.below(4) == 0 {
        cpu.gpr[6] = 0xE000_3C00;
    }
    for pair in cpu.ps.iter_mut().flatten() {
        *pair = f64::from(random.below(4000) as f32 / 32.0 - 60.0);
    }
    cpu.ps[9] = [f64::NAN, f64::INFINITY];
    cpu.ps[10] = [-0.0, 1e-42];
    // Other forms of what is no number: with a sign, and one that signals.
    cpu.ps[11] = [0xFFF8_1234_6000_0000, 0x7FF0_0000_2000_0000].map(f64::from_bits);
    for (i, format) in cpu.gqr.iter_mut().enumerate() {
        let half = |random: &mut Random| random.pick(&[0, 4, 5, 6, 7]) | random.below(64) << 8;
        *format = if i == 0 {
            0
        } else {
            half(&mut random) | half(&mut random) << 16
        };
    }
    cpu.pc = program;
    cpu.set_cr(random.next());
    cpu.ca = random.below(2) as u8;
    console
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || cfg!(target_arch = "aarch64") && a.is_nan() && b.is_nan()
}

/// Runs a program both ways. Gives the first difference, and the program counter in the
/// first memory.
fn compare(model: Model, seed: u64, without: &[bool]) -> (Option<String>, u32) {
    let [mut slow, mut fast] = [(); 2].map(|()| console(model, seed, without));
    fast.jit = translator_of(model);
    // Looking for loops that wait begins with the interpreter.
    fast.rounds.off = true;
    for _ in 0..2 {
        slow.run_slice();
        // Most programs know from the interpreter where they reach out of memory.
        #[cfg(target_arch = "wasm32")]
        if !seed.is_multiple_of(4) {
            std::mem::swap(&mut slow.sites, &mut fast.sites);
        }
        fast.run_slice();
    }
    let (a, b) = (&slow.cpu, &fast.cpu);
    let mut found = Vec::new();
    // Without this the interpreter could be compared with itself.
    if fast.jit.as_ref().is_none_or(|jit| jit.work.blocks == 0) {
        found.push("nothing was translated".into());
    }
    if slow.cache != fast.cache {
        found.push("the locked cache".into());
    }
    if (a.pipe, a.pipe_bytes) != (b.pipe, b.pipe_bytes) {
        found.push("the gather pipe".into());
    }
    let mut number = |name: String, a: u32, b: u32| {
        if a != b {
            found.push(format!("{name}: {a:08X} {b:08X}"));
        }
    };
    number("pc".into(), a.pc, b.pc);
    number("slice".into(), a.slice as u32, b.slice as u32);
    for i in 0..32 {
        number(format!("r{i}"), a.gpr[i], b.gpr[i]);
    }
    number("cr".into(), a.cr(), b.cr());
    number("xer".into(), a.xer(), b.xer());
    number("lr".into(), a.lr, b.lr);
    number("ctr".into(), a.ctr, b.ctr);
    number("fpscr".into(), a.fpscr, b.fpscr);
    if slow.ram == fast.ram {
        // Looking for the place takes long.
    } else if let Some(at) = slow.ram.iter().zip(&fast.ram).position(|(a, b)| a != b) {
        let byte = |ram: &[u8]| u32::from(ram[at]);
        number(format!("memory {at:08X}"), byte(&slow.ram), byte(&fast.ram));
    }
    for i in 0..64 {
        let (a, b) = (a.ps[i / 2][i % 2], b.ps[i / 2][i % 2]);
        if !same(a, b) {
            found.push(format!("f{}.{}: {a:?} {b:?}", i / 2, i % 2));
        }
    }
    (found.into_iter().next(), a.pc & !MORE)
}

/// Runs a slice with a translator, if one is given or there already.
fn run_all(console: &mut Console, jit: Option<Box<Jit>>) {
    console.jit = jit.or(console.jit.take());
    // Looking for loops that wait begins with the interpreter.
    console.rounds.off = true;
    console.run_slice();
    assert_ne!(console.jit.as_ref().map(|jit| jit.work.blocks), Some(0));
}

/// Runs a few instructions at `at` both ways, with an address in r4.
fn short(at: u32, code: &[u32], r3: u32, r4: u32) -> [(u32, u32, [u64; 2], Vec<u8>); 2] {
    [None, translator()].map(|jit| {
        let mut console = Console::new();
        console.cpu.msr = 0x2032;
        for (at, &code) in (at..).step_by(4).zip(code) {
            console.write32(at, code);
        }
        console.write32(DATA, 0x4800_0000);
        console.cpu.gpr[3..5].copy_from_slice(&[r3, r4]);
        console.cpu.ps[2] = [f64::from_bits(0x0123_4567_89AB_CDEF); 2];
        console.cpu.pc = at;
        run_all(&mut console, jit);
        let (cpu, cache) = (&console.cpu, console.cache.clone());
        (cpu.pc, cpu.gpr[3], cpu.ps[1].map(f64::to_bits), cache)
    })
}

#[test]
fn edges_are_the_same() {
    let same = |[a, b]: [_; 2]| assert!(a == b);
    // `mtlr`, `blr`, then `mtctr`, `bctr`, to an address with its lowest bits set.
    for code in [[0x7C68_03A6, 0x4E80_0020], [0x7C69_03A6, 0x4E80_0420]] {
        let ends = short(PROGRAM, &code, DATA | 3, 0);
        assert_eq!(ends[0].0, DATA);
        same(ends);
    }
    // `stfd` and `lfd` over the end of the locked cache.
    let code = [0xD844_0000, 0xC824_0000, 0x4800_0000];
    for at in 0xE000_3FF4..0xE000_4000 {
        same(short(PROGRAM, &code, 0, at));
    }
    // `psq_l` of two registers of the hardware.
    let ends = short(PROGRAM, &[0xE024_0000, 0x4800_0000], 0, 0xCC00_3028);
    assert_ne!(ends[0].2, [0; 2]);
    same(ends);
    // `addi r3, r3, 1` as memory's last word.
    let last = 0x8000_0000 + nostyra_gamecube_libretro::model::RAM_BYTES as u32 - 4;
    let ends = short(last, &[0x3863_0001], 5, 0);
    assert_eq!((ends[0].1, ends[1].1), (6, 6));
}

#[test]
fn translated_code_does_what_the_interpreter_does() {
    let finished = compare_many(Model::GameCube, 1000);
    // Most programs must have come to their end, not into an exception.
    assert!(finished > 830, "only {finished} of 1000 programs ended");
}

/// The same block again after the program chose other formats for quantized numbers.
#[test]
fn a_block_works_with_other_formats() {
    let quantized =
        |kind: u32, pair: u32, at: u32| kind << 26 | pair << 21 | 4 << 16 | 1 << 12 | at;
    let code = [
        quantized(56, 1, 0),
        quantized(56, 2, 8),
        quantized(56, 3, 16),
        quantized(60, 1, 32),
        quantized(60, 2, 40),
        quantized(60, 3, 48),
        0x4800_0000,
    ];
    let formats = [0, 0x0004_0004, 0x3D07_3D07, 0x0605_0605, 0x0406_0506];
    for first in formats {
        for second in formats {
            let ends = [None, translator()].map(|jit| {
                let mut console = Console::new();
                console.cpu.msr = 0x2032;
                for (at, &code) in (PROGRAM..).step_by(4).zip(&code) {
                    console.write32(at, code);
                }
                for i in 0..6 {
                    console.write32(DATA + 4 * i, 0x4148_0000 + 0x0102_0304 * i);
                }
                console.cpu.gpr[4] = DATA;
                let mut jit = jit;
                for format in [first, second] {
                    console.cpu.gqr[1] = format;
                    console.cpu.pc = PROGRAM;
                    run_all(&mut console, jit.take());
                }
                let pairs = console.cpu.ps.map(|pair| pair.map(f64::to_bits));
                (pairs, console.ram)
            });
            assert!(ends[0] == ends[1], "{first:08X}, then {second:08X}");
        }
    }
}

#[test]
fn it_does_so_in_the_second_memory() {
    let finished = compare_many(Model::Wii, 200);
    assert!(finished > 160, "only {finished} of 200 programs ended");
}

/// Gives how many programs came to their end.
fn compare_many(model: Model, programs: u64) -> u32 {
    if translator().is_none() {
        // On other machines than these the interpreter is what there is.
        let must = cfg!(any(
            all(target_arch = "aarch64", unix),
            target_arch = "wasm32"
        ));
        assert!(!must, "there should be a translator here");
        // See `special_values`.
        eprintln!("{NOTHING_COMPARED}");
        return u32::MAX;
    }
    let mut finished = 0;
    for seed in 0..programs {
        let (difference, pc) = compare(model, seed, &[]);
        finished += u32::from(pc > PROGRAM);
        if difference.is_none() {
            continue;
        }
        // Leave out every instruction that the difference does not need.
        let mut without = vec![false; 320];
        for i in 0..without.len() {
            without[i] = true;
            if compare(model, seed, &without).0.is_none() {
                without[i] = false;
            }
        }
        let console = console(model, seed, &without);
        let left: Vec<String> = (0..320)
            .filter_map(|i| console.code_at((console.cpu.pc & !0xFFFF | PROGRAM & 0xFFFF) + 4 * i))
            .filter(|&code| code != NOTHING && code != 0x4800_0000)
            .map(|code| format!("{code:08X}"))
            .collect();
        panic!(
            "seed {seed}: {:?} from {left:?}, formats {:08X?}",
            compare(model, seed, &without).0,
            console.cpu.gqr
        );
    }
    finished
}
