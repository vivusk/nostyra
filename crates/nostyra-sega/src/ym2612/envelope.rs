//! How the loudness of an operator develops. All envelopes share one counter, which moves
//! every three samples.

use nostyra_core_kit::state_fields;

pub(super) const SILENT: u16 = 0x3FF;

/// What a tick adds, by the lower two bits of the rate and three of the counter.
const PATTERNS: [[u8; 8]; 4] = [
    [0, 1, 0, 1, 0, 1, 0, 1],
    [0, 1, 0, 1, 1, 1, 0, 1],
    [0, 1, 1, 1, 0, 1, 1, 1],
    [0, 1, 1, 1, 1, 1, 1, 1],
];

/// When fast rates add twice as much.
const DOUBLES: [[u8; 8]; 4] = [
    [0; 8],
    [0, 0, 0, 1, 0, 0, 0, 1],
    [0, 1, 0, 1, 0, 1, 0, 1],
    [0, 1, 1, 1, 0, 1, 1, 1],
];

#[derive(Clone, Copy)]
pub(super) struct EnvelopeClock {
    /// Twelve bits, never 0.
    pub(super) counter: u16,
    /// Samples since the last tick, 0 to 2; at 0 the next one is due.
    pub(super) part: u8,
}

state_fields!(EnvelopeClock: counter, part);

impl Default for EnvelopeClock {
    fn default() -> Self {
        Self {
            counter: 1,
            part: 0,
        }
    }
}

impl EnvelopeClock {
    pub(super) fn tick(&mut self) {
        self.counter = if self.counter >= 0xFFF {
            1
        } else {
            self.counter + 1
        };
    }

    pub(super) fn advance(&mut self, samples: i32) {
        let first = (3 - i32::from(self.part)) % 3;
        let ticks = (samples - first + 2) / 3;
        self.part = ((i32::from(self.part) + samples) % 3) as u8;
        self.counter = ((i32::from(self.counter) - 1 + ticks) % 0xFFF + 1) as u16;
    }

