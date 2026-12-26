//! Channels and captures, driven through their registers.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use crate::console::{Console, ARM7};
use crate::memory::MAIN;
use crate::sound::SAMPLE;
use crate::state_tests::{run, state, Random, LOAD_ROM, SAVE_ROM};
use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

const RUNS: u32 = 1 << 31;
const LOOPS: u32 = 1 << 27;
const ONCE: u32 = 2 << 27;
const PCM8: u32 = 0;
const PCM16: u32 = 1 << 29;
const ADPCM: u32 = 2 << 29;
const PSG: u32 = 3 << 29;
const LEFT: u32 = 0;
/// As fast as the output, and one sample in four of its samples.
const EACH: u32 = 0x1_0000 - 512;
const SLOW: u32 = 0x1_0000 - 2048;

const DATA: u32 = 0x0230_0000;
const TARGET: u32 = 0x0231_0000;

struct Player {
    console: Console,
    now: u64,
}

impl Player {
    fn new() -> Self {
        let mut player = Self {
            console: Console::start(LOAD_ROM).unwrap(),
            now: 0,
        };
        player.write(0x500, 0x807F);
        player
    }

    fn write(&mut self, offset: u32, value: u32) {
        self.console
            .write_io(ARM7, 0x0400_0000 + offset, value, !0, self.now);
    }

    fn read(&mut self, offset: u32) -> u32 {
        self.console.read_io(ARM7, 0x0400_0000 + offset, self.now)
    }

    fn put(&mut self, address: u32, bytes: &[u8]) {
        let place = MAIN + (address & 0x3F_FFFF) as usize;
        self.console.memory.bytes[place..place + bytes.len()].copy_from_slice(bytes);
    }

    fn get(&self, address: u32) -> i16 {
        self.console
            .memory
            .half(MAIN + (address & 0x3F_FFFF) as usize) as i16
    }

    fn start(&mut self, channel: u32, timer: u32, [loop_start, length]: [u32; 2], control: u32) {
        let at = 0x400 + 16 * channel;
        self.write(at + 4, DATA);
        self.write(at + 8, timer | loop_start << 16);
        self.write(at + 12, length);
        self.write(at, RUNS | control | 127);
    }

    /// The left side.
    fn hear(&mut self, samples: u64) -> Vec<i16> {
        self.now += samples * SAMPLE;
        self.console.catch_up_sound(self.now);
        let heard = std::mem::take(&mut self.console.audio);
        heard
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| pair[0])
            .collect()
    }
}

#[test]
fn a_sound_starts_late_and_ends() {
    let mut player = Player::new();
    let bytes: Vec<u8> = (1..=16).collect();
    player.put(DATA, &bytes);
    player.start(4, EACH, [0, 4], PCM8 | ONCE | LEFT);
    let heard = player.hear(24);
    let expected: Vec<i16> = [0; 3]
        .into_iter()
        .chain((1..=16).map(|i| i << 8))
        .chain([0; 5])
        .collect();
    assert_eq!(heard, expected);
    assert_eq!(player.read(0x440) & RUNS, 0);
}

#[test]
fn a_loop_begins_where_it_should() {
    let mut player = Player::new();
    let samples: Vec<u8> = (1..=12i16).flat_map(|i| (i << 8).to_le_bytes()).collect();
    player.put(DATA, &samples);
    player.start(0, EACH, [2, 4], PCM16 | LOOPS | LEFT);
    let heard = player.hear(3 + 28);
    let expected = (1..=12).chain(5..=12).chain(5..=12).map(|i| i << 8);
    assert!(heard[3..].iter().copied().eq(expected), "{heard:?}");
    assert_ne!(player.read(0x400) & RUNS, 0);
}

#[test]
fn compressed_sound_repeats_from_the_same_values() {
    let mut player = Player::new();
    // The value 1000 and step 10, then three words.
    let mut bytes = vec![0xE8, 0x03, 10, 0];
    bytes.extend([
        0x70, 0x18, 0x2A, 0x93, 0x51, 0x07, 0xF0, 0x44, 0x21, 0x99, 0x08, 0x7B,
    ]);
    player.put(DATA, &bytes);
    player.start(4, EACH, [2, 2], ADPCM | LOOPS | LEFT);
    let heard = player.hear(11 + 8 + 48);
    // By hand: 1000 + 19 / 8, and + 17 / 8 + 17 / 4 + 17 / 2 + 17.
    assert_eq!(heard[11..13], [1002, 1002 + 2 + 4 + 8 + 17]);
    let repeated = &heard[19..];
    assert_eq!(repeated[..16], repeated[16..32]);
    assert_eq!(repeated[..16], repeated[32..48]);
}

#[test]
fn rectangles_and_noise() {
    let mut player = Player::new();
    player.start(8, EACH, [0, 0], PSG | 1 << 24 | LEFT);
    let heard = player.hear(17);
    let high = |i: usize| heard[i] > 0;
    // Low for six samples, high for two.
    assert!((1..17).all(|i| high(i) == ((i - 1) % 8 >= 6)), "{heard:?}");
    player.write(0x480, 0);
    player.start(14, EACH, [0, 0], PSG | LEFT);
    let heard = player.hear(1 + 0x7FFF * 2);
    let (first, second) = heard[1..].split_at(0x7FFF);
    assert!(first == second && first[..64] != first[64..128]);
}

