//! Transfers, the time of the GPU, and what states keep of both.

use nostyra_core_kit::SavedState;

use crate::dma::{channel, NEVER};
use crate::interrupts::line;
use crate::test_programs::{bare_console, for_each_seed, noisy_console, state, Random};

/// Any address outside of memory ends a list, and every end tells the program.
#[test]
fn every_end_mark_of_a_list_requests_the_interrupt() {
    for mark in [0xFF_FFFF, 0x80_0000] {
        let mut console = bare_console();
        console.poke32(0x8002_0000, mark);
        let now = console.clock;
        for (address, value) in [
            (0x1F80_10F0, 0x0888_8888),
            (0x1F80_10F4, 1 << 23 | 1 << 18),
            (0x1F80_1814, 0x0400_0002),
            (0x1F80_10A0, 0x2_0000),
            (0x1F80_10A8, 0x0100_0401),
        ] {
            console.write_io(address, value, 4, now);
        }
        console.clock += 1000;
        console.catch_up(console.clock);
        assert_eq!(console.read_dma(0x1F80_10A8) & 1 << 24, 0);
        let requested = console.interrupts.status >> line::DMA & 1;
        assert_eq!(requested, 1, "{mark:x}");
        // A second one only after the first was dealt with.
        console.interrupts.status = 0;
        let flags = console.read_dma(0x1F80_10F4);
        console.write_io(0x1F80_10F4, flags & 0xFF_0000 | 0x7F00_0000, 4, now + 1000);
        console.write_io(0x1F80_10A0, 0x2_0000, 4, now + 1000);
        console.write_io(0x1F80_10A8, 0x0100_0401, 4, now + 1000);
        console.clock += 1000;
        console.catch_up(console.clock);
        assert_eq!(console.interrupts.status >> line::DMA & 1, 1, "{mark:x}");
    }
}

#[test]
fn a_list_waits_for_the_gpu_in_a_state_too() {
    let mut console = bare_console();
    console.poke32(0x8000_1000, 2 << 26 | 0x400);
    console.poke32(0x8000_1004, 0);
    console.cpu.pc = 0x8000_1000;
    // As much work as fits into one block: large rectangles, one after the other.
    for i in 0..0x5555 {
        for (at, word) in [0x0200_0000, 0, 0x01FF_03FF].into_iter().enumerate() {
            console.poke32(0x8010_0000 + 12 * i + 4 * at as u32, word);
        }
    }
    console.poke32(0x8002_0000, 0xFF_FFFF);
    let now = console.clock;
    console.write_io(0x1F80_10F0, 0x0888_8888, 4, now);
    console.write_io(0x1F80_1814, 0x0400_0002, 4, now);
    for _ in 0..12 {
        let now = console.clock;
        console.write_io(0x1F80_10A0, 0x10_0000, 4, now);
        console.write_io(0x1F80_10A4, 0xFFFF, 4, now);
        console.write_io(0x1F80_10A8, 0x1100_0001, 4, now);
    }
    let now = console.clock;
    console.write_io(0x1F80_10A0, 0x2_0000, 4, now);
    console.write_io(0x1F80_10A8, 0x0100_0401, 4, now);
    console.run_frame();
    let saved = state(&mut console);
    let mut other = bare_console();
    assert!(other.load_state(&saved));
    let due = console.dma.channels[channel::GPU].due;
    assert_ne!(due, NEVER);
    assert_eq!(due, other.dma.channels[channel::GPU].due);
    assert!(state(&mut other) == saved);
}

