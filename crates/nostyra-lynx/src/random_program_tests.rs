//! Random programs, each on four machines: as usual, without skipping loops, reloaded from
//! its own state after every frame (sometimes after a look ahead), and left alone until the
//! end. All must hold and play the same.
//!
//! `NOSTYRA_LYNX_SEEDS=<n>` tries more programs than the default.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use nostyra_core_kit::SavedState;

use crate::console::Console;
use crate::test_programs::{console, seeds, state, store, Random, START};

const HANDLER: u16 = 0x0180;
/// Sprite control blocks, their data, and the pictures.
const BLOCKS: u16 = 0x3000;
const DATA: u16 = 0x3800;
const VIDEO: u16 = 0x6000;
const COLLISION: u16 = 0x8000;

/// Not those of the display, nor the serial port's.
const TIMERS: [u8; 5] = [1, 3, 5, 6, 7];

/// `STZ $12`; then `LDA address`, `AND #1 << bit`, and back until it is set, or clear, or an
/// interrupt came.
fn wait_for_bit(program: &mut Vec<u8>, address: u16, bit: u32, set: bool) {
    let [low, high] = address.to_le_bytes();
    let out = if set { 0xD0 } else { 0xF0 };
    program.extend([0x64, 0x12, 0xAD, low, high, 0x29, 1 << bit, out, 4]);
    program.extend([0xA5, 0x12, 0xF0, 0xF5]);
}

/// The same without a way out.
fn wait_for_ever(program: &mut Vec<u8>, address: u16, bit: u32) {
    let [low, high] = address.to_le_bytes();
    program.extend([0xAD, low, high, 0x29, 1 << bit, 0xF0, 0xF9]);
}

fn note(program: &mut Vec<u8>, address: u16) {
    let [low, high] = address.to_le_bytes();
    // LDA address; STA ($20),Y; INY.
    program.extend([0xAD, low, high, 0x91, 0x20, 0xC8]);
}

/// Settings for a timer or, from 8 on, a sound channel's counter.
fn start_timer(program: &mut Vec<u8>, random: &mut Random, index: u8) {
    let (backup, control) = if index < 8 {
        (0xFD00 + 4 * u16::from(index), 1)
    } else {
        (0xFD24 + 8 * u16::from(index - 8), 1)
    };
    let source = match random.below(8) {
        // One microsecond makes some borrow all the time.
        0 => 0,
        1 | 2 => 7,
        _ => 1 + random.below(6) as u8,
    };
    let interrupt = u8::from(random.chance(4)) << 7;
    let reload = u8::from(!random.chance(4)) << 4;
    let reset_done = u8::from(random.chance(4)) << 6;
    store(program, backup, random.byte());
    store(program, backup + 2, random.byte());
    store(
        program,
        backup + control,
        interrupt | reset_done | reload | 8 | source,
    );
}

