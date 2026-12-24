//! Loops that wait, skipped and not. The states have to be the same in every frame.

use crate::console::Console;
use crate::test_programs::{bare_console, for_each_seed, noisy_console, state, stir, Random};

const CODE: u32 = 0x8001_0000;
const VARIABLES: u32 = 0x8002_0000;

/// Runs a program twice, once with every round. Returns how often blocks ran in both.
fn compare(what: &str, program: &[u32], frames: u32) -> [u64; 2] {
    let mut consoles = [true, false].map(|skips| {
        let mut console = bare_console();
        for (i, &opcode) in program.iter().enumerate() {
            console.poke32(CODE + 4 * i as u32, opcode);
        }
        // The handler counts pictures in a variable.
        for (i, opcode) in [
            0x3C1A_8002, // lui k0, 0x8002
            0x8F5B_0000, // lw k1, 0(k0)
            0x0000_0000,
            0x277B_0001, // addiu k1, 1
            0xAF5B_0000, // sw k1, 0(k0)
            0x3C1A_1F80, // lui k0, 0x1F80
            0xAF40_1070, // sw zero, 0x1070(k0)
            0x401A_7000, // mfc0 k0, epc
            0x0000_0000,
            0x0340_0008, // jr k0
            0x4200_0010, // rfe
        ]
        .into_iter()
        .enumerate()
        {
            console.poke32(0x8000_0080 + 4 * i as u32, opcode);
        }
        console.cpu.r[16] = VARIABLES;
        console.cpu.r[29] = 0x801F_FF00;
        console.cpu.pc = CODE;
        console.code.cache_control = 0x800;
        console.interrupts.mask = 1;
        console.write_cop0(12, 0x401);
        console.schedule();
        console.waiting.is_off = !skips;
        console
    });
    for frame in 0..frames {
        let [a, b] = &mut consoles;
        a.run_frame();
        b.run_frame();
        assert_eq!(a.clock, b.clock, "{what}, frame {frame}");
        assert_eq!(a.cpu.r[..32], b.cpu.r[..32], "{what}, frame {frame}");
        assert!(state(a) == state(b), "{what}, frame {frame}");
    }
    consoles.map(|console| console.waiting.rounds)
}

/// addiu, lw, sw, bne: `imm` without a sign.
fn addiu(to: u32, from: u32, imm: i32) -> u32 {
    9 << 26 | from << 21 | to << 16 | imm as u32 & 0xFFFF
}
fn lw(to: u32, base: u32, offset: u32) -> u32 {
    0x23 << 26 | base << 21 | to << 16 | offset
}
const fn sw(from: u32, base: u32, offset: u32) -> u32 {
    0x2B << 26 | base << 21 | from << 16 | offset
}
fn beq(a: u32, b: u32, words: i32) -> u32 {
    4 << 26 | a << 21 | b << 16 | words as u32 & 0xFFFF
}
fn bne(a: u32, b: u32, words: i32) -> u32 {
    beq(a, b, words) | 1 << 26
}
const NOP: u32 = 0;
/// Endless, and changes something in every round: the end of a test program.
const STOP: [u32; 4] = [0x0275_9821, sw(19, 16, 0x40), 0x1000_FFFD, 0x26B5_0003];

#[test]
fn waiting_loops_end_as_they_would_have() {
    // Until the picture count changes, as in the library that most games use: a counter on
    // the stack runs down meanwhile.
    let with_counter = |timeout: i32| {
        vec![
            lw(4, 16, 0),
            addiu(3, 0, -1),
            addiu(2, 0, timeout),
            0x0002_1300, // sll v0, 12
            sw(2, 29, 0x10),
            // The loop.
            lw(2, 29, 0x10),
            NOP,
            addiu(2, 2, -1),
            sw(2, 29, 0x10),
            lw(2, 29, 0x10),
            NOP,
            beq(2, 3, 5),
            NOP,
            lw(2, 16, 0),
            NOP,
            beq(2, 4, -11),
            NOP,
            sw(2, 16, 4),
            // Again.
            0x0800_4000,
            addiu(20, 20, 1),
        ]
    };
    let [skipped, all] = compare("counter in memory", &with_counter(0x100), 4);
    assert!(skipped * 20 < all, "{skipped} of {all} rounds");
    // The counter ends before the picture does, at every distance from the end.
    for timeout in 1..20 {
        compare("early end", &with_counter(timeout), 2);
    }

    // Registers that count up and down, by different steps, with each kind of comparison.
    for_each_seed(|seed| {
        let mut random = Random(seed + 77);
        for _ in 0..40 {
            let step = [1, -1, 2, -3, 7, 0x100, -0x1000][random.below(7) as usize];
            let end = random.next();
            let start = end.wrapping_sub((step as u32).wrapping_mul(random.below(30_000)));
            // Now and then it goes past the end without meeting it.
            let start = start.wrapping_add(random.below(5) / 4);
            let test = [
                0x0109_502A, // slt t2, t0, t1
                0x0128_502A, // slt t2, t1, t0
                0x0109_502B, // sltu t2, t0, t1
                0x0128_502B, // sltu t2, t1, t0
                0x0109_5023, // subu t2, t0, t1
                0x2D0A_7FFF, // sltiu t2, t0, 0x7FFF
                0x290A_8000, // slti t2, t0, -0x8000
                0x0100_5025, // or t2, t0, zero
            ][random.below(8) as usize];
            let branch = [
                beq(10, 0, -5),
                bne(10, 0, -5),
                0x1D40_FFFB, // bgtz t2
                0x1940_FFFB, // blez t2
                0x0540_FFFB, // bltz t2
                0x0541_FFFB, // bgez t2
            ][random.below(6) as usize];
            let mut program = vec![
                0x3C08_0000 | start >> 16,
                0x3508_0000 | start & 0xFFFF,
                0x3C09_0000 | end >> 16,
                0x3529_0000 | end & 0xFFFF,
                // The loop.
                addiu(8, 8, step),
                [NOP, addiu(11, 11, 5), sw(11, 16, 8), 0xA200_000D][random.below(4) as usize],
                test,
                [NOP, sw(8, 16, 12)][random.below(2) as usize],
                branch,
                [NOP, lw(12, 16, 0), addiu(13, 13, -2)][random.below(3) as usize],
            ];
            program.extend(STOP);
            compare(&format!("seed {seed}, {program:X?}"), &program, 2);
        }
    });
}

