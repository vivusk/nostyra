//! What is heard, with tones that are put in RAM for the Audio Interface.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState};

use crate::ai::{NTSC_CLOCK, PAL_CLOCK, RATE};
use crate::console::Console;
use crate::state_tests::{state, SMALL};

const PLACE: u32 = 0x30_0000;
const HEARD: Outputs = Outputs {
    video: false,
    audio: true,
};
const SILENT: Outputs = Outputs {
    video: false,
    audio: false,
};

fn sine(x: f64) -> f64 {
    (x * std::f64::consts::TAU).sin()
}

/// A machine that does nothing but play a tone, in pieces of 800 samples without an end.
struct Player {
    console: Console,
    rate: f64,
    tone: f64,
    pieces: u32,
}

impl Player {
    fn new(is_pal: bool, rate: u32, tone: f64) -> Self {
        let mut rom = SMALL.to_vec();
        if is_pal {
            rom[0x3E] = b'P';
        }
        let mut console = Console::new(&rom).unwrap();
        assert_eq!(console.is_pal(), is_pal);
        // No instruction may do anything: a jump to itself.
        console.ram.write32(0x1000, 0x1000_FFFF);
        console.ram.write32(0x1004, 0);
        console.cpu.pc = 0x8000_1000;
        console.cpu.cop0[crate::cpu::cop0::STATUS] = 0x3400_0000;
        let clock = if is_pal { PAL_CLOCK } else { NTSC_CLOCK } as u32;
        let divider = clock / rate;
        let now = console.clock;
        console.write_ai(4, divider - 1, now);
        Self {
            console,
            rate: f64::from(clock) / f64::from(divider),
            tone,
            pieces: 0,
        }
    }

    fn feed(&mut self) {
        // Two pieces are in the machine, and one of four places is free for the next.
        while self.console.read_ai(3, self.console.clock) >> 31 == 0 {
            let at = PLACE + self.pieces % 4 * 0x1000;
            for n in 0..800 {
                let time = f64::from(self.pieces * 800 + n) / self.rate;
                let value = (sine(time * self.tone) * 10_000.0).round() as i16 as u16;
                let both = u32::from(value) << 16 | u32::from(value.wrapping_neg());
                self.console.ram.write32(at + n * 4, both);
            }
            self.pieces += 1;
            let now = self.console.clock;
            self.console.write_ai(0, at, now);
            self.console.write_ai(1, 3200, now);
        }
    }

    fn frame(&mut self, outputs: Outputs) -> Vec<i16> {
        self.feed();
        self.console.run_frame(&Input::NONE, outputs);
        std::mem::take(self.console.audio())
    }
}

/// How often the left side goes from below zero to above it, per second.
fn tone_of(samples: &[i16]) -> f64 {
    let left: Vec<f64> = samples.iter().step_by(2).map(|v| f64::from(*v)).collect();
    let ups: Vec<f64> = (1..left.len())
        .filter(|n| left[n - 1] < 0.0 && left[*n] >= 0.0)
        .map(|n| n as f64 - left[n] / (left[n] - left[n - 1]))
        .collect();
    (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) * RATE as f64
}

/// The largest bend from one sample to the next one. Tones have small ones, clicks large ones.
fn bend(samples: &[i16]) -> i32 {
    let left: Vec<i32> = samples.iter().step_by(2).map(|v| i32::from(*v)).collect();
    let bends = left.windows(3).map(|w| (w[2] - 2 * w[1] + w[0]).abs());
    bends.max().unwrap_or(0)
}