/// A loop that draws without looking whether the GPU keeps up cannot make a frame take
/// forever.
#[test]
fn the_processor_waits_for_a_gpu_with_too_much_work() {
    let mut console = bare_console();
    console.write_gpu([0xE300_0000, 0xE407_FFFF, 0xE100_0400], 0);
    let code = [
        0xAD09_1810, // sw t1, 0x1810(t0)
        0xAD0A_1810,
        0xAD0B_1810,
        0xAD0C_1810,
        0xAD0D_1810,
        0x0800_4000, // j back
        0,
    ];
    for (i, opcode) in code.into_iter().enumerate() {
        console.poke32(0x8001_0000 + 4 * i as u32, opcode);
    }
    console.cpu.r[8] = 0x1F80_0000;
    // A quad over all of video memory, half transparent.
    console.cpu.r[9..14].copy_from_slice(&[0x2A12_3456, 0, 1023, 511 << 16, 511 << 16 | 1023]);
    console.cpu.pc = 0x8001_0000;
    for _ in 0..100 {
        console.run_one_block();
    }
    // Each quad takes about as long as a picture.
    assert!(console.clock > 90 * 250_000, "{}", console.clock);
}

/// `gpu/bandwidth` of ps1-tests on a real console: 2530 ms for quads with a texture of 15
/// bits, where rectangles of the same size with one of 4 bits take 959.
#[test]
fn textures_with_many_bits_take_longer() {
    let time = |words: &[u32]| {
        let mut console = bare_console();
        console.write_gpu([0xE300_0000, 0xE407_FFFF, 0xE100_0400], 0);
        console.write_gpu(words.iter().copied(), 0);
        console.gpu.busy_until()
    };
    let rectangle = time(&[0x6400_0000, 0, 0, 256 << 16 | 256]);
    let quad = time(&[
        0x2C00_0000,
        0,
        0,
        256,
        0x0100_00FF,
        256 << 16,
        0xFF00,
        256 << 16 | 256,
        0xFFFF,
    ]);
    let ratio = quad as f64 / rectangle as f64;
    assert!((2.5..2.8).contains(&ratio), "{ratio}");
}

/// Devices with settings that make no sense. Loading a state changes nothing in it, so that
/// two consoles that exchange states can compare them byte for byte.
#[test]
fn a_loaded_state_is_saved_the_same_again() {
    for_each_seed(|seed| {
        let mut console = noisy_console(seed);
        let mut other = noisy_console(seed);
        for frame in 0..8 {
            for console in [&mut console, &mut other] {
                let mut random = Random(seed * 1009 + frame);
                for _ in 0..60 {
                    use_wildly(console, &mut random);
                }
                console.run_frame();
            }
            let saved = state(&mut other);
            other.code.forget_all();
            assert!(other.load_state(&saved));
            for (name, state) in [
                ("loaded", state(&mut other)),
                ("not loaded", state(&mut console)),
            ] {
                let differs = state.iter().zip(&saved).position(|(a, b)| a != b);
                assert_eq!(differs, None, "seed {seed}, frame {frame}, {name}");
            }
        }
    });
}

fn use_wildly(console: &mut crate::console::Console, random: &mut Random) {
    let now = console.clock;
    let r = random.next();
    match random.below(6) {
        0 => {
            let command = [4, 5, 6, 7, 8, 9, 0, 1, 0x10][random.below(9) as usize];
            console.write_gpu_control(command << 24 | r & 0xFF_FFFF, now);
        }
        1 | 2 => {
            let command = [
                0x02, 0x20, 0x30, 0x40, 0x48, 0x50, 0x58, 0x60, 0x80, 0xA0, 0xC0, 0xE1, 0xE2, 0xE3,
                0xE4, 0xE5, 0xE6,
            ][random.below(17) as usize];
            let words = 1 + random.below(12);
            console.write_gpu([command << 24 | r & 0x0FFF_FFFF], now);
            for _ in 0..words {
                console.write_gpu([random.next()], now);
            }
        }
        3 => console.write_io(0x1F80_1100 + 4 * random.below(12), r, 4, now),
        4 => console.write_io(0x1F80_1080 + 4 * random.below(28), r, 4, now),
        _ => {
            let timer = 0x1F80_1104 + 16 * random.below(3);
            console.write_io(timer, r & 0x3FF | 0x51, 4, now);
        }
    }
}