    pub(super) fn limit(&mut self) {
        self.counter = self.counter.clamp(1, 0xFFF);
        self.part %= 3;
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Stage {
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

/// Bits of the register for repeating envelopes.
const REPEAT: u8 = 8;
const UPWARDS: u8 = 4;
const ALTERNATE: u8 = 2;
const HOLD: u8 = 1;

#[derive(Clone)]
pub(super) struct Envelope {
    /// Attenuation, ten bits.
    pub(super) level: u16,
    pub(super) stage: u8,
    /// Attack, decay, sustain and release, five bits each.
    pub(super) rates: [u8; 4],
    /// Where the decay ends.
    pub(super) sustain_level: u16,
    pub(super) repeat: u8,
    pub(super) upside_down: bool,
    /// Rates after scaling by the tone's height, for each stage; not part of the state.
    pub(super) scaled: [u8; 4],
}

state_fields!(Envelope: level, stage, rates, sustain_level, repeat, upside_down);

impl Default for Envelope {
    fn default() -> Self {
        Self {
            level: SILENT,
            stage: Stage::Release as u8,
            rates: [0, 0, 0, 1],
            sustain_level: 0,
            repeat: 0,
            upside_down: false,
            scaled: [0; 4],
        }
    }
}

impl Envelope {
    fn stage(&self) -> Stage {
        match self.stage {
            0 => Stage::Attack,
            1 => Stage::Decay,
            2 => Stage::Sustain,
            _ => Stage::Release,
        }
    }

    pub(super) fn scale(&mut self, by: u8) {
        self.scaled = self.rates.map(|rate| match rate {
            0 => 0,
            rate => (rate * 2 + by).min(63),
        });
    }

    fn repeats(&self) -> bool {
        self.repeat & REPEAT != 0
    }

    pub(super) fn press(&mut self) {
        self.upside_down = false;
        self.attack();
    }

    fn attack(&mut self) {
        self.stage = Stage::Attack as u8;
        if self.scaled[0] >= 62 {
            self.level = 0;
            self.attack_done();
        }
    }

    fn attack_done(&mut self) {
        let next = if self.sustain_level == 0 {
            Stage::Sustain
        } else {
            Stage::Decay
        };
        self.stage = next as u8;
    }

    pub(super) fn release(&mut self) {
        if self.stage() != Stage::Release {
            self.level = self.attenuation();
            self.stage = Stage::Release as u8;
        }
    }

    /// What the operator gets to hear of it.
    #[inline]
    pub(super) fn attenuation(&self) -> u16 {
        let upwards = self.upside_down != (self.repeat & UPWARDS != 0);
        if self.repeats() && upwards && self.stage() != Stage::Release {
            0x200_u16.wrapping_sub(self.level) & SILENT
        } else {
            self.level
        }
    }

    /// On how many of the counter's lowest bits the next change waits; `None` if nothing
    /// will change.
    #[inline]
    pub(super) fn waits_for(&self) -> Option<u32> {
        let rate = self.scaled[usize::from(self.stage & 3)];
        let still = rate < 2 || self.level >= SILENT && self.stage() != Stage::Attack;
        if still {
            None
        } else {
            Some(11_u32.saturating_sub(u32::from(rate >> 2)))
        }
    }

    pub(super) fn tick(&mut self, counter: u16) {
        let rate = self.scaled[usize::from(self.stage & 3)];
        let shift = 11_u32.saturating_sub(u32::from(rate >> 2));
        if rate < 2 || u32::from(counter) & ((1 << shift) - 1) != 0 {
            return;
        }
        let (row, column) = (usize::from(rate & 3), usize::from(counter >> shift & 7));
        let step = match rate {
            60.. => 8,
            48.. => 1_u16 << (rate / 4 - 12 + DOUBLES[row][column]),
            _ => PATTERNS[row][column].into(),
        };
        match self.stage() {
            Stage::Attack => {
                if rate < 62 {
                    let level = i32::from(self.level);
                    self.level = (level + ((-(level + 1) * i32::from(step)) >> 4)).max(0) as u16;
                }
                if self.level == 0 {
                    self.attack_done();
                }
            }
            stage => {
                self.level += match (self.repeats(), self.level) {
                    (false, _) => step,
                    (true, ..0x200) => step * 4,
                    (true, _) => 0,
                };
                self.level = self.level.min(SILENT);
                if stage == Stage::Decay && self.level >= self.sustain_level {
                    self.stage = Stage::Sustain as u8;
                }
            }
        }
    }

    /// Whether a repeating envelope has reached its end. With a slow attack it still has
    /// for some samples after it has started over.
    #[inline]
    pub(super) fn is_at_end(&self) -> bool {
        self.repeats() && self.level >= 0x200
    }

    /// Whether [`turn`](Self::turn) does something new at every sample.
    #[inline]
    pub(super) fn turns_again(&self) -> bool {
        self.is_at_end() && self.repeat & HOLD == 0 && self.stage() != Stage::Release
    }

    /// Goes on after the end. Returns whether the wave starts over.
    pub(super) fn turn(&mut self) -> bool {
        if self.stage() == Stage::Release {
            self.level = SILENT;
            return false;
        }
        let alternate = self.repeat & ALTERNATE != 0;
        if self.repeat & HOLD != 0 {
            self.upside_down |= alternate;
            let upwards = self.upside_down != (self.repeat & UPWARDS != 0);
            if self.stage() != Stage::Attack && !upwards {
                self.level = SILENT;
            }
            return false;
        }
        self.upside_down ^= alternate;
        if self.stage() != Stage::Attack {
            self.attack();
        }
        !alternate
    }

    pub(super) fn limit(&mut self) {
        self.level &= SILENT;
        self.stage &= 3;
        self.rates = self.rates.map(|rate| rate & 0x1F);
        self.sustain_level &= SILENT;
    }
}