#[test]
fn tones_keep_their_pitch_at_every_rate() {
    for is_pal in [false, true] {
        for rate in [8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000] {
            let mut player = Player::new(is_pal, rate, 1000.0);
            let frames: Vec<Vec<i16>> = (0..60).map(|_| player.frame(HEARD)).collect();
            let lengths = || frames.iter().map(|frame| frame.len() / 2);
            let (least, most) = (lengths().min().unwrap(), lengths().max().unwrap());
            assert!(most - least <= 2, "{rate}: {least} to {most} per frame");
            let samples = frames.concat();
            let tone = tone_of(&samples[2000..]);
            assert!((tone - 1000.0).abs() < 0.5, "{rate}: {tone}");
            // Neither the seams of the buffers nor the filter do any harm.
            let right = 10_000.0 * (1000.0 * std::f64::consts::TAU / RATE as f64).powi(2);
            let bend = f64::from(bend(&samples[2000..]));
            assert!(bend < right * 1.1 + 4.0, "{rate}: {bend}, not {right}");
            let loudest = samples[2000..].iter().max().unwrap();
            assert!((9_700..10_300).contains(loudest), "{rate}: {loudest}");
        }
    }
}

#[test]
fn a_look_ahead_is_not_heard() {
    let mut alone = Player::new(false, 22_050, 440.0);
    let mut looking = Player::new(false, 22_050, 440.0);
    for _ in 0..40 {
        let right = alone.frame(HEARD);
        let heard = looking.frame(HEARD);
        let kept = state(&mut looking.console);
        looking.console.run_frame(&Input::NONE, SILENT);
        looking.console.run_frame(&Input::NONE, SILENT);
        assert!(looking.console.load_state(&kept));
        assert!(heard == right);
    }
}

#[test]
fn a_loaded_state_makes_no_click() {
    let mut player = Player::new(false, 32_000, 300.0);
    let mut states = Vec::new();
    let mut samples = Vec::new();
    for _ in 0..30 {
        samples.extend(player.frame(HEARD));
        states.push(state(&mut player.console));
    }
    // Back and back, as when rewinding. The piece that was next is still in RAM.
    for kept in states[10..].iter().rev() {
        assert!(player.console.load_state(kept));
        player.console.run_frame(&Input::NONE, HEARD);
        samples.append(player.console.audio());
    }
    // The tone may turn around, from its steepest way up to that down, but not jump.
    let steepest = 10_000.0 * 300.0 * std::f64::consts::TAU / RATE as f64;
    let bend = bend(&samples[2000..]);
    assert!(f64::from(bend) < 2.0 * steepest + 100.0, "{bend}");
}

#[test]
fn the_last_sample_stays_when_nothing_follows() {
    let mut player = Player::new(false, 32_000, 300.0);
    for _ in 0..5 {
        player.frame(HEARD);
    }
    let mut samples = Vec::new();
    for _ in 0..10 {
        player.console.run_frame(&Input::NONE, HEARD);
        samples.append(player.console.audio());
    }
    let end = &samples[samples.len() - 200..];
    assert!(end.iter().step_by(2).all(|value| *value == end[0]));
    assert!(bend(&samples) < 2000);
}

/// The hardware plays a buffer behind one that ends at a multiple of 8 KiB from 8 KiB further
/// on. The games' libraries take that off beforehand.
#[test]
fn the_buffer_behind_one_that_ends_at_8_kib_is_moved() {
    let mut player = Player::new(false, 44_100, 0.0);
    let console = &mut player.console;
    for at in (0x30_1000..0x30_3000).step_by(4) {
        console.ram.write32(at, 1000 << 16 | 1000);
    }
    let now = console.clock;
    for (at, length) in [(0x30_1000, 0x1000), (0x30_0000, 0x1000)] {
        console.write_ai(0, at, now);
        console.write_ai(1, length, now);
    }
    // With a state in between, that has to know of it.
    let state = state(console);
    let mut other = Console::new(SMALL).unwrap();
    assert!(other.load_state(&state));
    let mut heard = Vec::new();
    for _ in 0..3 {
        other.run_frame(&Input::NONE, HEARD);
        heard.append(other.audio());
    }
    // Both buffers take 2229 samples of the output. The filter starts with the silence before.
    let rest = heard[2 * 20..2 * 2200].iter().find(|x| **x != 1000);
    assert_eq!(rest, None);
}
