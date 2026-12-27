//! The main processor.

use crate::console::{Console, Way};
use crate::ee::cpu::Quad;

const PROGRAM: u32 = 0x1_0000;
const DATA: u32 = 0x4_0000;

/// A small generator of numbers that look random, always the same ones for a seed.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, limit: u32) -> u32 {
        (((self.next() >> 32) * u64::from(limit)) >> 32) as u32
    }

    /// Words of the kinds that cause trouble.
    pub fn word(&mut self) -> u32 {
        let any = self.next() as u32;
        match self.below(12) {
            0 => 0,
            1 => 0x8000_0000,
            2 => u32::MAX,
            3 => any & 0xFF,
            4 => any & 0x807F_FFFF,
            5 => any | 0x7F80_0000,
            // Numbers near one, where sums lose digits.
            6..=8 => any & 0x81FF_FFFF | 0x3E00_0000,
            9 => 0x3F80_0000 | any & 0x8000_0000,
            _ => any,
        }
    }

    pub fn quad(&mut self) -> Quad {
        Quad::from_words(std::array::from_fn(|_| self.word()))
    }
}

/// Registers 27 to 29 point to memory and 26 to the end of the program; nothing writes
/// them.
fn instruction(random: &mut Random) -> u32 {
    let (s, t, d) = (random.below(26), random.below(26), random.below(26));
    let sa = random.below(32);
    let fields = s << 21 | t << 16 | d << 11;
    let immediate = random.next() as u32 & 0xFFFF;
    let pick = |random: &mut Random, list: &[u32]| list[random.below(list.len() as u32) as usize];
    match random.below(20) {
        0..=2 => {
            let list = [
                0, 2, 3, 4, 6, 7, 10, 11, 16, 17, 18, 19, 20, 22, 23, 24, 25, 26, 27, 32, 33, 34,
                35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 56, 58, 59, 60, 62, 63,
            ];
            fields | sa << 6 | pick(random, &list)
        }
        3 | 4 => {
            let kind = pick(random, &[8, 9, 10, 11, 12, 13, 14, 15, 24, 25]);
            kind << 26 | s << 21 | t << 16 | immediate
        }
        5 => 1 << 26 | s << 21 | (24 + random.below(2)) << 16 | immediate,
        6..=8 => {
            let list = [
                26, 27, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 49, 54,
                55, 57, 62, 63,
            ];
            let kind = pick(random, &list);
            let base = 27 + random.below(3);
            let distance = random.below(1024).wrapping_sub(512) & 0xFFFF;
            kind << 26 | base << 21 | t << 16 | distance
        }
        9 | 10 => {
            let list = [
                0, 1, 2, 3, 4, 5, 6, 7, 22, 24, 25, 26, 28, 29, 30, 31, 36, 40, 41, 48, 50, 52, 54,
            ];
            17 << 26 | 16 << 21 | t << 16 | d << 11 | sa << 6 | pick(random, &list)
        }
        11 => {
            let how = pick(random, &[0, 2, 4, 6, 20]);
            let from = if matches!(how, 2 | 6) { 31 } else { d };
            17 << 26 | how << 21 | t << 16 | from << 11 | sa << 6 | 32
        }
        12 => {
            let list = [
                0, 1, 4, 16, 17, 18, 19, 24, 25, 26, 27, 32, 33, 48, 49, 52, 54, 55, 60, 62, 63,
            ];
            28 << 26 | fields | sa << 6 | pick(random, &list)
        }
        13 | 14 => 28 << 26 | fields | sa << 6 | pick(random, &[8, 9, 40, 41]),
        15 => {
            let how = pick(random, &[1, 2, 5, 6]);
            let number = if matches!(how, 2 | 6) {
                pick(random, &[1, 2, 3, 9, 15, 16, 17, 18, 20, 21, 22])
            } else {
                sa
            };
            18 << 26 | how << 21 | t << 16 | number << 11
        }
        16..=18 => {
            let any = random.next() as u32 & 15;
            let mask = pick(random, &[15, 14, 8, 1, 15, any]);
            let number = random.below(60);
            // Not the ones that start programs.
            let number = if number == 56 || number == 57 {
                0
            } else {
                number
            };
            let registers = random.below(32) << 16 | random.below(32) << 11 | sa << 6;
            18 << 26 | 1 << 25 | mask << 21 | registers | number
        }
        _ => {
            let mask = random.next() as u32 & 15;
            let number = random.below(68) + 64;
            let low = 60 | number & 3 | ((number - 64) >> 2) << 6;
            let registers = random.below(32) << 16 | random.below(32) << 11;
            18 << 26 | 1 << 25 | mask << 21 | registers | low
        }
    }
}

