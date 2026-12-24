//! A channel: four operators that bend each other's waves.

use nostyra_core_kit::state_fields;

use super::envelope::{Envelope, EnvelopeClock, SILENT};
use super::tables::{DETUNE, TREMOLO, VIBRATO};
use crate::fm_waves::{Waves, WAVES};

/// From this attenuation on nothing is left of a wave.
const INAUDIBLE: u32 = 0x340;
/// The loudest a channel gets.
const PEAK: i32 = 0x1FFF;

/// What the chip's converter makes of a channel's level: nine bits, and a gap between the
/// lowest positive and the highest negative one, which makes quiet tones louder and rough.
#[inline]
pub(super) fn converted(level: i32) -> i32 {
    const STEP: i32 = 32;
    const GAP: i32 = 7 * STEP;
    (level & -STEP) - (level >> 31 & GAP)
}

#[derive(Clone, Default)]
pub(super) struct Operator {
    pub(super) envelope: Envelope,
    pub(super) pressed: bool,
    pub(super) detune: u8,
    pub(super) multiple: u8,
    pub(super) total_level: u8,
    pub(super) key_scale: u8,
    pub(super) tremolo: bool,
    /// 20 bits count.
    pub(super) phase: u32,
    /// Added to the phase per sample; not part of the state.
    step: u32,
}

state_fields!(Operator: envelope, pressed, detune, multiple, total_level, key_scale, tremolo,
    phase);

impl Operator {
    pub(super) fn press(&mut self, on: bool) {
        if on && !self.pressed {
            self.phase = 0;
            self.envelope.press();
        } else if !on && self.pressed {
            self.envelope.release();
        }
        self.pressed = on;
    }

    /// `frequency` has the octave in bits 11 to 13; `bend` is what vibrato adds, in halves.
    fn tune(&mut self, frequency: u16, bend: i32) {
        let (octave, number) = (frequency >> 11 & 7, i32::from(frequency & 0x7FF));
        let height = tone_height(frequency);
        self.envelope.scale(height >> (3 - self.key_scale));
        let tone = (((number * 2 + bend) & 0xFFF) << octave) >> 2;
        let detune = i32::from(DETUNE[usize::from(self.detune & 3)][usize::from(height)]);
        let tone = if self.detune & 4 != 0 {
            tone - detune
        } else {
            tone + detune
        } as u32
            & 0x1_FFFF;
        self.step = match self.multiple {
            0 => tone >> 1,
            multiple => tone * u32::from(multiple),
        };
    }

    fn loss(&self, tremolo: u16) -> u32 {
        let own = self.envelope.attenuation() + u16::from(self.total_level) * 8;
        let more = if self.tremolo { tremolo } else { 0 };
        u32::from((own + more).min(SILENT))
    }
}

/// The octave and the two bits that sum up the number within it.
fn tone_height(frequency: u16) -> u8 {
    let (top, next) = (frequency >> 10 & 1, frequency >> 7 & 7);
    let low = if top != 0 { next != 0 } else { next == 7 };
    ((frequency >> 11 & 7) << 2 | top << 1 | u16::from(low)) as u8
}

#[derive(Clone, Default)]
pub(super) struct Channel {
    pub(super) operators: [Operator; 4],
    /// Octave and number; the last operator's is that of the channel.
    pub(super) frequencies: [u16; 4],
    pub(super) algorithm: u8,
    pub(super) feedback: u8,
    /// Which ears hear it: left in bit 1, right in bit 0.
    pub(super) sides: u8,
    pub(super) tremolo: u8,
    pub(super) vibrato: u8,

    /// Set when the values below or in the operators are old.
    pub(super) stale: bool,
    /// Attenuation by the slow oscillator.
    dimmed: u16,
    /// Last two waves of the first operator and the last one of the second. Only the ear
    /// notices: they stand still while nobody listens.
    before: [i32; 2],
    second: i32,
}

state_fields!(Channel: operators, frequencies, algorithm, feedback, sides, tremolo, vibrato,
    before, second);

