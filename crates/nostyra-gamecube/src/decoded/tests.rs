//! Kept blocks against the interpreter that reads every instruction anew.

use super::*;
use crate::bus::CACHE_BYTES;

const LI_R3_1: u32 = 0x3860_0001;
const LI_R3_2: u32 = 0x3860_0002;
const HERE: u32 = 0x4800_0000;

/// What is in register 3 after the code at `at` ran, was changed, and ran again.
fn after_change(at: u32, tells: bool) -> u32 {
    let mut console = Console::new();
    // Looking for waiting loops reads code from memory.
    console.rounds.off = true;
    for code in [LI_R3_1, LI_R3_2] {
        console.write32(at, code);
        console.write32(at + 4, HERE);
        if tells {
            console.forget_code(at, 32);
        }
        console.cpu.pc = at;
        console.run_slice();
    }
    console.cpu.gpr[3]
}

#[test]
fn changed_code_is_read_again_when_the_program_says_so() {
    assert_eq!(after_change(0x8000, true), 2);
    // The cache still has the old one, as in translated code.
    assert_eq!(after_change(0x8000, false), 1);
    assert_eq!(after_change(0x0C00, false), 2);
}

#[test]
fn a_full_memory_of_blocks_begins_anew() {
    let mut console = Console::new();
    console.rounds.off = true;
    console.write32(0x8000, LI_R3_1);
    console.write32(0x8004, HERE);
    console.decoded.steps = vec![Step::new(0, 0, 0); STEPS];
    console.cpu.pc = 0x8000;
    console.run_slice();
    assert_eq!(console.cpu.gpr[3], 1);
    assert!(console.decoded.steps.len() < 10);
}

const PROGRAM: u32 = 0x8000_4000;
const DATA: u32 = 0x8010_0000;

struct Random(u64);

impl Random {
    fn below(&mut self, end: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32 % end
    }

    fn pick(&mut self, list: &[u32]) -> u32 {
        list[self.below(list.len() as u32) as usize]
    }
}

/// Two consoles that do the same, the second one without kept blocks.
struct Both([Console; 2]);

impl Both {
    fn new() -> Self {
        Self([0; 2].map(|_| {
            let mut console = Console::new();
            console.rounds.off = true;
            console
        }))
    }

    fn each(&mut self, mut act: impl FnMut(&mut Console)) {
        self.0.iter_mut().for_each(&mut act);
    }

    /// Runs a program for a number of instructions, and compares everything it may reach.
    fn run(&mut self, code: &[u32], instructions: i32) {
        self.each(|console| {
            for (i, code) in (0..).zip(code) {
                console.write32(PROGRAM + i * 4, *code);
            }
            console.forget_code(PROGRAM, 32);
            console.cpu.pc = PROGRAM;
            console.cpu.slice = instructions * CYCLES_PER_INSTRUCTION;
        });
        let [kept, plain] = &mut self.0;
        kept.interpret();
        plain.changed_code.clear();
        while plain.cpu.slice > 0 && plain.interpret_block() {}
        let registers = |console: &Console| {
            let cpu = &console.cpu;
            (
                (cpu.gpr, cpu.ps.map(|pair| pair.map(f64::to_bits)), cpu.cr),
                (cpu.pc, cpu.lr, cpu.ctr, cpu.slice, cpu.srr0, cpu.srr1),
                (cpu.pipe, cpu.pipe_bytes, cpu.ca, cpu.msr),
                console.counts.instructions,
            )
        };
        assert_eq!(registers(kept), registers(plain), "{code:08X?}");
        assert!(kept.cache == plain.cache, "{code:08X?}");
        for place in [0, 0x10_0000 - 0x8000, kept.ram.len() - 0x1_0000] {
            let part = place..place + 0x1_0000;
            assert!(kept.ram[part.clone()] == plain.ram[part], "{code:08X?}");
        }
    }
}

/// A load, a store or a bit of arithmetic. Registers 3 to 9 hold addresses.
fn instruction(random: &mut Random) -> u32 {
    let (d, base) = (
        10 + random.below(6),
        random.pick(&[0, 3, 3, 4, 5, 6, 7, 8, 9]),
    );
    let registers = d << 21 | base << 16;
    let near = random.below(32);
    match random.below(8) {
        0..=2 => {
            let kind = random.pick(&[32, 34, 36, 38, 40, 42, 44, 48, 50, 52, 54]);
            kind << 26 | registers | near
        }
        // They move the address on.
        3 if base != 0 => {
            let kind = random.pick(&[33, 35, 37, 39, 41, 43, 45, 49, 51, 53, 55]);
            kind << 26 | registers | near & 4
        }
        4 | 5 => {
            let rest = random.below(16) << 12 | near;
            random.pick(&[56, 60]) << 26 | registers | rest
        }
        6 => {
            let kind = random.pick(&[23, 87, 151, 215, 279, 343, 407, 535, 599, 663, 727]);
            31 << 26 | registers | 2 << 11 | kind << 1
        }
        _ => random.pick(&[14, 15, 11]) << 26 | (d & 12) << 21 | d << 16 | near,
    }
}

