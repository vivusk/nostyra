//! Commands for the picture decoder; the results stay in memory.

use super::{Order, Probe, RESULTS};

const SAMPLES: u32 = 0x70_0000;
const INTO: u32 = 0x1000_B400;
const OUT_OF: u32 = 0x1000_B000;
const COMMAND: u32 = 0x1000_2000;
const CONTROL: u32 = 0x1000_2010;
const PLACE: u32 = 0x1000_2020;

/// Macroblocks of each conversion.
const COUNT: u32 = 16;

/// Runs a command on data and waits for its end. The decoder's registers go behind.
fn run(probe: &mut Probe, number: u32, command: u32, data: &[u32], quads: u32) {
    let (from, to) = (SAMPLES + number * 0x8000, RESULTS + number * 0x8000);
    probe.orders.extend([
        Order::Set(CONTROL, 1 << 30),
        Order::Set(CONTROL, 1 << 24),
        Order::Set(COMMAND, 0),
        Order::Wait(CONTROL, 1 << 31, 0),
        // Below 0x20 clear, below 0x40 half.
        Order::Set(COMMAND, 0x9000_0000 | 0x40 << 16 | 0x20),
        Order::Wait(CONTROL, 1 << 31, 0),
    ]);
    probe.send(INTO, from, data, 0x101);
    probe.start(OUT_OF, to, quads, 0x100);
    probe.orders.extend([
        Order::Set(COMMAND, command),
        Order::Wait(CONTROL, 1 << 31, 0),
        Order::Wait(OUT_OF, 0x100, 0),
        Order::Keep(CONTROL, to + 0x7F00),
        Order::Keep(PLACE, to + 0x7F04),
        // The channel into the decoder may still have something.
        Order::Set(INTO, 0),
    ]);
}

pub fn add(probe: &mut Probe) {
    let mut seed = 1u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 24
    };
    // All of a colour's range, then dark ones, for which the limits are.
    let samples: Vec<u32> = (0..COUNT * 96)
        .map(|i| {
            let mut byte = || match i / 96 {
                0..8 => random(),
                _ => match i % 96 {
                    0..64 => 16 + random() / 4,
                    _ => 112 + random() / 8,
                },
            };
            byte() | byte() << 8 | byte() << 16 | byte() << 24
        })
        .collect();
    run(probe, 0, 0x7000_0000 | COUNT, &samples, COUNT * 64);
    run(probe, 1, 0x7800_0000 | COUNT, &samples, COUNT * 32);
    run(probe, 2, 0x7C00_0000 | COUNT, &samples, COUNT * 32);
    let pixels: Vec<u32> = (0..COUNT * 256)
        .map(|_| random() | random() << 8 | random() << 16 | (random() & 0x80) << 24)
        .collect();
    run(probe, 3, 0x8800_0000 | COUNT, &pixels, COUNT * 32);
    run(probe, 4, 0x8C00_0000 | COUNT, &pixels, COUNT * 32);
}
