//! The reverb behind the mixer. It works like that of the PlayStation, whose documentation
//! (psx-spx, "SPU Reverb Formula") describes it, with the same settings. Three things were
//! measured on PPSSPP with pulses: places in memory are in units of 2 bytes instead of 8, so
//! that echoes come four times as fast; what comes in is made quieter; and it does not go
//! through the filters of the walls, only what they send back does.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::reverb_tables::{HALF_RATE, SETTINGS};

/// What the largest setting needs, in halfwords.
const MEMORY: usize = 0x1_8040 / 8;
/// Samples of the input that the filter looks at, and the one in the middle.
const HEARD: usize = 2 * HALF_RATE.len() - 1;
const MIDDLE: usize = HEARD / 2;
const MADE: usize = HALF_RATE.len();
/// Of the settings, the two whose delay the program chooses.
const WITH_DELAY: [u32; 2] = [6, 7];

/// No reverb.
pub const NONE: u32 = u32::MAX;

pub struct Reverb {
    /// The number of its setting.
    kind: u32,
    delay: u32,
    feedback: u32,
    memory: Vec<i16>,
    place: u32,
    /// The side whose turn it is.
    side: u8,
    /// The last samples that came in, and those that were made, the newest last.
    heard: [[i16; HEARD]; 2],
    made: [[i16; MADE]; 2],
}

state_fields!(Tail: heard, made);

/// Of a [`Reverb`], what is in its filters.
#[derive(Clone, Copy)]
struct Tail {
    heard: [[i16; HEARD]; 2],
    made: [[i16; MADE]; 2],
}

impl StateItem for Reverb {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("kind", &mut self.kind);
        codec.field("delay", &mut self.delay);
        codec.field("feedback", &mut self.feedback);
        for halfword in &mut self.memory {
            codec.item(halfword);
        }
        codec.field("place", &mut self.place);
        codec.field("side", &mut self.side);
        let (heard, made) = (self.heard, self.made);
        let mut tail = Tail { heard, made };
        codec.field("tail", &mut tail);
        (self.heard, self.made) = (tail.heard, tail.made);
        if codec.is_loading() {
            if self.kind as usize >= SETTINGS.len() {
                self.kind = NONE;
            }
            (self.delay, self.feedback) = (self.delay.min(127), self.feedback.min(127));
            self.place %= MEMORY as u32;
            self.side &= 1;
        }
    }
}

impl Default for Reverb {
    fn default() -> Self {
        Self {
            kind: NONE,
            delay: 0,
            feedback: 0,
            memory: vec![0; MEMORY],
            place: 0,
            side: 0,
            heard: [[0; HEARD]; 2],
            made: [[0; MADE]; 2],
        }
    }
}

/// A value at a volume, which is a fraction of 0x8000.
fn scale(value: i32, volume: i32) -> i32 {
    (value * volume) >> 15
}

fn clamp(value: i32) -> i16 {
    value.clamp(-0x8000, 0x7FFF) as i16
}

/// Every other sample through the filter.
fn filter<'a>(samples: impl Iterator<Item = &'a i16>) -> i32 {
    let parts = samples.zip(&HALF_RATE);
    parts
        .map(|(&sample, &weight)| i32::from(sample) * i32::from(weight))
        .sum()
}

impl Reverb {
    /// Takes the setting with this number, and forgets what was there.
    pub fn choose(&mut self, kind: u32) {
        let (delay, feedback) = (self.delay, self.feedback);
        *self = Self {
            kind,
            delay,
            feedback,
            ..Self::default()
        };
    }

    pub fn set_delay(&mut self, delay: u32, feedback: u32) {
        (self.delay, self.feedback) = (delay, feedback);
    }

    /// Turns what is sent here into what is heard, left and right.
    pub fn run(&mut self, samples: &mut [[i32; 2]]) {
        let Some(setting) = SETTINGS.get(self.kind as usize) else {
            for pair in samples {
                *pair = pair.map(|sample| clamp(sample).into());
            }
            return;
        };
        let mut registers = setting.registers;
        if WITH_DELAY.contains(&self.kind) {
            // How far the echoes are behind what comes in.
            for side in 0..2 {
                registers[10 + side] = registers[12 + side] + 16 * self.delay as u16;
            }
            registers[7] = (self.feedback as u16 * 256).wrapping_neg();
        }
        for pair in samples {
            let now = usize::from(self.side);
            for (heard, sample) in self.heard.iter_mut().zip(*pair) {
                heard.copy_within(1.., 0);
                heard[HEARD - 1] = clamp(sample);
            }
            let heard = &self.heard[now];
            let middle = i32::from(heard[MIDDLE]) << 14;
            let input = clamp((filter(heard.iter().step_by(2)) + middle) >> 15);
            let result = self.echo(now, input, &registers, setting.size / 8);
            let made = &mut self.made[now];
            made.copy_within(1.., 0);
            made[MADE - 1] = result;
            pair[now] = clamp(filter(made.iter()) >> 14).into();
            pair[now ^ 1] = self.made[now ^ 1][MADE / 2].into();
            self.side ^= 1;
            if now == 1 {
                self.place = (self.place + 1) % (setting.size / 8) as u32;
            }
        }
    }

    /// One step for one side, with a memory of `size` halfwords.
    fn echo(&mut self, side: usize, input: i16, registers: &[u16; 32], size: usize) -> i16 {
        let volume = |n: usize| i32::from(registers[n] as i16);
        let now = self.place as usize;
        let at =
            |n: usize, back: usize| (now + usize::from(registers[n]) + size - back % size) % size;
        let memory = &mut self.memory;
        // Reflections, from the same side and from the other one.
        let input = i32::from(input) >> 2;
        let mut walls = [(0, 0); 2];
        let sources = [(10 + side, 16 + side), (18 + side, 25 - side)];
        for (wall, (target, source)) in walls.iter_mut().zip(sources) {
            let last = i32::from(memory[at(target, 1)]);
            let echo = scale(memory[at(source, 0)].into(), volume(7));
            let echo = clamp(echo - last);
            let value = clamp(input + scale(echo.into(), volume(2)) + last);
            *wall = (at(target, 0), value);
        }
        for (target, value) in walls {
            memory[target] = value;
        }
        // Early echoes.
        let echoes = [(3, 12), (4, 14), (5, 20), (6, 22)].into_iter();
        let parts = echoes.map(|(n, source)| scale(memory[at(source + side, 0)].into(), volume(n)));
        let mut sum = clamp(parts.sum());
        // Two filters that spread them out.
        for (distance, strength, target) in [(0, 8, 26), (1, 9, 28)] {
            let back = usize::from(registers[distance]);
            let old = i32::from(memory[at(target + side, back)]);
            let new = clamp(i32::from(sum) - scale(old, volume(strength)));
            memory[at(target + side, 0)] = new;
            sum = clamp(scale(new.into(), volume(strength)) + old);
        }
        sum
    }
}