#[test]
fn every_memory_is_reached_as_the_interpreter_does() {
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    let mut both = Both::new();
    for _ in 0..20_000 {
        let mut code: Vec<_> = (0..8).map(|_| instruction(&mut random)).collect();
        code.push(HERE);
        let msr = random.pick(&[
            msr::FP | msr::DR,
            msr::FP | msr::DR,
            msr::FP | msr::DR,
            msr::FP,
            msr::DR,
            0,
        ]);
        let start = random.below(CACHE_BYTES as u32);
        let numbers: Vec<_> = (0..32).map(|_| random.below(u32::MAX)).collect();
        let instructions = 1 + random.below(12) as i32;
        both.each(|console| {
            let cpu = &mut console.cpu;
            cpu.msr = msr;
            cpu.gpr.copy_from_slice(&numbers);
            cpu.gpr[2] = numbers[2] & 31;
            cpu.gpr[3] = DATA + (numbers[3] & 0xFFF);
            cpu.gpr[4] = 0xE000_0000 + start;
            // The pipe takes any bytes at its address.
            cpu.gpr[5] = 0xCC00_8000;
            // The ends of memory, and of a piece that has the same place in the table.
            cpu.gpr[6] = 0x8180_0000 - (numbers[6] & 31);
            cpu.gpr[7] = 0x8080_0000 - (numbers[7] & 15);
            cpu.gpr[8] = 0xC010_0000 + (numbers[8] & 0xFFF);
            cpu.gpr[9] = 0xE000_4000 - (numbers[9] & 15);
            for (pair, number) in cpu.ps.iter_mut().zip(&numbers) {
                *pair = [
                    f64::from(*number as i32) / 65536.0,
                    f64::from(*number as u8),
                ];
            }
            for (format, number) in cpu.gqr.iter_mut().zip(&numbers) {
                // Kinds of numbers that there are, and any scale.
                let kind = [0, 4, 5, 6, 7][*number as usize % 5];
                *format = (number & 0x3F00 | kind) * 0x1_0001;
            }
        });
        both.run(&code, instructions);
    }
}

#[test]
fn a_block_stops_where_it_needs_a_unit_that_is_off() {
    const ADD: u32 = 0x3863_0001;
    const LOAD: u32 = 0xC024_0000;
    let mut both = Both::new();
    both.each(|console| console.cpu.gpr[4] = DATA);
    // At every place of a pair.
    for before in 0..4 {
        let mut code = vec![ADD; before];
        code.extend([LOAD, ADD, HERE]);
        for on in [msr::FP, 0, msr::FP] {
            both.each(|console| {
                console.cpu.msr = on | msr::DR;
                console.cpu.srr0 = 0;
            });
            both.run(&code, before as i32 + 1);
            let wanted = if on == 0 {
                PROGRAM + before as u32 * 4
            } else {
                0
            };
            assert_eq!(both.0[0].cpu.srr0, wanted);
        }
    }
}

#[test]
fn hardware_sees_the_time_and_the_place_within_a_block() {
    const ADD: u32 = 0x3863_0001;
    /// Reads the lower half of the time that has passed.
    const TIME: u32 = 0x7CAC_42E6;
    const STORE_WORD: u32 = 0x90A4_0000;
    let mut both = Both::new();
    both.each(|console| {
        console.cpu.msr = msr::DR;
        // A register that keeps what it is given.
        console.cpu.gpr[4] = 0xCC00_3000;
    });
    for before in 0..4 {
        let mut code = vec![ADD; before];
        code.extend([STORE_WORD, ADD, TIME, ADD, 0x80C4_0000, HERE]);
        both.run(&code, 40);
    }
    // The hardware is told the time when it is reached, not when the block ends.
    let console = &mut both.0[0];
    console.lag = Lag {
        start: PROGRAM,
        ahead: 3,
        counted: 1,
    };
    let slice = console.cpu.slice;
    console.read32(0xCC00_3000);
    assert_eq!(console.cpu.slice, slice - 2 * CYCLES_PER_INSTRUCTION);
    assert_eq!(console.cpu.pc, PROGRAM + 12);
    assert_eq!(console.lag.counted, 3);
}