#[test]
fn rounds_with_calls_are_skipped() {
    // Calls a function that reads the count and the interrupt registers, forever.
    let program = [
        0x0C00_4006, // jal
        NOP,
        0x1040_FFFD, // beq v0, zero
        addiu(9, 9, 1),
        STOP[0],
        STOP[1],
        // The function.
        0x3C08_1F80, // lui t0, 0x1F80
        lw(8, 8, 0x1070),
        0x8602_0002, // lh v0, 2(s0)
        0x0100_5021, // addu t2, t0, zero
        0x03E0_0008, // jr ra
        0x9203_0001, // lbu v1, 1(s0)
    ];
    let [skipped, all] = compare("calls", &program, 4);
    assert!(skipped * 20 < all, "{skipped} of {all} rounds");
}

#[test]
fn loops_that_do_something_run_to_the_end() {
    // Fills memory, copies, and adds up.
    let program = [
        0x3C08_8010, // lui t0, 0x8010
        addiu(9, 0, 0x4000),
        sw(9, 8, 0),
        addiu(9, 9, -1),
        lw(10, 8, 0),
        addiu(8, 8, 4),
        0x016A_5821, // addu t3, t3, t2
        bne(9, 0, -6),
        sw(11, 16, 0x20),
        0x1000_FFF6, // b
        NOP,
    ];
    let [skipped, all] = compare("work", &program, 3);
    assert_eq!(skipped, all);
}

#[test]
fn random_programs_do_the_same_with_every_round() {
    for_each_seed(|seed| {
        let consoles: &mut [Console; 2] = &mut [noisy_console(seed), noisy_console(seed)];
        consoles[1].waiting.is_off = true;
        for frame in 0..40 {
            for console in &mut *consoles {
                stir(console, &mut Random(seed * 1000 + frame));
                console.run_frame();
            }
            let [a, b] = &mut *consoles;
            assert!(state(a) == state(b), "seed {seed}, frame {frame}");
        }
    });
}

/// Counts in memory, and loads the counter in the slot of the jump back: the load is still on
/// its way when the next round starts. The first way to the start is another jump back,
/// without a load.
fn counting_loop(random: &mut Random) -> Vec<u32> {
    const HEAD: i32 = 2;
    let counter = 8 + random.below(5);
    let at = 4 * random.below(5);
    let step = [1, -1, 3, -1][random.below(4) as usize];
    let start = (step as u32)
        .wrapping_neg()
        .wrapping_mul(1 + random.below(30_000));
    let mut parts = vec![
        vec![addiu(counter, counter, step)],
        vec![sw(counter, 16, at)],
    ];
    for _ in 0..random.below(4) {
        let other = 8 + random.below(5);
        let place = 4 * random.below(5);
        let part = [
            vec![NOP],
            vec![lw(other, 16, place)],
            vec![sw(other, 16, place)],
            vec![addiu(other, counter, 5)],
            vec![addiu(other, other, -1)],
            // A load in the slot of a jump within the round.
            vec![beq(0, 0, 3), lw(counter, 16, at), NOP, NOP],
        ][random.below(6) as usize]
            .clone();
        parts.insert(random.below(parts.len() as u32 + 1) as usize, part);
    }
    let mut program = vec![0, NOP];
    program.push([NOP, addiu(23, 23, 1)][random.below(2) as usize]);
    program.extend(parts.concat());
    let back = HEAD - (program.len() as i32 + 1);
    program.push(
        [
            beq(0, 0, back),
            bne(counter, 0, back),
            bne(counter, 0, back),
            beq(0, counter, back) & 0xFC00_FFFF | 1 << 26 | counter << 21, // bltz
            beq(0, counter, back) & 0xFC00_FFFF | 1 << 26 | counter << 21 | 1 << 16, // bgez
        ][random.below(5) as usize],
    );
    program.push(lw(counter, 16, at));
    // How often the loop ended, a new start, and the jump back to it.
    let enter = program.len() as u32;
    program.extend([
        addiu(21, 21, 1),
        0x3C00_0000 | counter << 16 | start >> 16,
        0x3400_0000 | counter << 21 | counter << 16 | start & 0xFFFF,
        sw(counter, 16, at),
        0x0800_4000 + HEAD as u32,
        NOP,
    ]);
    program[0] = 0x0800_4000 + enter;
    program
}

#[test]
fn counters_on_their_way_are_not_left_behind() {
    // As simple as it gets.
    let program = [
        0x0800_4007, // j enter
        NOP,
        NOP,
        addiu(8, 8, -1),
        sw(8, 16, 4),
        bne(8, 0, -4),
        lw(8, 16, 4),
        addiu(21, 21, 1),
        addiu(8, 0, 0x7000),
        sw(8, 16, 4),
        0x0800_4002, // j
        NOP,
    ];
    compare("counter in the slot", &program, 4);
    for_each_seed(|seed| {
        let mut random = Random(seed * 101 + 9);
        for _ in 0..100 {
            let program = counting_loop(&mut random);
            compare(&format!("seed {seed}, {program:X?}"), &program, 2);
        }
    });
}