fn part(program: &mut Vec<u8>, random: &mut Random) {
    let value = random.byte();
    match random.below(21) {
        0 | 1 => {
            let index = if random.chance(2) {
                TIMERS[random.below(5) as usize]
            } else {
                8 + random.below(4) as u8
            };
            start_timer(program, random, index);
        }
        // Any register of the timers and the sound.
        2 => {
            let address = 0xFD0C + random.below(0x34) as u16;
            store(program, address, value);
        }
        3 => {
            let address = [0xFD40, 0xFD42, 0xFD44, 0xFD50][random.below(4) as usize];
            store(program, address, value);
        }
        4 => store(program, 0xFDA0 + random.below(0x20) as u16, value),
        5 => {
            let address = [0xFD92, 0xFD94, 0xFD95][random.below(3) as usize];
            store(
                program,
                address,
                if address == 0xFD92 {
                    value | 0x0C
                } else {
                    value
                },
            );
        }
        // Until a timer or a channel has come somewhere.
        6 | 7 => {
            let address = match random.below(4) {
                0 => 0xFD02 + 4 * random.below(8) as u16,
                1 => 0xFD03 + 4 * random.below(8) as u16,
                2 => 0xFD20 + 8 * random.below(4) as u16 + 2 + random.below(2) as u16,
                _ => 0xFD26 + 8 * random.below(4) as u16 + random.below(2) as u16,
            };
            let bit = if address & 3 == 3 { 2 } else { random.below(8) };
            wait_for_bit(program, address, bit, value & 1 != 0);
        }
        // Until a frame is over while interrupts are off, or until one came.
        8 => {
            program.push(0x78);
            store(program, 0xFD80, 0x04);
            wait_for_ever(program, 0xFD81, 2);
            program.push(0x58);
        }
        9 => program.extend([0xA5, 0x10, 0xC5, 0x10, 0xF0, 0xFC]),
        // LDX #value; DEX; BNE.
        10 => program.extend([0xA2, value, 0xCA, 0xD0, 0xFD]),
        // The same with a byte that is no instruction and keeps interrupts away.
        11 => program.extend([0xA2, value, 0xCA, 0x03, 0xEA, 0xD0, 0xFB]),
        12 => {
            let address = 0xFD00 + random.below(0x40) as u16;
            note(program, address);
        }
        13 => {
            let address = [0xFD8C, 0xFD8D, 0xFD81, 0xFC92, 0xFCB0, 0xFD8B, 0xFD86];
            note(program, address[random.below(7) as usize]);
        }
        // Interrupts are off for a moment.
        14 => program.extend([0x78, 0xA2, value, 0xCA, 0xD0, 0xFD, 0x58, 0xEA]),
        // The serial port sends something, and it comes back.
        15 => {
            store(program, 0xFD10, value & 0x1F);
            store(program, 0xFD11, 0x18);
            store(program, 0xFD8C, random.byte() & 0xDD);
            store(program, 0xFD8D, random.byte());
            wait_for_bit(program, 0xFD8C, 5 + random.below(3), true);
        }
        // Multiply or divide, and wait for the result.
        16 => {
            store(program, 0xFC92, value & 0xF0);
            for register in [0xFC52, 0xFC53, 0xFC54, 0xFC55, 0xFC56, 0xFC57, 0xFC63] {
                store(program, register, random.byte());
            }
            wait_for_bit(program, 0xFC92, 7, false);
            note(program, 0xFC60 + random.below(4) as u16);
            note(program, 0xFC52 + random.below(4) as u16);
        }
        17 => {
            store(program, 0xFFF9, if random.chance(2) { 0x88 } else { 0x08 });
        }
        18 => silence(program, random),
        _ => sprites(program, random),
    }
}

/// Lets a sound channel alternate far above hearing, as games do to silence it.
fn silence(program: &mut Vec<u8>, random: &mut Random) {
    let channel = 0xFD20 + 8 * random.below(4) as u16;
    let settings = [random.byte(), 1, random.byte(), random.byte()];
    for (at, value) in (0..).zip(settings) {
        store(program, channel + at, value);
    }
    store(program, channel + 4, random.below(12) as u8);
    store(program, channel + 5, 0x18);
    // Sometimes it stops after a while; the last output stays.
    if random.chance(2) {
        program.extend([0xA2, random.byte(), 0xCA, 0xD0, 0xFD]);
        store(program, channel + 5, 0);
    }
}

fn sprites(program: &mut Vec<u8>, random: &mut Random) {
    let [low, high] = (BLOCKS + 0x20 * random.below(16) as u16).to_le_bytes();
    store(program, 0xFC10, low);
    store(program, 0xFC11, high);
    store(program, 0xFC90, 1);
    store(program, 0xFC91, 1);
    if random.chance(3) {
        // Work goes on in between.
        wait_for_bit(program, 0xFC92, 0, random.chance(2));
        return;
    }
    // STZ CPUSLEEP until the engine is done; an interrupt wakes the processor as well.
    program.extend([0x9C, 0x90, 0xFD, 0x9C, 0x91, 0xFD]);
    program.extend([0xAD, 0x92, 0xFC, 0x29, 0x01, 0xD0, 0xF3]);
}

/// 16 control blocks, each followed by one that comes later or by nothing.
fn blocks(random: &mut Random) -> Vec<u8> {
    let mut blocks = Vec::new();
    for number in 0..16u16 {
        let mut block = [0; 0x20];
        block[0] = random.byte();
        block[1] = random.byte() & 0xFB;
        block[2] = random.byte() & 0x2F;
        let next = number + 1 + random.below(4) as u16;
        if next < 16 {
            block[3..5].copy_from_slice(&(BLOCKS + 0x20 * next).to_le_bytes());
        }
        let data = DATA + random.below(0x800) as u16;
        block[5..7].copy_from_slice(&data.to_le_bytes());
        for at in [7, 9] {
            let place = random.below(200) as i16 - 30;
            block[at..at + 2].copy_from_slice(&place.to_le_bytes());
        }
        for at in [11, 13] {
            let size = 0x40 + random.below(0x280) as u16;
            block[at..at + 2].copy_from_slice(&size.to_le_bytes());
        }
        for byte in &mut block[15..] {
            *byte = random.byte();
        }
        // Slow stretching and tilting.
        block[16] = 0;
        block[18] = if random.chance(2) { 0 } else { 0xFF };
        blocks.extend(block);
    }
    blocks
}