impl Channel {
    pub(super) fn new() -> Self {
        Self {
            sides: 3,
            stale: true,
            ..Self::default()
        }
    }

    pub(super) fn ears(&self) -> [bool; 2] {
        [self.sides & 2 != 0, self.sides & 1 != 0]
    }

    pub(super) fn lfo_moved(&mut self) {
        self.stale |= self.tremolo != 0 || self.vibrato != 0;
    }

    /// Brings everything up to date that depends on registers.
    #[inline]
    pub(super) fn update(&mut self, lfo_step: u8) {
        if self.stale {
            self.stale = false;
            self.refresh(lfo_step);
        }
    }

    fn refresh(&mut self, lfo_step: u8) {
        // Down and up again in 128 steps.
        let place = u16::from(lfo_step);
        let depth = if place & 0x40 != 0 {
            place & 0x3F
        } else {
            place ^ 0x3F
        } * 2;
        self.dimmed = depth >> TREMOLO[usize::from(self.tremolo & 3)];
        let step = lfo_step >> 2;
        let place = if step & 8 != 0 { !step } else { step } & 7;
        let far = i32::from(VIBRATO[usize::from(self.vibrato & 7)][usize::from(place)]);
        for (operator, &frequency) in self.operators.iter_mut().zip(&self.frequencies) {
            let bend = (i32::from(frequency >> 4 & 0x7F) * far) >> 4;
            operator.tune(frequency, if step & 16 != 0 { -bend } else { bend });
        }
    }

    /// Needs up-to-date rates.
    pub(super) fn press(&mut self, keys: u8) {
        for (bit, operator) in self.operators.iter_mut().enumerate() {
            operator.press(keys >> bit & 1 != 0);
        }
    }

    /// Presses and releases all keys that are up.
    pub(super) fn press_all(&mut self) {
        for operator in &mut self.operators {
            if !operator.pressed {
                operator.press(true);
                operator.press(false);
            }
        }
    }

    /// Works off `count` samples and adds them to `out`.
    pub(super) fn run(
        &mut self,
        count: i32,
        mut clock: EnvelopeClock,
        mut out: Option<&mut [[i32; 2]]>,
    ) {
        let mut done = 0;
        while done < count {
            let mut turns_again = false;
            for operator in &mut self.operators {
                if operator.envelope.is_at_end() {
                    if operator.envelope.turn() {
                        operator.phase = 0;
                    }
                    turns_again |= operator.envelope.turns_again();
                }
            }
            if clock.part == 0 {
                clock.tick();
                for operator in &mut self.operators {
                    operator.envelope.tick(clock.counter);
                }
            }
            let some = if turns_again {
                1
            } else {
                let quiet = self.quiet_ticks(clock.counter);
                (quiet * 3 - i32::from(clock.part)).min(count - done)
            };
            // The counter leaves out 0, but no quiet time goes past that.
            clock.counter += ((i32::from(clock.part) + some - 1) / 3) as u16;
            clock.part = ((i32::from(clock.part) + some) % 3) as u8;
            match &mut out {
                Some(out) => {
                    let (from, to) = (done as usize, (done + some) as usize);
                    self.make(&mut out[from..to]);
                }
                None => self.skip(some),
            }
            done += some;
        }
        for operator in &mut self.operators {
            operator.phase &= 0xF_FFFF;
        }
    }

    /// Ticks, at least one, until an envelope may change again, counting the current one.
    fn quiet_ticks(&self, counter: u16) -> i32 {
        let counter = i32::from(counter);
        let bits = (self.operators.iter()).filter_map(|o| o.envelope.waits_for());
        let next = match bits.min() {
            Some(bits) => ((counter >> bits) + 1) << bits,
            None => 0x1000,
        };
        next.min(0x1000) - counter
    }

    fn skip(&mut self, count: i32) {
        for operator in &mut self.operators {
            let way = operator.step.wrapping_mul(count as u32);
            operator.phase = operator.phase.wrapping_add(way);
        }
    }

