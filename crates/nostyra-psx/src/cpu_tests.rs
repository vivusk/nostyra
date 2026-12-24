//! The processor in places where programs rarely are: long chains of jumps, the ends of
//! memory, and the border of the BIOS.

use std::sync::Mutex;

use nostyra_core_kit::SavedState;

use crate::console::Console;
use crate::cpu::{cop0, exception};
use crate::memory::Word;
use crate::test_programs::{bare_console, for_each_seed, state, Random};

fn jump(to: u32) -> u32 {
    2 << 26 | (to >> 2 & 0x03FF_FFFF)
}

/// A chain of jumps, each in the slot of the one before, that ends where no code is.
#[test]
fn a_long_chain_of_jumps_ends_in_an_exception() {
    let base = 0x8001_0000;
    let mut console = bare_console();
    for i in 0..64 {
        console.poke32(base + 4 * i, jump(base + 4 * i + 8));
    }
    console.poke32(base + 4 * 62, 0x0100_0008); // jr t0
    console.poke32(base + 4 * 63, jump(0x8001_1000));
    console.cpu.r[8] = 0x4000_0000;
    console.poke32(0x8000_0080, 0x3C0B_1234); // lui t3
    console.poke32(0x8000_0084, jump(0x8000_0084));
    console.poke32(0x8000_0088, 0x256B_0001); // addiu t3, 1
    console.cpu.pc = base;
    console.run_frame();
    assert!(!console.cpu.in_slot);
    assert!(console.cpu.r[11] > 0x1234_0000);

    let saved = state(&mut console);
    let mut other = bare_console();
    assert!(other.load_state(&saved));
    for _ in 0..3 {
        console.run_one_block();
        other.run_one_block();
        assert_eq!(console.cpu.pc, other.cpu.pc);
        assert!(state(&mut console) == state(&mut other));
    }
}

#[test]
fn a_block_can_run_out_of_the_part_that_the_bios_has() {
    for is_plain in [false, true] {
        let mut console = Console::new(false);
        console.is_plain = is_plain;
        for i in 0..4 {
            console.poke32(0x8000_FFF0 + 4 * i, 0x2508_0001); // addiu t0, 1
        }
        // Below the border this would be a call.
        console.poke32(0x8001_0000, 0xFC00_0025);
        console.cpu.pc = 0x8000_FFF0;
        console.cpu.r[4] = 0x61;
        while console.cpu.pc & 0x1_FFFF >= 0xFFF0 {
            console.run_block();
        }
        let cause = console.cpu.cop0[cop0::CAUSE] >> 2 & 31;
        assert_eq!(cause, exception::RESERVED, "plain {is_plain}");
        assert_eq!(console.cpu.cop0[cop0::EPC], 0x8001_0000);
        assert_ne!(console.cpu.r[2], 0x41);
    }
}

/// Memory shows up four times. A call works the same through all of them.
#[test]
fn mirrors_of_the_bios_do_the_same() {
    for order in [[0x8000_1000, 0x8020_1000], [0x8020_1000, 0x8000_1000_u32]] {
        let mut console = Console::new(false);
        // A(39h) does what it always does.
        console.poke32(0x8000_1000, 0xFC00_0025);
        for pc in order {
            console.cpu.pc = pc;
            console.cpu.r[4] = 0x61;
            console.cpu.r[31] = 0x8001_2000;
            console.run_block();
            assert_eq!((console.cpu.pc, console.cpu.r[2]), (0x8001_2000, 0x41));
        }
    }
}

#[test]
fn the_second_half_gigabyte_is_empty() {
    let mut console = bare_console();
    let clock = console.clock;
    for address in [
        0x2000_0000,
        0x2000_1000,
        0x207F_FFFC,
        0x4000_0000,
        0xC000_0000,
    ] {
        let loaded = console.load::<Word>(address, clock);
        assert_eq!(loaded, Err(exception::BUS_DATA), "{address:x}");
        let stored = console.store::<Word>(address, 1, clock);
        assert_eq!(stored, Err(exception::BUS_DATA), "{address:x}");
        assert_eq!(crate::code::code_index(address), None, "{address:x}");
    }
    for address in [0, 0x8000_0000, 0xA000_0000] {
        assert!(console.load::<Word>(address, clock).is_ok(), "{address:x}");
        assert_eq!(crate::code::code_index(address), Some(0));
    }
}

/// More kinds of opcodes than the usual random programs have, and jumps through registers.
fn wild_opcode(random: &mut Random, base: u32, words: u32) -> u32 {
    let r = random.next();
    let place = 8 + random.below(16);
    let near = random.below(64);
    let word = random.below(words);
    let mut one_of = |list: &[u32]| list[random.below(list.len() as u32) as usize];
    let memory = |kind: u32, offset: u32| kind << 26 | place << 21 | r & 0x001F_0000 | offset;
    match one_of(&Vec::from_iter(0..24)) {
        0 => 0x4080_0000 | r & 0x001F_F800, // mtc0, any
        1 => 0x4000_0000 | r & 0x001F_F800, // mfc0, any
        2 => one_of(&[
            0x4200_0010,
            0x4200_0001,
            0x4100_0004,
            0x4101_0002,
            0x4440_0800,
            0x4500_0003,
            0x4900_0003,
            0x4901_0003,
            0x4C00_0000,
        ]),
        3 => 8 | place << 21,
        4 => 9 | place << 21 | r & 0xF800,
        5 => 0x0400_0000 | r & 0x03FF_000F,
        6 => 0x0C00_0000 | ((base >> 2 & 0x03FF_FFFF) + word),
        7..10 => {
            let kind = one_of(&[
                0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x30, 0x31, 0x32, 0x33,
            ]);
            memory(kind, near)
        }
        10..13 => {
            let kind = one_of(&[0x28, 0x29, 0x2A, 0x2B, 0x2E, 0x38, 0x39, 0x3A, 0x3B]);
            memory(kind, near)
        }
        13 => 0xFC00_0000 | r & 0xFFFF,
        14 => 12 + (r & 1),
        15 => 0x3C00_0000 | r & 0x0007_FFFF,
        16 => r,
        17 => 0x4800_0000 | one_of(&[0, 2, 4, 6]) << 21 | r & 0x001F_F800,
        18 => 0x4A00_0000 | r & 0x01FF_FFFF,
        19 => (4 + (r & 3)) << 26 | r & 0x03FF_0000 | r >> 13 & 7,
        20 => 0,
        _ => {
            let function = one_of(&[
                0, 2, 3, 4, 6, 7, 32, 33, 34, 35, 36, 37, 38, 39, 42, 43, 16, 17, 18, 19, 24, 25,
                26, 27,
            ]);
            r & 0x03FF_FFC0 | function
        }
    }
}