#[test]
fn a_slow_sound_keeps_its_pace_whatever_the_steps() {
    let play = |steps: &[u64]| {
        let mut player = Player::new();
        let bytes: Vec<u8> = (0..=255).collect();
        player.put(DATA, &bytes);
        player.start(5, SLOW + 7, [0, 64], PCM8 | LOOPS | 40 << 16);
        let heard = steps.iter().flat_map(|&step| player.hear(step));
        heard.collect::<Vec<_>>()
    };
    assert!(play(&[600]) == play(&[1, 7, 192, 16, 17, 367]));
}

/// The usual echo: the mixer goes to a buffer, which channel 1 plays one round later.
#[test]
fn captured_sound_comes_back_after_one_round() {
    let mut player = Player::new();
    let bytes: Vec<u8> = (0..64).map(|i| i * 3 % 100 + 1).collect();
    player.put(DATA, &bytes);
    player.start(4, EACH, [0, 16], PCM8 | LOOPS | LEFT);
    let round = 128;
    // Channel 1 only goes to the right.
    player.write(0x414, TARGET);
    player.write(0x418, EACH);
    player.write(0x41C, round / 2);
    player.write(0x510, TARGET);
    player.write(0x514, round / 2);
    player.write(0x410, RUNS | PCM16 | LOOPS | 127 << 16 | 127);
    player.write(0x508, 0x80);
    player.now += 512 * SAMPLE;
    player.console.catch_up_sound(player.now);
    let heard = std::mem::take(&mut player.console.audio);
    let pairs = heard.as_chunks::<2>().0;
    // Nothing old and nothing twice: the right side is the left one, later.
    let right: Vec<_> = pairs[round as usize + 8..]
        .iter()
        .map(|pair| pair[1])
        .collect();
    let is_echo = |late: usize| {
        let left = pairs.iter().map(|pair| pair[0]);
        left.skip(round as usize + 8 - late)
            .zip(&right)
            .all(|(a, &b)| a == b)
    };
    assert!((round as usize..round as usize + 8).any(is_echo));
    assert_ne!(player.get(TARGET), 0);
}

/// All channels and both captures, while a program runs that leaves them alone.
fn full_console() -> Console {
    let mut player = Player::new();
    player.console = Console::start(SAVE_ROM).unwrap();
    run(&mut player.console, 20, false);
    player.now = player.console.cores[ARM7].clock;
    let mut random = Random(7);
    let bytes: Vec<u8> = (0..0x1000).map(|_| random.next() as u8 >> 2).collect();
    player.put(DATA, &bytes);
    player.write(0x500, 0x807F);
    for unit in 0..2 {
        player.write(0x510 + 8 * unit, TARGET + 0x1000 * unit);
        player.write(0x514 + 8 * unit, 200);
    }
    for channel in 0..16 {
        let formats = [PCM8, PCM16, ADPCM, PSG];
        let format = formats[if channel < 8 { channel as usize % 3 } else { 3 }];
        let timer = 0xF000 + 173 * channel;
        let sound = format | LOOPS | (channel * 8) << 16 | 1 << 8 | 3 << 24;
        player.start(channel, timer, [16, 400], sound);
    }
    player.write(0x508, 0x8C80);
    player.console
}

/// A frontend that runs ahead goes back in every frame, and hears only some of them.
#[test]
fn going_back_and_silence_change_no_sample() {
    let mut plain = full_console();
    let mut ahead = full_console();
    let silent = Outputs {
        video: false,
        audio: false,
    };
    for frame in 0..60 {
        let heard = run(&mut ahead, 1, false);
        let saved = state(&mut ahead);
        for _ in 0..2 {
            ahead.step(&Input::NONE, silent);
            assert!(ahead.audio.is_empty());
        }
        assert!(ahead.load_state(&saved));
        assert!(heard.iter().any(|&sample| sample != 0));
        assert!(heard == run(&mut plain, 1, false), "frame {frame}");
    }
    (0..60).for_each(|_| ahead.step(&Input::NONE, silent));
    run(&mut plain, 60, false);
    assert!(state(&mut ahead) == state(&mut plain));
}

/// The bias moves the limits, but not out of what a sample can hold.
#[test]
fn loud_sound_never_turns_around() {
    for bias in [0x000, 0x1C0, 0x200, 0x240, 0x3FF] {
        for value in [i16::MIN, i16::MAX] {
            let mut player = Player::new();
            player.write(0x504, bias);
            let samples: Vec<u8> = [value; 64].iter().flat_map(|v| v.to_le_bytes()).collect();
            player.put(DATA, &samples);
            for channel in 0..4 {
                player.start(channel, EACH, [0, 32], PCM16 | LOOPS | LEFT);
            }
            let heard = player.hear(40)[20];
            let limit = if value < 0 {
                -64 * bias as i32
            } else {
                64 * (0x3FF - bias as i32) + 63
            };
            let expected = limit.clamp(i16::MIN.into(), i16::MAX.into());
            assert_eq!(i32::from(heard), expected, "{bias:x} {value}");
        }
    }
}