fn branch(random: &mut Random, left: u32) -> u32 {
    let (s, t) = (random.below(26), random.below(26));
    let distance = 1 + random.below(left.min(12));
    match random.below(8) {
        0..=3 => {
            let kind = [4, 5, 6, 7, 20, 21, 22, 23][random.below(8) as usize];
            let t = if random.below(4) == 0 { 0 } else { t };
            kind << 26 | s << 21 | t << 16 | distance
        }
        4 | 5 => {
            let kind = [0, 1, 2, 3, 16, 17, 18, 19][random.below(8) as usize];
            1 << 26 | s << 21 | kind << 16 | distance
        }
        6 => 17 << 26 | 8 << 21 | random.below(4) << 16 | distance,
        // jalr to the end
        _ if random.below(4) == 0 => 26 << 21 | 25 << 11 | 9,
        _ => 9 << 26 | 1 << 16 | 77,
    }
}

fn console(random: &mut Random, instructions: &[u32]) -> Console {
    let mut console = Console::new();
    for (i, code) in instructions.iter().enumerate() {
        console.write32(PROGRAM + i as u32 * 4, *code);
    }
    let end = PROGRAM + instructions.len() as u32 * 4;
    // The end: a loop that does nothing.
    console.write32(end, 4 << 26 | 0xFFFF);
    for i in 0..256 {
        let value = random.quad();
        console.write128(DATA - 2048 + i * 16, value);
        console.write128(0x7000_0000 + i * 16, value);
        console.vu0.data[i as usize * 16..][..16].copy_from_slice(&crate::bus::bytes(value));
    }
    for i in 1..26 {
        console.cpu.gpr[i] = random.quad();
    }
    console.cpu.gpr[26].0[0] = u64::from(end);
    console.cpu.gpr[27].0[0] = u64::from(0x2000_0000 | DATA);
    console.cpu.gpr[28].0[0] = 0x7000_0800;
    console.cpu.gpr[29].0[0] = u64::from(DATA);
    for value in &mut console.cpu.fpr {
        *value = random.word();
    }
    console.cpu.hi = random.quad();
    console.cpu.lo = random.quad();
    console.cpu.acc = random.word();
    let reg = &mut console.vu0.reg;
    for i in 1..32 {
        reg.vf[i] = random.quad().words();
    }
    for i in 1..16 {
        reg.vi[i] = random.word() & 0xFFFF;
    }
    reg.acc = random.quad().words();
    (reg.q, reg.i) = (random.word(), random.word());
    console.cpu.pc = PROGRAM;
    console
}

fn run(console: &mut Console, way: Way, cycles: i32) {
    console.way = way;
    console.deadline = cycles as u64;
    console.cpu.slice = cycles;
    match way {
        Way::Interpreter => {
            while console.cpu.slice > 0 {
                console.interpret_block();
            }
        }
        Way::Translated => console.run_translated(),
    }
}

/// Runs a program both ways; says what differs.
fn compare(seed: u64, instructions: &[u32]) -> Option<String> {
    let mut both = [Way::Interpreter, Way::Translated].map(|way| {
        let mut random = Random(seed);
        let mut console = console(&mut random, instructions);
        let cycles = 1 + random.below(instructions.len() as u32 * 2) as i32;
        // In two goes, so that translated code is also entered in the middle.
        run(&mut console, way, cycles);
        run(&mut console, way, instructions.len() as i32 * 4);
        console
    });
    let [a, b] = &mut both;
    for i in 0..32 {
        if a.cpu.gpr[i] != b.cpu.gpr[i] {
            return Some(format!("r{i}: {:X?} {:X?}", a.cpu.gpr[i], b.cpu.gpr[i]));
        }
        if a.cpu.fpr[i] != b.cpu.fpr[i] {
            return Some(format!("f{i}: {:X} {:X}", a.cpu.fpr[i], b.cpu.fpr[i]));
        }
        if a.vu0.vf[i] != b.vu0.vf[i] {
            return Some(format!("vf{i}: {:X?} {:X?}", a.vu0.vf[i], b.vu0.vf[i]));
        }
    }
    if a.cpu != b.cpu {
        return Some(format!("{:X?}\n{:X?}", a.cpu, b.cpu));
    }
    if a.vu0.reg != b.vu0.reg {
        return Some(format!("{:X?}\n{:X?}", a.vu0.reg, b.vu0.reg));
    }
    let place = (0..a.memory.len()).find(|i| a.memory[*i] != b.memory[*i])?;
    Some(format!("memory at {place:X}"))
}