/// Lines of random bytes with ends of quadrants and sprites in between.
fn data(random: &mut Random) -> Vec<u8> {
    let mut data = Vec::new();
    while data.len() < 0x900 {
        match random.below(12) {
            0 => data.push(0),
            1 => data.push(1),
            _ => {
                let length = 2 + random.below(20) as u8;
                data.push(length);
                data.extend((1..length).map(|_| random.byte()));
            }
        }
    }
    data
}

/// Equal machines with the program for this seed.
fn machines(seed: u32) -> [Console; 4] {
    let mut random = Random(seed.wrapping_mul(7919) + 3);
    let mut program = vec![0x78, 0xD8, 0xA2, 0xFF, 0x9A];
    // The usual display, 105 lines of 159 microseconds, with an interrupt for each frame.
    store(&mut program, 0xFFF9, 0x08);
    store(&mut program, 0xFD00, 158);
    store(&mut program, 0xFD01, 0x18);
    store(&mut program, 0xFD08, 104);
    store(&mut program, 0xFD09, 0x9F);
    store(&mut program, 0xFD94, VIDEO as u8);
    store(&mut program, 0xFD95, (VIDEO >> 8) as u8);
    for (at, value) in [(0x08, VIDEO), (0x0A, COLLISION)] {
        store(&mut program, 0xFC00 + at, value as u8);
        store(&mut program, 0xFC01 + at, (value >> 8) as u8);
    }
    store(&mut program, 0xFC24, 0x1F);
    store(&mut program, 0x20, 0);
    store(&mut program, 0x21, 0x40);
    program.push(0x58);
    let top = START + program.len() as u16;
    for _ in 0..40 {
        part(&mut program, &mut random);
    }
    let [low, high] = top.to_le_bytes();
    program.extend([0x4C, low, high]);
    // PHA; INC $10; INC $12; LDA INTSET; STA INTRST; LDA TIM0CNT; STA $11; PLA; RTI.
    let handler = [
        0x48, 0xE6, 0x10, 0xE6, 0x12, 0xAD, 0x81, 0xFD, 0x8D, 0x80, 0xFD, 0xAD, 0x02, 0xFD, 0x85,
        0x11, 0x68, 0x40,
    ];
    let (blocks, data) = (blocks(&mut random), data(&mut random));
    let parts: [(u16, &[u8]); 4] = [
        (HANDLER, &handler),
        (0xFFFE, &HANDLER.to_le_bytes()),
        (BLOCKS, &blocks),
        (DATA, &data),
    ];
    [(); 4].map(|()| console(&program, &parts))
}

fn check(seed: u32) {
    const FRAMES: u32 = 10;
    let [mut usual, mut plain, mut reloaded, mut alone] = machines(seed);
    plain.bus.idle.off = true;
    for frame in 0..FRAMES {
        let buttons = if frame % 4 == 1 { 0xFF } else { 0 };
        for console in [&mut usual, &mut plain, &mut reloaded, &mut alone] {
            console.hold_buttons(buttons, buttons & 1);
        }
        usual.set_muted(frame % 2 == 0);
        usual.run_frame(frame % 3 == 0);
        plain.run_frame(true);
        reloaded.run_frame(frame % 2 == 0);
        alone.run_frame(false);
        let expected = state(&mut plain);
        for (name, console) in [("shortcuts", &mut usual), ("reloading", &mut reloaded)] {
            let found = state(console);
            let differs = expected.iter().zip(&found).position(|(a, b)| a != b);
            let place = format!("seed {seed}, {name}, frame {frame}");
            assert_eq!(differs, None, "{place}: first different byte");
        }
        if frame % 3 == 0 {
            assert!(usual.pixels() == plain.pixels(), "seed {seed}, {frame}");
        }
        if frame % 3 == 1 {
            // What the host does to show the next frame early.
            reloaded.set_muted(true);
            reloaded.run_frame(true);
        }
        assert!(reloaded.load_state(&expected));
        reloaded.set_muted(false);
    }
    assert!(state(&mut alone) == state(&mut plain), "seed {seed}, alone");
    let expected = std::mem::take(plain.audio());
    for (name, console) in [("alone", &mut alone), ("reloading", &mut reloaded)] {
        assert!(*console.audio() == expected, "seed {seed}, {name}: sound");
    }
}

#[test]
fn random_programs_run_the_same() {
    let seeds = seeds(120);
    std::thread::scope(|scope| {
        for first in 0..4 {
            scope.spawn(move || (first..seeds).step_by(4).for_each(check));
        }
    });
}
