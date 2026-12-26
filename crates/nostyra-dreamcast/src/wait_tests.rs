//! Skipping rounds of a loop must not change anything.

use crate::bus::Bus;
use crate::cpu::Cpu;
use crate::memory::MemoryBox;
use crate::run::run;

const CODE: u32 = 0x8C01_0000;
const DATA: u32 = 0x8C02_0000;
const STACK: u32 = 0x8C03_0000;
const TIMER: u32 = 0xFFD8_000C;

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32 % limit
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u32) as usize]
    }
}

/// Everything that a program could see, and the time that was skipped.
struct End {
    seen: Vec<u32>,
    clock: u64,
    skipped: u64,
}

/// Runs a program until the clock comes to `end`, with an event now and then.
fn play(program: &[u16], end: u64, skips: bool, prepare: impl Fn(&mut Cpu, &mut [u32])) -> End {
    let mut memory = MemoryBox::new();
    let mut bus = Bus::new();
    bus.watch.is_off = !skips;
    let mut data = [0_u32; 64];
    let mut cpu = Cpu::new();
    cpu.pc = CODE;
    cpu.r[15] = STACK;
    prepare(&mut cpu, &mut data);
    let mut parts = memory.parts();
    for (i, opcode) in program.iter().enumerate() {
        parts.write(CODE + 2 * i as u32, &opcode.to_le_bytes());
    }
    for (i, word) in data.iter().enumerate() {
        parts.write32(DATA + 4 * i as u32, *word);
    }
    // The first timer runs with 12.5 MHz and has far to go.
    bus.write(memory.parts(), 0xFFD8_000C, 4, 0x7FFF_FFFF);
    bus.write(memory.parts(), 0xFFD8_0004, 1, 1);
    let mut clock = 0;
    let mut seen = Vec::new();
    let mut event_at = 0;
    loop {
        // Something happens at odd times, and changes a word that the program may wait for.
        // The program can also ask to look at events by itself.
        if clock < event_at {
            bus.next_event = event_at;
            run(&mut cpu, memory.parts(), &mut bus, &mut clock);
            continue;
        }
        if clock >= end {
            break;
        }
        event_at = clock + 40_000 + clock % 7_001;
        seen.push(clock as u32);
        let word = memory.parts().read32(DATA + 0x80);
        memory.parts().write32(DATA + 0x80, word.wrapping_add(1));
        seen.extend(cpu.r);
        seen.extend([cpu.status(), cpu.pr, cpu.mach, cpu.macl, cpu.pc]);
        let parts = memory.parts();
        seen.extend((0..64).map(|i| parts.read32(DATA + 4 * i)));
        seen.extend((1..64).map(|i| parts.read32(STACK - 4 * i)));
    }
    End {
        seen,
        clock,
        skipped: bus.profile.waiting,
    }
}

/// Gives the part of the time that was skipped.
fn check(name: &str, program: &[u16], end: u64, prepare: impl Fn(&mut Cpu, &mut [u32])) -> f64 {
    let skipping = play(program, end, true, &prepare);
    let running = play(program, end, false, &prepare);
    assert_eq!(running.skipped, 0);
    assert_eq!(skipping.clock, running.clock, "{name}");
    let differs = skipping
        .seen
        .iter()
        .zip(&running.seen)
        .position(|(a, b)| a != b);
    assert_eq!(differs, None, "{name}");
    skipping.skipped as f64 / skipping.clock as f64
}

const NOP: u16 = 0x0009;
const RTS: u16 = 0x000B;

