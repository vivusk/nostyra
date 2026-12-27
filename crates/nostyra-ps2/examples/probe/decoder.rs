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

/// The picture is one without motion.
const STILL: u32 = 1 << 24;

/// Runs a command on data and waits for its end. The decoder's registers go behind.
fn run(probe: &mut Probe, number: u32, command: u32, data: &[u32], quads: u32) {
    run_with(probe, number, STILL, command, data, quads);
}

fn run_with(probe: &mut Probe, number: u32, control: u32, command: u32, data: &[u32], quads: u32) {
    let (from, to) = (SAMPLES + number * 0x8000, RESULTS + number * 0x8000);
    probe.orders.extend([
        Order::Set(CONTROL, 1 << 30),
        Order::Set(CONTROL, control),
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
        Order::Keep(PLACE + 0x10, to + 0x7F08),
        // The channel into the decoder may still have something.
        Order::Set(INTO, 0),
    ]);
}

/// Bits as a film has them, the first one highest.
#[derive(Default)]
struct Stream(Vec<bool>);

impl Stream {
    fn put(&mut self, value: u32, bits: u32) {
        self.0.extend((0..bits).rev().map(|i| value >> i & 1 != 0));
    }

    fn code(&mut self, text: &str) {
        self.0.extend(text.bytes().map(|b| b == b'1'));
    }

    /// Whole quadwords, with nothing at the end.
    fn words(mut self) -> Vec<u32> {
        self.0
            .resize(self.0.len().next_multiple_of(128) + 256, false);
        let bytes = self.0.as_chunks::<8>().0.iter();
        let bytes: Vec<u8> = bytes
            .map(|bits| bits.iter().fold(0, |all, bit| all << 1 | u8::from(*bit)))
            .collect();
        let words = bytes.as_chunks::<4>().0.iter();
        words.map(|word| u32::from_le_bytes(*word)).collect()
    }
}

/// The six blocks of one macroblock.
fn blocks(out: &mut Stream, random: &mut impl FnMut() -> u32) {
    const BRIGHT: [&str; 7] = ["100", "00", "01", "101", "110", "1110", "11110"];
    const COLOUR: [&str; 7] = ["00", "01", "10", "110", "1110", "11110", "111110"];
    for block in 0..6 {
        let size = random() % 5;
        out.code(if block < 4 { &BRIGHT } else { &COLOUR }[size as usize]);
        out.put(random(), size);
        for _ in 0..random() % 5 {
            match random() % 3 {
                0 => out.code("11"),
                1 => out.code("011"),
                _ => {
                    // Written out: how many zeros, and a strength that is not 0.
                    out.code("000001");
                    out.put(random() % 12, 6);
                    out.put(1 + random() % 40, 11);
                }
            }
            out.put(random(), 1);
        }
        out.code("10");
    }
}

/// Macroblocks of a picture without motion, made up: the first step of each block, a few
/// strengths behind it (ISO 13818-2, tables B-1, B-2, B-12 to B-14), then a start code.
fn slice(random: &mut impl FnMut() -> u32, has_kinds: bool) -> Vec<u32> {
    let mut out = Stream::default();
    for i in 0..COUNT {
        // The program itself reads where the first one is.
        if i > 0 {
            out.code("1");
        }
        let scales = random() & 1 != 0;
        out.code(if scales { "01" } else { "1" });
        if has_kinds {
            out.put(random() & 1, 1);
        }
        if scales {
            out.put(1 + random() % 8, 5);
        }
        blocks(&mut out, random);
    }
    finish(out)
}

fn slice_of_one(random: &mut impl FnMut() -> u32) -> Vec<u32> {
    let mut out = Stream::default();
    blocks(&mut out, random);
    finish(out)
}

fn finish(mut out: Stream) -> Vec<u32> {
    let odd = out.0.len().next_multiple_of(8);
    out.0.resize(odd, false);
    out.put(0x0000_01B7, 32);
    out.words()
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
    // The weights of the first kind, in the order of a film.
    let weights: Vec<u32> = (0..16).map(|i| 0x0B0A_0908 + i * 0x0202_0202).collect();
    set_weights(probe, SAMPLES + 0x7_8000, STILL, &weights);
    let film = slice(&mut random, false);
    run(probe, 5, 0x1000_0000 | 4 << 16, &film, COUNT * 64);
    let film = slice(&mut random, true);
    run(probe, 6, 0x1100_0000 | 9 << 16, &film, COUNT * 64);
    // The other order; the other scales, twice; finer first steps.
    for (i, (control, scale)) in [(1 << 20, 9), (1 << 22, 9), (1 << 22, 4), (2 << 16, 9)]
        .into_iter()
        .enumerate()
    {
        let film = slice(&mut random, true);
        let command = 0x1100_0000 | scale << 16;
        run_with(
            probe,
            7 + i as u32,
            STILL | control,
            command,
            &film,
            COUNT * 64,
        );
    }
    // One macroblock by itself: a program gives these for every one of a film.
    for (i, control) in [0, 1 << 22].into_iter().enumerate() {
        let film = slice_of_one(&mut random);
        let command = 0x2C00_0000 | 9 << 16;
        run_with(probe, 11 + i as u32, STILL | control, command, &film, 48);
    }
    // The other order again, with weights set under it, then with weights all alike.
    let film = slice(&mut random, true);
    set_weights(probe, SAMPLES + 0x7_9000, STILL | 1 << 20, &weights);
    run_with(
        probe,
        13,
        STILL | 1 << 20,
        0x1100_0000 | 9 << 16,
        &film,
        COUNT * 64,
    );
    set_weights(probe, SAMPLES + 0x7_A000, STILL, &[0x1010_1010; 16]);
    run_with(
        probe,
        14,
        STILL | 1 << 20,
        0x1100_0000 | 9 << 16,
        &film,
        COUNT * 64,
    );
}

fn set_weights(probe: &mut Probe, from: u32, control: u32, weights: &[u32]) {
    probe.orders.extend([
        Order::Set(CONTROL, control),
        Order::Set(COMMAND, 0),
        Order::Wait(CONTROL, 1 << 31, 0),
    ]);
    probe.send(INTO, from, weights, 0x101);
    probe.orders.extend([
        Order::Set(COMMAND, 0x5000_0000),
        Order::Wait(CONTROL, 1 << 31, 0),
    ]);
}
