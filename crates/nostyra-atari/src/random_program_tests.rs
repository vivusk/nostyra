//! Programs of random instructions, mostly on addresses where something happens. Unlike those
//! of `fuzz_tests` they end up anywhere: in loops, on the stack, in the middle of others.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::fuzz_tests::{
    cartridge_with, each_cart, rom_size, run_every_loop, state, Random, CARTS,
};
use crate::libretro_core::Console;
use crate::test_programs::ALL;

const FRAMES: usize = 40;

fn address(random: &mut Random, is_7800: bool) -> u16 {
    let low = random.next() as u16;
    match random.next() % 12 {
        0..=3 => low & 0x3F,
        4 => 0x280 | low & 0x1F,
        5 => 0xFFE0 | low & 0x1F,
        6 => 0xF000 | low & 0xFFF,
        7 if is_7800 => 0x1800 | low & 0xFFF,
        7 => 0x1000 | low & 0xFF,
        8 => 0x100 | low & 0xFF,
        9 => 0x80 | low & 0x7F,
        _ => low,
    }
}

fn instruction(random: &mut Random, is_7800: bool) -> Vec<u8> {
    let kind = random.next() % 16;
    let [low, high] = address(random, is_7800).to_le_bytes();
    let byte = random.next() as u8;
    let mut one_of = |opcodes: &[u8]| opcodes[random.next() as usize % opcodes.len()];
    match kind {
        0..=2 => vec![0xA9, byte],
        3..=5 => vec![0x85, low & 0x3F],
        6 => vec![one_of(&[0x8D, 0xEE, 0xCE, 0x9D, 0x99, 0x0E]), low, high],
        7 => vec![one_of(&[0xAD, 0xBD, 0x2C, 0xB9]), low, high],
        8 => vec![one_of(&[0xA2, 0xA0]), byte],
        // Branches go a little forward or back.
        9 => {
            let to = if byte & 0x80 != 0 {
                byte | 0xE0
            } else {
                byte % 24
            };
            vec![one_of(&[0x10, 0x30, 0xD0, 0xF0, 0x90, 0xB0]), to]
        }
        10 => vec![one_of(&[0xE8, 0xC8, 0xCA, 0x88, 0x48, 0x68, 0x9A, 0xBA])],
        11 => vec![one_of(&[0xE6, 0xC6, 0x95, 0xB5, 0x06]), low],
        12 => vec![0x85, if is_7800 { 0x24 } else { 0x02 }],
        13 => vec![0x20, low, 0xF0 | high & 0xF],
        14 => vec![one_of(&[0x60, 0x40, 0x00, 0x18, 0x38, 0xF8])],
        // Any other but those that stop the processor for good.
        _ if byte & 0x0F == 2 => vec![0xEA],
        _ => vec![byte],
    }
}

fn program(size: usize, random: &mut Random, is_7800: bool) -> Vec<u8> {
    let mut rom = Vec::with_capacity(size + 3);
    while rom.len() < size {
        rom.extend(instruction(random, is_7800));
    }
    rom.truncate(size);
    // Every part that can be switched has vectors.
    for part in rom.as_chunks_mut::<0x400>().0 {
        for vector in part[0x3FA..].as_chunks_mut::<2>().0 {
            *vector = [random.next() as u8, 0xF0 | random.next() as u8 & 0xF];
        }
    }
    rom
}

/// The same program four times: with everything, with pictures and sound left out here and
/// there, with every loop run, and from a state in every frame.
#[test]
fn random_programs_run_the_same_in_every_way() {
    each_cart(4, |index, name, random| {
        let rom = program(rom_size(index), random, index >= CARTS.len());
        let new = || cartridge_with(index, &rom);
        let (mut full, mut lazy, mut slow, mut loaded) = (new(), new(), new(), new());
        run_every_loop(&mut slow);
        for frame in 0..FRAMES {
            let mut input = Input::NONE;
            input.pads = std::array::from_fn(|_| random.next() as u16);
            let some = Outputs {
                video: random.next() & 1 == 0,
                audio: random.next() & 1 == 0,
            };
            let step = |console: &mut Console, outputs| {
                console.audio().clear();
                console.step(&input, outputs);
                state(console)
            };
            let saved = step(&mut full, ALL);
            assert!(step(&mut lazy, some) == saved, "{name}, frame {frame}");
            for other in [&mut slow, &mut loaded] {
                assert!(step(other, ALL) == saved, "{name}, frame {frame}");
                assert!(full.audio() == other.audio(), "{name}, frame {frame}");
                let same = full.picture().pixels == other.picture().pixels;
                assert!(same, "{name}, frame {frame}");
            }
            assert!(loaded.load_state(&saved));
            assert!(state(&mut loaded) == saved, "{name}, frame {frame}");
        }
    });
}