#[test]
fn loops_that_only_wait_are_skipped() {
    let prepare = |cpu: &mut Cpu, data: &mut [u32]| {
        cpu.r[8] = DATA;
        cpu.r[9] = CODE + 0x40;
        cpu.r[10] = TIMER;
        cpu.r[11] = 0x7000_0000;
        cpu.r[12] = 100;
        cpu.r[13] = DATA + 0x80;
        data[0] = 5_000_000;
    };
    // A function that keeps R14 and PR on the stack.
    let with_function = |body: &[u16], function: &[u16]| {
        let mut program = body.to_vec();
        program.resize(0x20, NOP);
        program.extend(function);
        program
    };
    let quiet = [0x2FE6, 0x4F22, 0xEE07, 0x6EF6, 0x4F26, RTS, NOP];
    // Pops in the other order than it pushes, or R14 would hold PR.
    let function = [quiet[0], quiet[1], quiet[2], quiet[4], RTS, quiet[3]];
    let cases: [(&str, Vec<u16>, f64); 6] = [
        // mov.l @r13,r0; tst #0,r0 is always true: bt back
        ("a word", vec![0x60D2, 0xC800, 0x89FC], 0.9),
        // jsr @r9; nop; mov.l @r13,r0; tst #0,r0; bt back
        (
            "a function",
            with_function(&[0x490B, NOP, 0x60D2, 0xC800, 0x89FA], &function),
            0.9,
        ),
        // The word at R8 counts down: jsr; nop; mov.l @r8,r2; add #-1,r2; mov.l r2,@r8; tst; bf
        (
            "a counter",
            with_function(
                &[0x490B, NOP, 0x6282, 0x72FF, 0x2822, 0x2228, 0x8BF8],
                &function,
            ),
            0.9,
        ),
        // dt r11; bf back
        ("a register that counts", vec![0x4B10, 0x8BFD], 0.9),
        // mov.l @r10,r0; cmp/hi r11,r0; bt back; then again with a smaller limit
        (
            "the clock",
            vec![0x60A2, 0x30B6, 0x89FC, 0x7BFF, 0xAFFA, NOP],
            0.5,
        ),
        // stc sr,r0; mov r0,r1; or #240,r0; ldc r0,sr; ldc r1,sr; mov.l @r13,r2; bra back
        (
            "the status",
            vec![0x0002, 0x6103, 0xCBF0, 0x400E, 0x410E, 0x62D2, 0xAFF8, NOP],
            0.9,
        ),
    ];
    for (name, program, least) in cases {
        let part = check(name, &program, 2_000_000, prepare);
        assert!(part > least, "{name}: only {part:.2} skipped");
    }
}

/// Divides the time by 100 as compilers do, with the rest and the correction.
#[test]
fn a_clock_that_is_divided_is_understood() {
    let mut program = vec![
        // The start of the loop: r1 = r7 - TCNT, r0 = 100
        0x61A2, 0x6713, 0x31B8, 0x611B, 0xE064, 0x490B, NOP,
        // cmp/hi r0,r12 with the quotient; bt back; then wait on for the next one
        0x3C06, 0x89F6, 0x7C64, 0xAFF4, NOP,
    ];
    program.resize(0x20, NOP);
    // r0 = r1 / r0 + (r1 % r0 << 0): mov #0,r2; mov r0,r4; div0u
    program.extend([0xE200, 0x6403, 0x0019]);
    for _ in 0..32 {
        program.extend([0x4124, 0x3244]);
    }
    // bt over; add r4,r2 | nop: both take the same time only as compilers write it:
    // bf add; mov r2,r0; rts; nop; add: add r2,r0; rts; nop
    program.extend([
        0x8B04, 0x6023, 0x4124, 0x301C, RTS, NOP, 0x302C, 0x4124, 0x301C, RTS, NOP,
    ]);
    let part = check("a division", &program, 2_000_000, |cpu, _| {
        cpu.r[9] = CODE + 0x40;
        cpu.r[10] = TIMER;
        cpu.r[11] = 0x7FFF_FFFF;
        cpu.r[12] = 200;
    });
    assert!(part > 0.3, "only {part:.2} skipped");
}