    /// Makes samples during which the envelopes stand still.
    fn make(&mut self, out: &mut [[i32; 2]]) {
        let losses = self.operators.each_ref().map(|o| o.loss(self.dimmed));
        let carriers = match self.algorithm {
            0..=3 => 3..4,
            4 => 3..4,
            5 | 6 => 1..4,
            _ => 0..4,
        };
        let audible = losses[carriers].iter().any(|&loss| loss < INAUDIBLE)
            || self.algorithm == 4 && losses[1] < INAUDIBLE;
        if !audible || self.sides == 0 {
            self.before = [0; 2];
            self.second = 0;
            return self.skip(out.len() as i32);
        }
        match self.algorithm {
            0 => self.play::<0>(losses, out),
            1 => self.play::<1>(losses, out),
            2 => self.play::<2>(losses, out),
            3 => self.play::<3>(losses, out),
            4 => self.play::<4>(losses, out),
            5 => self.play::<5>(losses, out),
            6 => self.play::<6>(losses, out),
            _ => self.play::<7>(losses, out),
        }
    }

    fn play<const ALGORITHM: u8>(&mut self, losses: [u32; 4], out: &mut [[i32; 2]]) {
        let waves: &Waves = &WAVES;
        let [left, right] = self.ears().map(|on| if on { -1 } else { 0 });
        let steps = self.operators.each_ref().map(|o| o.step);
        let mut phases = self.operators.each_ref().map(|o| o.phase);
        let (mut before, mut second) = (self.before, self.second);
        // The strongest feedback bends by the sum of two waves over 8.
        let feedback = match self.feedback {
            0 => 31,
            feedback => 10 - u32::from(feedback),
        };
        for sample in out {
            let place = phases.map(|phase| (phase >> 10) as i32);
            for (phase, step) in phases.iter_mut().zip(steps) {
                *phase = phase.wrapping_add(step);
            }
            let wave = |operator: usize, bend: i32| {
                waves.wave(place[operator] + (bend >> 1), losses[operator])
            };
            // Bends by the first wave work with the one before.
            let first = before[1];
            let own = (before[0] + before[1]) >> feedback;
            before = [first, waves.wave(place[0] + own, losses[0])];
            // The third operator comes before the second, whose wave is old for it.
            let third = match ALGORITHM {
                0 | 2 => wave(2, second),
                1 => wave(2, first + second),
                5 => wave(2, first),
                _ => wave(2, 0),
            };
            let last = match ALGORITHM {
                0 | 1 | 4 => wave(3, third),
                2 => wave(3, first + third),
                3 => wave(3, second + third),
                5 => wave(3, first),
                _ => wave(3, 0),
            };
            second = match ALGORITHM {
                1 | 2 | 7 => wave(1, 0),
                _ => wave(1, first),
            };
            let sum = match ALGORITHM {
                0..=3 => last,
                4 => second + last,
                5 | 6 => second + third + last,
                _ => first + second + third + last,
            };
            let sum = converted(sum.clamp(-PEAK, PEAK));
            sample[0] += sum & left;
            sample[1] += sum & right;
        }
        (self.before, self.second) = (before, second);
        for (operator, phase) in self.operators.iter_mut().zip(phases) {
            operator.phase = phase;
        }
    }

    #[cfg(test)]
    pub(super) fn forget_sound(&mut self) {
        (self.before, self.second) = ([0; 2], 0);
    }

    /// Repairs values from a damaged state.
    pub(super) fn limit(&mut self) {
        self.stale = true;
        self.algorithm &= 7;
        self.feedback &= 7;
        for operator in &mut self.operators {
            operator.envelope.limit();
            operator.phase &= 0xF_FFFF;
            operator.total_level &= 0x7F;
            operator.multiple &= 0xF;
            operator.key_scale &= 3;
        }
        for wave in self.before.iter_mut().chain([&mut self.second]) {
            *wave = (*wave).clamp(-PEAK - 1, PEAK);
        }
    }
}
