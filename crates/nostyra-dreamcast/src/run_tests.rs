//! Where an instruction lies must not change what it does.

use crate::bus::Bus;
use crate::code::PAGE;
use crate::cpu::{fpscr, Cpu};
use crate::decode::SERVICE;
use crate::memory::MemoryBox;
use crate::run::run;

const RAM_AT: u32 = 0x8C00_0000;
const SLEEP: u16 = 0x001B;
const NOP: u16 = 0x0009;
/// What programs load and store here, behind a register that points to its middle.
const DATA: u32 = 0x10_0000;
const DATA_SIZE: usize = 0x2000;
/// Bytes on both sides of the instruction: as far as a jump goes.
const AROUND: usize = 0x1200;
/// Longer than one instruction and the way to the next SLEEP, but not much.
const TIME: u64 = 400;

struct Trial {
    memory: MemoryBox,
    bus: Bus,
}

impl Trial {
    fn new() -> Self {
        Self {
            memory: MemoryBox::new(),
            bus: Bus::new(),
        }
    }

    /// Runs `opcode` as instruction number `at`, NOP behind it and SLEEP everywhere else.
    /// Gives all registers, the data and the time.
    fn run(&mut self, opcode: u16, at: usize, flags: u32) -> (Vec<u32>, u64) {
        let base = at * 2 - AROUND;
        let mut parts = self.memory.parts();
        for i in 0..AROUND {
            parts.write((base + 2 * i) as u32, &SLEEP.to_le_bytes());
        }
        parts.write(at as u32 * 2, &opcode.to_le_bytes());
        parts.write(at as u32 * 2 + 2, &NOP.to_le_bytes());
        let data: Vec<u8> = (0..DATA_SIZE).map(|i| ((i * 37) >> 3) as u8).collect();
        parts.write(DATA, &data);

        let mut cpu = Cpu::new();
        for (i, register) in cpu.r.iter_mut().enumerate() {
            *register = RAM_AT + DATA + DATA_SIZE as u32 / 2 + 8 * i as u32;
        }
        cpu.r[0] = 8;
        for (i, register) in cpu.f.iter_mut().enumerate() {
            *register = (i as f32 * 0.75 - 7.0).to_bits();
        }
        cpu.gbr = cpu.r[9];
        cpu.vbr = RAM_AT + DATA;
        cpu.pr = cpu.r[10];
        cpu.spc = cpu.r[11];
        cpu.ssr = cpu.sr;
        (cpu.mach, cpu.macl, cpu.fpul) = (3, 5, 0x1234);
        cpu.t = flags & 1;
        if flags & 2 != 0 {
            cpu.fpscr |= fpscr::PAIRS;
        }
        if flags & 4 != 0 {
            cpu.fpscr |= fpscr::DOUBLE;
        }
        cpu.pc = RAM_AT + at as u32 * 2;
        let mut clock = 0;
        self.bus.next_event = TIME;
        run(&mut cpu, self.memory.parts(), &mut self.bus, &mut clock);

        let mut all = vec![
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
            cpu.pc,
            cpu.sleeps.into(),
            cpu.expevt,
            cpu.tra,
        ];
        all.extend(
            cpu.r
                .iter()
                .chain(&cpu.other_bank)
                .chain(&cpu.f)
                .chain(&cpu.queues),
        );
        let mut left = vec![0; DATA_SIZE];
        self.memory.parts().read(DATA, &mut left);
        all.extend(
            left.as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| u32::from_le_bytes(*bytes)),
        );
        (all, clock)
    }
}