/// Loops of instructions without sense, which often come round to the same registers.
#[test]
fn random_loops_end_alike() {
    let mut skipped = 0;
    for seed in 0..if cfg!(debug_assertions) { 400 } else { 4000 } {
        let mut random = Random(seed * 0x9E37_79B9 + 7);
        let mut program: Vec<u16> = Vec::new();
        // Only a few registers, so that loops close. R8 to R13 stay as they are.
        let calculations: [u16; 40] = [
            0x6003, 0x300C, 0x3008, 0x7001, 0x70FF, 0x2008, 0x2009, 0x200A, 0x200B, 0x600B, 0x6007,
            0x600C, 0x600D, 0x600E, 0x600F, 0x4000, 0x4001, 0x4008, 0x4009, 0x4018, 0x4019, 0x4024,
            0x4025, 0x4010, 0x4011, 0x4015, 0x3000, 0x3002, 0x3003, 0x3006, 0x3007, 0x0029, 0xE000,
            0xE07F, 0x0007, 0x001A, 0x3005, 0x000A, 0x400D, 0x600A,
        ];
        for _ in 0..1 + random.below(3) {
            // Begins with something that is the same each time.
            program.push(random.pick(&[0x6082, 0x6092, 0x60A2, 0x60D2, 0xE003, 0x6183, NOP]));
            let begin = program.len() - usize::from(random.below(4) != 0);
            for _ in 0..random.below(8) {
                let (n, m) = (random.below(4) as u16, random.below(4) as u16);
                program.push(match random.below(12) {
                    0..=6 => {
                        let opcode = random.pick(&calculations);
                        // Only some have a second register, and none has it elsewhere.
                        let has_m = match opcode >> 12 {
                            0 => opcode & 15 == 7,
                            4 => opcode & 15 == 13,
                            7 | 0xE => false,
                            _ => true,
                        };
                        opcode | n << 8 | if has_m { m << 4 } else { 0 }
                    }
                    // Loads and stores of words and bytes in the data.
                    7 => 0x5080 | n << 8 | random.below(8) as u16,
                    8 => 0x1800 | m << 4 | random.below(8) as u16,
                    9 => 0x8080 | random.below(32) as u16 & 0xF,
                    // The timer, or a word that events change.
                    10 => 0x60A2 | n << 8,
                    _ => 0x60D2 | n << 8,
                });
            }
            let jump: u16 = random.pick(&[0x8900, 0x8B00, 0x8D00, 0x8F00, 0xA000]);
            let distance = begin as i32 - program.len() as i32 - 2;
            let mask = if jump == 0xA000 { 0xFFF } else { 0xFF };
            program.push(jump | distance as u16 & mask);
            program.push(random.pick(&[NOP, 0x7001, 0x6013, 0x72FF]));
        }
        let distance = -(program.len() as i32) - 2;
        program.extend([0xA000 | distance as u16 & 0xFFF, NOP]);
        let start = random.0;
        let part = check(&format!("seed {seed}"), &program, 500_000, |cpu, data| {
            let mut random = Random(start | 1);
            for word in data.iter_mut() {
                *word = random.below(300);
            }
            for register in &mut cpu.r[..8] {
                *register = random.below(1000);
            }
            (cpu.r[8], cpu.r[9], cpu.r[10], cpu.r[13]) = (DATA, DATA + 0x20, TIMER, DATA + 0x80);
            (cpu.r[11], cpu.r[12]) = (0x7FFF_0000, 50);
        });
        skipped += u32::from(part > 0.1);
    }
    assert!(skipped > 100, "only {skipped} loops were skipped");
}

/// A timer decides whether a round clears the flags for divisions, and nothing uses them until
/// the program looks at the whole status later. Rounds may only be skipped if that is right.
#[test]
fn flags_that_only_some_rounds_write_are_not_lost() {
    // Of the many lengths of both ways, some take the same time.
    for (short, long) in (0..6).flat_map(|short| (0..6).map(move |long| (short, long))) {
        // mov.l @r10,r0; tst #64,r0; bf over; div0u; nops; bra on; nop; over: nops
        let mut program = vec![0x60A2, 0xC840, 0x8B00 | (short + 2), 0x0019];
        program.resize(program.len() + usize::from(short), NOP);
        program.extend([0xA000 | long, NOP]);
        program.resize(program.len() + usize::from(long), NOP);
        // Both ways come together at a jump: bra to the next one; nop
        program.extend([0xA000, NOP]);
        // dt r11; bf back
        let back = |program: &[u16]| (program.len() as i32 + 2).wrapping_neg();
        program.push(0x4B10);
        program.push(0x8B00 | back(&program) as u16 & 0xFF);
        // stc sr,r3; add r3,r6; ldc r4,sr; mov r5,r11; bra to the start
        program.extend([0x0302, 0x363C, 0x440E, 0x6B53]);
        program.extend([0xA000 | back(&program) as u16 & 0xFFF, NOP]);
        for rounds in (900..1000).step_by(7) {
            check(&format!("{short} {long}"), &program, 300_000, |cpu, _| {
                cpu.r[10] = TIMER;
                (cpu.r[5], cpu.r[11]) = (rounds, rounds);
                // Privileged, no interrupts, Q is set.
                cpu.r[4] = 0x4000_01F0;
                cpu.set_status(cpu.r[4]);
            });
        }
    }
}