#[test]
fn random_programs_do_the_same() {
    let seeds: Vec<u64> = (1..=3000).collect();
    let failures: Vec<String> = std::thread::scope(|scope| {
        let parts = seeds.chunks(seeds.len() / 4).map(|seeds| {
            scope.spawn(move || {
                seeds
                    .iter()
                    .find_map(|&seed| check(seed * 0x9E37_79B9_7F4A_7C15))
            })
        });
        let parts: Vec<_> = parts.collect();
        parts
            .into_iter()
            .filter_map(|part| part.join().unwrap())
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Tries one program, and makes a failing one as short as it gets.
fn check(seed: u64) -> Option<String> {
    let mut random = Random(seed);
    let length = 4 + random.below(60);
    let mut program: Vec<u32> = Vec::new();
    while (program.len() as u32) < length {
        let left = length - program.len() as u32;
        if random.below(10) == 0 && left > 2 {
            let code = branch(&mut random, left - 2);
            program.extend([code, instruction(&mut random)]);
        } else {
            program.push(instruction(&mut random));
        }
    }
    compare(seed, &program)?;
    let mut i = 0;
    while i < program.len() {
        let kept = std::mem::replace(&mut program[i], 0);
        if compare(seed, &program).is_none() {
            program[i] = kept;
        }
        i += 1;
    }
    let what = compare(seed, &program)?;
    let codes: Vec<String> = program
        .iter()
        .enumerate()
        .filter(|(_, code)| **code != 0)
        .map(|(i, code)| {
            let op = crate::ee::op::Op(*code);
            format!(
                "{i}: {code:08X} kind {} s{} t{} d{} sa{} function {}",
                op.kind(),
                op.rs(),
                op.rt(),
                op.rd(),
                op.sa(),
                op.function()
            )
        })
        .collect();
    Some(format!("seed {seed:X}\n{}\n{what}", codes.join("\n")))
}

#[test]
fn translated_code_really_runs() {
    // Not a reason to pass: the other tests would then compare the interpreter with itself.
    assert!(
        crate::jit::machine::ready(),
        "this processor lacks what translated code uses, so NOTHING IS TESTED here; under \
         Rosetta, set ROSETTA_ADVERTISE_AVX=1"
    );
    let mut random = Random(77);
    let program: Vec<u32> = (0..60).map(|_| instruction(&mut random)).collect();
    let mut console = console(&mut random, &program);
    run(&mut console, Way::Translated, 200);
    let work = console.jit.work();
    assert!(work.instructions >= 60, "{work:?}");
}

/// Loops that wait, each with the register 8 pointing to what it asks for.
const WAITS: [(u32, &[u32]); 12] = [
    // A word in memory, a timer's count, the screen's register, a channel.
    (DATA, &[0x8D02_0000, 0x1040_FFFE, 0]),
    (0x1000_0000, &[0x8D02_0000, 0x2C42_0300, 0x1440_FFFD, 0]),
    (0x1200_1000, &[0xDD02_0000, 0x3042_0004, 0x1040_FFFD, 0]),
    (
        0x1000_9000,
        &[0x8D02_0000, 0x3042_0100, 0x5040_FFFD, 0x0002_1840],
    ),
    // Whether the second vector unit runs, both ways to ask.
    (DATA, &[0x4842_E800, 0x3042_0100, 0x1440_FFFD, 0]),
    (DATA, &[0x4901_FFFF, 0]),
    // One that counts, and one that walks through memory: no turn is like the other.
    (DATA, &[0x2442_0001, 0x2C43_4000, 0x1460_FFFD, 0]),
    (DATA - 1024, &[0x8D02_0000, 0x1440_FFFE, 0x2508_0004]),
    // A word that is counted down and up to what register 9 has, which is far or near;
    // the last time by the delay slot, after the comparison.
    (
        DATA,
        &[
            0x8D02_0000,
            0x2442_FFFF,
            0xAD02_0000,
            0x8D03_0000,
            0,
            0x1469_FFFA,
            0,
        ],
    ),
    (DATA, &[0x8D02_0000, 0x2442_0001, 0x1522_FFFD, 0xAD02_0000]),
    // Two that look the same, but change what the next turn needs.
    (
        DATA,
        &[
            0x8D02_0000,
            0x2442_0001,
            0xAD02_0000,
            0x1449_FFFC,
            0x2449_0002,
        ],
    ),
    (
        DATA,
        &[0x8D08_0000, 0x2508_0001, 0xAD08_0000, 0x1509_FFFC, 0],
    ),
];

#[test]
fn waiting_loops_take_the_same_time() {
    for (number, (at, codes)) in WAITS.iter().enumerate() {
        for start in 0..40u64 {
            let mut all = [0, 1, 2].map(|way| {
                let mut random = Random(5 + start);
                let mut console = console(&mut random, codes);
                console.write32(DATA, 0);
                let goals = [
                    0,
                    1,
                    300,
                    0u64.wrapping_sub(1),
                    0u64.wrapping_sub(900),
                    1 << 40,
                ];
                console.cpu.gpr[9] = Quad([goals[start as usize % goals.len()], 0]);
                console.cpu.gpr[8] = Quad([u64::from(*at), 0]);
                console.cpu.gpr[2] = Quad([0, 0]);
                console.timers[0].mode = 0x80;
                console.vu1_free_at = 3000 + start * 37;
                console.line_seen = 0;
                for part in 0..6 {
                    let cycles = 1 + random.below(if part == 5 { 40_000 } else { 900 });
                    console.deadline += u64::from(cycles);
                    console.cpu.slice += cycles as i32;
                    match way {
                        0 => {
                            while console.cpu.slice > 0 {
                                console.interpret_block();
                            }
                        }
                        1 => console.interpret_slice(),
                        _ => console.run_translated(),
                    }
                }
                (console.cpu, console.gs.private.csr, console.memory)
            });
            let right = all[0].clone();
            for (way, other) in all.iter_mut().enumerate().skip(1) {
                assert!(right == *other, "loop {number}, start {start}, way {way}");
            }
        }
    }
}
