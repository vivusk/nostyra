//! Random programs, run by the interpreter and translated: everything must be the same
//! afterwards, at every time.

mod programs;

use crate::console::Console;
use crate::memory::RAM;
use programs::{Program, Random, DATA_AT, HANDLERS_AT};

/// Two machines that always get the same.
struct Pair {
    interpreted: Console,
    translated: Console,
}

/// Everything that a program can see of the processor, and the time.
fn seen(console: &Console) -> Vec<u32> {
    let cpu = &console.cpu;
    let clock = console.clock;
    let mut all = vec![
        cpu.pc,
        cpu.status(),
        cpu.ssr,
        cpu.spc,
        cpu.sgr,
        cpu.gbr,
        cpu.vbr,
        cpu.dbr,
        cpu.mach,
        cpu.macl,
        cpu.pr,
        cpu.fpul,
        cpu.fpscr,
        cpu.sleeps.into(),
        cpu.expevt,
        cpu.tra,
        clock as u32,
        (clock >> 32) as u32,
    ];
    let more = cpu.r.iter().chain(&cpu.other_bank).chain(&cpu.f);
    all.extend(more.chain(&cpu.queues));
    all
}

fn names() -> Vec<String> {
    let first = [
        "pc", "sr", "ssr", "spc", "sgr", "gbr", "vbr", "dbr", "mach", "macl", "pr", "fpul",
        "fpscr", "sleeps", "expevt", "tra", "clock", "clock+",
    ];
    let rows = [("r", 16), ("bank", 8), ("f", 32), ("queue", 16)];
    let rows = rows
        .iter()
        .flat_map(|(name, count)| (0..*count).map(move |i| format!("{name}{i}")));
    first.map(String::from).into_iter().chain(rows).collect()
}

impl Pair {
    fn new() -> Self {
        let new = |is_off| {
            let program = programs::elf(DATA_AT, &[0x1B, 0]);
            let mut console = Console::with_program(program).unwrap();
            console.jit.is_off = is_off;
            console
        };
        Self {
            interpreted: new(true),
            translated: new(false),
        }
    }

    fn start(&mut self, program: &Program) {
        for console in [&mut self.interpreted, &mut self.translated] {
            console.bus.due.fill(crate::bus::NEVER);
            console.bus.watch.forget();
            console.bus.watch.is_off = program.looks_at == u64::MAX;
            // Until then nothing is interpreted only to look for loops.
            console.bus.watch.look_at = program.looks_at;
            let mut memory = console.memory.parts();
            memory.write(
                program.at,
                program.code.map(u16::to_le_bytes).as_flattened(),
            );
            // SLEEP, for exceptions.
            for at in (0..0x700).step_by(2) {
                memory.write(HANDLERS_AT + at, &[0x1B, 0]);
            }
            let data = program.data.iter().flat_map(|word| word.to_le_bytes());
            memory.write(DATA_AT, &data.collect::<Vec<u8>>());
            let cpu = &mut console.cpu;
            *cpu = crate::cpu::Cpu::new();
            cpu.r = program.registers;
            cpu.f = program.numbers;
            cpu.set_fpscr(program.fpscr);
            (cpu.gbr, cpu.vbr) = (DATA_AT + 0x100, HANDLERS_AT);
            (cpu.pr, cpu.fpul) = (program.at + 0x40, program.numbers[3]);
            cpu.pc = program.at;
            console.clock = 0;
        }
    }

    /// Runs both up to some times, and says what is not the same.
    fn compare(&mut self, program: &Program) -> Result<(), String> {
        self.start(program);
        for &time in &program.times {
            for console in [&mut self.interpreted, &mut self.translated] {
                while console.clock < time && !console.cpu.sleeps {
                    console.bus.next_event = time;
                    console.run();
                }
            }
            let (right, found) = (seen(&self.interpreted), seen(&self.translated));
            let mut wrong = Vec::new();
            for ((name, right), found) in names().iter().zip(&right).zip(&found) {
                if right != found {
                    wrong.push(format!("{name}: {found:X}, not {right:X}"));
                }
            }
            let (right, found) = (&self.interpreted.memory, &self.translated.memory);
            if right.ram != found.ram {
                let mut places = (0..RAM).filter(|&at| right.ram[at] != found.ram[at]);
                let at = places.next().unwrap_or(0);
                let (found, right) = (found.ram[at], right.ram[at]);
                wrong.push(format!("memory at {at:X}: {found:X}, not {right:X}"));
            }
            if !wrong.is_empty() {
                return Err(format!("until {time}: {}", wrong.join("; ")));
            }
        }
        Ok(())
    }
}

/// Tries programs, on some threads.
fn try_all(count: u32, make: impl Fn(&mut Random) -> Program + Sync) {
    let part = |numbers: std::ops::Range<u32>| {
        let mut pair = Pair::new();
        for number in numbers.clone() {
            let program = make(&mut Random::new(number));
            if let Err(error) = pair.compare(&program) {
                // Alone it may do the same, and with less: that is easier to look at.
                let (program, error) = shrink(program, error);
                return Some(format!("program {number}, {error}\n{program}"));
            }
        }
        // Whatever goes wrong, this must not become a test of the interpreter alone.
        let blocks = pair.translated.jit.work().blocks;
        let least = numbers.len() as u64;
        (blocks < least).then(|| format!("only {blocks} blocks for {least} programs"))
    };
    let failures: Vec<String> = std::thread::scope(|scope| {
        const PARTS: u32 = 4;
        let part = &part;
        let size = count.div_ceil(PARTS);
        let parts = (0..PARTS).map(|i| i * size..(i + 1) * size);
        let parts: Vec<_> = parts
            .map(|part_of| scope.spawn(move || part(part_of)))
            .collect();
        let parts = parts.into_iter();
        parts.filter_map(|part| part.join().unwrap()).collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Takes out what the failure does not need.
fn shrink(mut program: Program, mut error: String) -> (Program, String) {
    const NOP: u16 = 9;
    let mut size = program.code.len() / 2;
    while size > 0 {
        for at in (0..program.code.len()).step_by(size) {
            let mut less = program.clone();
            let end = (at + size).min(less.code.len());
            if less.code[at..end].iter().all(|&code| code == NOP) {
                continue;
            }
            less.code[at..end].fill(NOP);
            if let Err(other) = Pair::new().compare(&less) {
                (program, error) = (less, other);
            }
        }
        size /= 2;
    }
    (program, error)
}

#[test]
fn single_instructions_do_the_same() {
    // Of all instructions every third, each time another third.
    try_all(6000, programs::single);
}

#[test]
fn calculations_do_the_same() {
    try_all(1500, programs::calculation);
}

#[test]
fn accesses_and_jumps_do_the_same() {
    try_all(3000, programs::mixed);
}

#[test]
fn noise_does_the_same() {
    try_all(1500, programs::noise);
}