/// Starts somewhere in the program, with timers and a transfer over the code under way.
fn start_wild(console: &mut Console, random: &mut Random, base: u32, words: u32) {
    let handler = [
        0x401A_7000,                   // mfc0 k0, epc
        0,                             //
        0x275A_0004,                   // addiu k0, 4
        0x335A_0000 | (4 * words - 4), // andi k0
        0x3C1B_0000 | base >> 16,      // lui k1
        0x377B_0000 | base & 0xFFFF,   // ori k1
        0x035B_D021,                   // addu k0, k1
        0x0340_0008,                   // jr k0
        0x4200_0010,                   // rfe
    ];
    for (i, opcode) in handler.into_iter().enumerate() {
        console.poke32(0x8000_0080 + 4 * i as u32, opcode);
    }
    let physical = base & 0x1FFF_FFFF;
    let starts = [base, base | 0x2000_0000, physical, base + 0x20_0000];
    for (i, start) in starts.into_iter().enumerate() {
        console.cpu.r[8 + i] = start + 4 * random.below(words);
    }
    let places = [
        physical | 0x2000_0000,
        0x8002_0000,
        0x1F80_0000,
        0x1F80_1070,
        0x1F80_10E0,
        0x1F80_1100,
        0x1F80_1110,
        0xFFFE_0130,
        0xBFC0_0000,
        0x1F80_1080,
        base + 2,
        0x4000_0000,
    ];
    console.cpu.r[12..24].copy_from_slice(&places);
    console.write_cop0(12, 0x4000_0401 | random.next() & 0xB000_0000);
    let now = console.clock;
    let mut write = |address, value| console.write_io(address, value, 4, now);
    write(0x1F80_10F0, 0x0888_8888);
    write(0x1F80_10E0, (base & 0x1F_FFFF) + 4 * random.below(words));
    write(0x1F80_10E4, 1 + random.below(64));
    if random.below(3) == 0 {
        write(0x1F80_10E8, 0x1100_0002);
    }
    for timer in 0..3 {
        write(0x1F80_1108 + 0x10 * timer, random.below(0x800));
        write(0x1F80_1104 + 0x10 * timer, random.next() & 0x3FF);
    }
    write(0x1F80_1074, 0x70);
    console.code.cache_control = if random.below(4) == 0 { 0 } else { 0x800 };
    for i in 0..words {
        if random.below(3) == 0 {
            let opcode = wild_opcode(random, base, words);
            console.poke32(base + 4 * i, opcode);
        }
    }
    console.cpu.in_slot = false;
    console.cpu.pending = Default::default();
    console.cpu.pc = starts[random.below(4) as usize] + 4 * random.below(words);
    console.schedule();
}

/// In the middle of memory, at its end, and over the border of the BIOS: decoded blocks do
/// the same as the plain interpreter, and it does not matter what was decoded before.
#[test]
fn wild_programs_run_the_same_in_every_way() {
    const WORDS: u32 = 0x400;
    let found = Mutex::new(Vec::new());
    for_each_seed(|seed| {
        for (base, has_bios) in [
            (0x8001_0000, false),
            (0x801F_F000, false),
            (0x8000_F800, true),
        ] {
            for is_plain in [true, false] {
                let make = || {
                    let mut console = Console::new(false);
                    console.has_own_bios = has_bios;
                    let mut random = Random(seed * 77 + 5);
                    for i in 0..WORDS {
                        let opcode = wild_opcode(&mut random, base, WORDS);
                        console.poke32(base + 4 * i, opcode);
                    }
                    console
                };
                let (mut one, mut other) = (make(), make());
                other.is_plain = is_plain;
                let mut random = Random(seed);
                'rounds: for round in 0..20 {
                    let start = random.next().into();
                    for console in [&mut one, &mut other] {
                        start_wild(console, &mut Random(start), base, WORDS);
                    }
                    for block in 0..300 {
                        if !is_plain && random.below(8) == 0 {
                            other.code.forget_all();
                        }
                        let from = one.cpu.pc;
                        one.run_one_block();
                        other.run_one_block();
                        let [a, b] = [&one, &other].map(|console| {
                            let cpu = &console.cpu;
                            (cpu.pc, console.clock, cpu.cop0, cpu.pending.register)
                        });
                        if a != b || one.cpu.r[..32] != other.cpu.r[..32] {
                            found.lock().unwrap().push(format!(
                                "seed {seed}, base {base:x}, plain {is_plain}, round {round}, \
                                 block {block} from {from:x}: {a:x?} {b:x?}"
                            ));
                            break 'rounds;
                        }
                    }
                }
            }
        }
    });
    let found = found.into_inner().unwrap();
    assert!(found.is_empty(), "{} differ: {found:#?}", found.len());
}