/// Every instruction in the last and the first place of a page does what it does in the
/// middle, in the same time.
#[test]
fn instructions_do_the_same_everywhere_on_a_page() {
    let mut trial = Trial::new();
    // BT, BF and what changes SR come in full, of the others every seventh: that is all kinds,
    // with many registers.
    let is_chosen = |opcode: u16| {
        let is_branch = opcode >> 12 == 8 && opcode >> 8 & 9 == 9;
        let is_status = matches!(opcode & 0xF0FF, 0x400E | 0x4007);
        is_branch || is_status || opcode.is_multiple_of(7)
    };
    for opcode in (0..=u16::MAX).filter(|&opcode| opcode != SERVICE && is_chosen(opcode)) {
        let modes = (u32::from(opcode) / 3) & 6;
        for (flags, place) in [(modes, PAGE - 1), (modes | 1, PAGE - 1), (modes | 1, 0)] {
            // The same address modulo 4.
            let middle = 9 * PAGE + (place + PAGE / 2) % PAGE;
            let (expected, time) = trial.run(opcode, middle, flags);
            let edge = 20 * PAGE + place;
            let (found, found_time) = trial.run(opcode, edge, flags);
            // What depends on the address of the instruction moves with it.
            let shift = (edge - middle) as u32 * 2;
            let is_same = expected
                .iter()
                .zip(&found)
                .all(|(a, b)| a == b || a.wrapping_add(shift) == *b);
            assert!(
                is_same && time == found_time,
                "{opcode:04X} at {place:X}, flags {flags}: {:X?} in {time}, {:X?} in {found_time}",
                &expected[..32],
                &found[..32]
            );
        }
    }
}

/// Memory full of jumps that are not taken never ends, but events must come through.
#[test]
fn events_are_seen_between_jumps_that_are_not_taken() {
    let mut trial = Trial::new();
    for (opcode, t) in [(0x8900_u16, 0), (0x8B00, 1)] {
        let mut parts = trial.memory.parts();
        parts.ram.as_chunks_mut::<2>().0.fill(opcode.to_le_bytes());
        parts.forget_everything();
        let mut cpu = Cpu::new();
        (cpu.pc, cpu.t) = (RAM_AT, t);
        let mut clock = 0;
        trial.bus.next_event = 10_000;
        run(&mut cpu, trial.memory.parts(), &mut trial.bus, &mut clock);
        // At the end of the page at the latest.
        assert!(
            (10_000..10_000 + 2 * PAGE as u64 + 2).contains(&clock),
            "{clock}"
        );
    }
}

/// Instructions go on to the next one's function. Those have to be jumps and not calls, or else
/// a program that never waits fills the stack.
#[test]
fn long_programs_need_no_stack() {
    let run = || {
        let mut trial = Trial::new();
        // dt r1; bt to the end; jmp @r2; add #1, r3; sleep.
        let program = [0x4110_u16, 0x8902, 0x422B, 0x7301, NOP, SLEEP].map(u16::to_le_bytes);
        trial.memory.parts().write(0x1_0000, program.as_flattened());
        let mut cpu = Cpu::new();
        cpu.pc = RAM_AT + 0x1_0000;
        (cpu.r[1], cpu.r[2], cpu.r[3]) = (3_000_000, cpu.pc, 0);
        trial.bus.next_event = u64::MAX;
        let mut clock = 0;
        run(&mut cpu, trial.memory.parts(), &mut trial.bus, &mut clock);
        assert_eq!((cpu.r[1], cpu.r[3], cpu.sleeps), (0, 2_999_999, true));
    };
    let small = std::thread::Builder::new().stack_size(1 << 20);
    small.spawn(run).unwrap().join().unwrap();
}

/// A pair of numbers that is stored over the program itself takes the time that it takes
/// anywhere else.
#[test]
fn a_pair_over_the_program_takes_its_time_once() {
    let mut trial = Trial::new();
    let mut time = |goal: u32| {
        // FMOV DR2,@R1, then NOP up to SLEEP. The numbers are two NOP each.
        let mut parts = trial.memory.parts();
        let mut program = [NOP; 64];
        (program[0], program[63]) = (0xF12A, SLEEP);
        parts.write(0x1_0000, program.map(u16::to_le_bytes).as_flattened());
        parts.forget_everything();
        let mut cpu = Cpu::new();
        cpu.fpscr |= fpscr::PAIRS;
        (cpu.pc, cpu.r[1]) = (RAM_AT + 0x1_0000, RAM_AT + goal);
        (cpu.f[2], cpu.f[3]) = (0x0009_0009, 0x0009_0009);
        trial.bus.next_event = u64::MAX;
        let mut clock = 0;
        run(&mut cpu, trial.memory.parts(), &mut trial.bus, &mut clock);
        assert!(cpu.sleeps);
        clock
    };
    assert_eq!(time(0x1_0020), time(0x2_0000));
}
