//! Random programs, each on three machines: as usual, instruction by instruction, and
//! reloaded from its own state after every frame. All three must always hold the same.
//!
//! `NOSTYRA_GB_SEEDS=<n>` tries more programs than the default.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;

use crate::console::Console;
use crate::test_programs::{console, run_frame_slowly, state, Random, START};

const REGISTERS: [u8; 58] = [
    0x00, 0x01, 0x02, 0x04, 0x05, 0x06, 0x07, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x16, 0x17, 0x18,
    0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x30, 0x35, 0x40,
    0x41, 0x42, 0x43, 0x45, 0x46, 0x47, 0x48, 0x4A, 0x4B, 0xFF, 0x4D, 0x4F, 0x51, 0x52, 0x53, 0x54,
    0x55, 0x68, 0x6A, 0x70, 0x40, 0x41, 0x45, 0x43, 0x4B, 0x4A,
];

/// `LDH A,(register)` in a loop until a bit is set, or clear.
fn wait_for_bit(program: &mut Vec<u8>, register: u8, bit: u32, set: bool) {
    let jump = if set { 0x28 } else { 0x20 };
    program.extend([0xF0, register, 0xE6, 1 << bit, jump, 0xFA]);
}

/// The same with `LD A,(address)`.
fn wait_for_byte(program: &mut Vec<u8>, address: u16, bit: u32, set: bool) {
    let [low, high] = address.to_le_bytes();
    let jump = if set { 0x28 } else { 0x20 };
    program.extend([0xFA, low, high, 0xE6, 1 << bit, jump, 0xF9]);
}

fn part(program: &mut Vec<u8>, random: &mut Random, color: bool) {
    let value = random.byte();
    match random.below(16) {
        0..=4 => {
            let register = REGISTERS[random.below(REGISTERS.len() as u32) as usize];
            let value = match register {
                0x40 if random.below(8) != 0 => value | 0x80,
                0x46 => 0xC0,
                0x45 => value % 154,
                0x4A => value % 144,
                0x4B => value % 170,
                0xFF => value & 0x1F,
                // The slowest noise is cut short when a state is loaded.
                0x22 => value & 0x7F,
                _ => value,
            };
            program.extend([0x3E, value, 0xE0, register]);
        }
        5 => {
            let register = [0x44, 0x41, 0x04, 0x05, 0x0F, 0x26][random.below(6) as usize];
            let bits = match register {
                0x41 => 3,
                0x0F => 4,
                _ => 7,
            };
            wait_for_bit(program, register, random.below(bits), true);
        }
        // LD B,value; DEC B; JR NZ.
        6 => program.extend([0x06, value, 0x05, 0x20, 0xFD]),
        // LD BC; DEC BC; LD A,B; OR C; JR NZ.
        7 => program.extend([0x01, value, 0x02, 0x0B, 0x78, 0xB1, 0x20, 0xFB]),
        // LD A,value; LD (video memory),A.
        8 => program.extend([
            0x3E,
            value,
            0xEA,
            random.byte(),
            0x80 + random.below(0x20) as u8,
        ]),
        // Notes DIV, LY and STAT.
        9 | 10 => program.extend([
            0xF0, 0x04, 0x22, 0xF0, 0x44, 0x22, 0xF0, 0x41, 0x22, 0xCB, 0xA4,
        ]),
        // EI, or DI.
        11 => program.push([0xFB, 0xF3, 0xFB][random.below(3) as usize]),
        // EI; HALT, or a change of speed.
        12 if random.below(2) == 0 => program.extend([0xFB, 0x76, 0x00]),
        12 if color && random.below(3) == 0 => program.extend([0x3E, 1, 0xE0, 0x4D, 0x10, 0]),
        12 => {}
        // A byte goes out over the link port while ones come in.
        13 => {
            let speed = if color { value & 2 } else { 0 };
            program.extend([0xAF, 0xE0, 0x01, 0x3E, 0x81 | speed, 0xE0, 0x02]);
            wait_for_bit(program, 0x01, random.below(8), true);
        }
        // Palettes can not be read while drawing: ones, then what is there, a zero.
        14 if color => {
            let register = 0x69 + 2 * random.below(2) as u8;
            let bit = u32::from(value & 7);
            wait_for_bit(program, register, bit, true);
            wait_for_bit(program, register, bit, false);
        }
        // The same for video memory and sprites.
        _ => {
            let address = [0x9000, 0xFE00][random.below(2) as usize];
            wait_for_byte(program, address, u32::from(value & 7), true);
            wait_for_byte(program, address, u32::from(value & 7), false);
        }
    }
}

/// Three equal machines with the program for this seed.
pub fn machines(seed: u32, color: bool) -> [Console; 3] {
    let mut random = Random(seed.wrapping_mul(7919) + 3);
    // LD SP,$DFF0; LD HL,$C000; then in VBlank: zero in both palettes and in OAM.
    let mut program = vec![0x31, 0xF0, 0xDF, 0x21, 0x00, 0xC0];
    program.extend([0xF0, 0x44, 0xFE, 145, 0x20, 0xFA, 0xAF]);
    program.extend([
        0xE0, 0x68, 0xE0, 0x6A, 0xE0, 0x69, 0xE0, 0x6B, 0xEA, 0, 0xFE,
    ]);
    for _ in 0..40 {
        part(&mut program, &mut random, color);
    }
    program.extend([0xC3, START as u8, 1]);
    // PUSH AF; LDH A,(LY); LDH ($90),A; POP AF; RETI.
    let handler: &[u8] = &[0xF5, 0xF0, 0x44, 0xE0, 0x90, 0xF1, 0xD9];
    let mut parts = vec![(START, &program[..])];
    parts.extend([0x40, 0x48, 0x50, 0x58, 0x60].map(|vector| (vector, handler)));
    let kind = [0x00, 0x10, 0x1B][random.below(3) as usize];
    [(); 3].map(|()| console(kind, 3, color, 0x8000, &parts))
}

fn check(seed: u32, color: bool) {
    let [mut usual, mut slow, mut reloaded] = machines(seed, color);
    for console in [&mut usual, &mut slow, &mut reloaded] {
        console.update_clocks(Some(1_766_000_000));
    }
    for frame in 0..10 {
        let buttons = if frame % 4 == 1 { 0xFF } else { 0 };
        usual.set_muted(frame % 2 == 0);
        usual.run_frame(buttons, frame % 3 == 0);
        run_frame_slowly(&mut slow, buttons);
        reloaded.run_frame(buttons, frame % 2 == 0);
        let expected = state(&mut slow);
        for (name, console) in [("shortcuts", &mut usual), ("reloading", &mut reloaded)] {
            let found = state(console);
            assert!(!console.bus.ppu.beam.announced);
            let differs = expected.iter().zip(&found).position(|(a, b)| a != b);
            let place = format!("seed {seed}, color {color}, {name}, frame {frame}");
            assert_eq!(differs, None, "{place}: first different byte");
        }
        assert!(reloaded.load_state(&expected));
    }
}

fn check_all(color: bool) {
    let seeds = std::env::var("NOSTYRA_GB_SEEDS")
        .ok()
        .and_then(|seeds| seeds.parse().ok())
        .unwrap_or(60);
    std::thread::scope(|scope| {
        for first in 0..4 {
            scope.spawn(move || {
                (first..seeds)
                    .step_by(4)
                    .for_each(|seed| check(seed, color))
            });
        }
    });
}

#[test]
fn random_programs_run_the_same_on_the_game_boy() {
    check_all(false);
}

#[test]
fn random_programs_run_the_same_on_the_color() {
    check_all(true);
}
