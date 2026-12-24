//! One of the 18 wave makers with its envelope.

use nostyra_core_kit::state_fields;

use super::tables::{MULTIPLES, PATTERNS, QUIETER};

/// Attenuation at which an envelope ends, in steps of 0.375 dB.
pub(super) const SILENT: u8 = 127;

/// Dies away quickly before the next tone starts.
const DAMP: u8 = 0;
const ATTACK: u8 = 1;
const DECAY: u8 = 2;
const SUSTAIN: u8 = 3;
const RELEASE: u8 = 4;

#[derive(Clone, Copy)]
pub(super) struct Slot {
    level: u8,
    stage: u8,
    /// 19 bits count.
    pub(super) phase: u32,
    pub(super) pressed: bool,

    // The rest follows from the registers and is not part of the state.
    /// Added to the phase per sample.
    pub(super) step: u32,
    /// Rate for each stage.
    rates: [u8; 5],
    sustain_level: u8,
    /// Attenuation besides the envelope.
    pub(super) loss: u32,
    pub(super) tremolo: bool,
    /// The lower half of the wave is flat.
    pub(super) half: bool,
}

state_fields!(Slot: level, stage, phase, pressed);

impl Default for Slot {
    fn default() -> Self {
        Self {
            level: SILENT,
            stage: RELEASE,
            phase: 0,
            pressed: false,
            step: 0,
            rates: [0; 5],
            sustain_level: 0,
            loss: 0,
            tremolo: false,
            half: false,
        }
    }
}

/// What an instrument says about a slot, and the channel's setting for it.
pub(super) struct Setting {
    /// Registers 0 or 1, 2 or 3, 4 or 5, 6 or 7.
    pub(super) bytes: [u8; 4],
    /// Octave in bits 9 to 11.
    pub(super) frequency: u16,
    pub(super) sustain: bool,
    pub(super) loss: u32,
    pub(super) half: bool,
    /// How far vibrato is, -2 to 2 quarters of the upper three bits.
    pub(super) bend: i32,
    /// Modulators stand still when the key is up.
    pub(super) releases: bool,
}

impl Slot {
    pub(super) fn set(&mut self, setting: &Setting) {
        let [control, scale, attack_decay, sustain_release] = setting.bytes;
        let number = u32::from(setting.frequency & 0x1FF);
        let octave = u32::from(setting.frequency >> 9 & 7);
        let bend = if control & 0x40 != 0 {
            ((number >> 6) as i32 * setting.bend) >> 1
        } else {
            0
        };
        let tone = (number as i32 * 2 + bend) as u32;
        self.step = ((tone * MULTIPLES[usize::from(control & 0xF)]) << octave) >> 2;
        let height = (octave << 1 | number >> 8) as u8;
        let faster = if control & 0x10 != 0 {
            height
        } else {
            height >> 2
        };
        let rate = |value: u8| match value {
            0 => 0,
            value => (value * 4 + faster).min(63),
        };
        let release = sustain_release & 0xF;
        let holds = control & 0x20 != 0;
        self.rates = [
            rate(12),
            rate(attack_decay >> 4),
            rate(attack_decay & 0xF),
            if holds { 0 } else { rate(release) },
            match (setting.releases, setting.sustain, holds) {
                (false, ..) => 0,
                (true, true, _) => rate(5),
                (true, false, true) => rate(release),
                (true, false, false) => rate(7),
            },
        ];
        self.sustain_level = (sustain_release >> 4) * 8;
        let quieter = i32::from(QUIETER[(number >> 5) as usize]) - 8 * (8 - octave as i32);
        let quieter = match scale >> 6 {
            0 => 0,
            by => (quieter.max(0) as u32 * 2) >> (3 - by),
        };
        self.loss = setting.loss + quieter;
        self.tremolo = control & 0x80 != 0;
        self.half = setting.half;
    }

    pub(super) fn press(&mut self, on: bool) {
        if on && !self.pressed {
            self.stage = DAMP;
        } else if !on && self.pressed {
            self.stage = RELEASE;
        }
        self.pressed = on;
    }

    pub(super) fn is_silent(&self) -> bool {
        self.level >= SILENT
    }

    /// Whether nothing changes until a key is pressed.
    pub(super) fn rests(&self) -> bool {
        self.stage == RELEASE && self.is_silent()
    }

    pub(super) fn level(&self) -> u32 {
        u32::from(self.level)
    }

    fn rate(&self) -> u8 {
        self.rates[usize::from(self.stage.min(RELEASE))]
    }

    /// On how many of the counter's lowest bits the next change waits.
    pub(super) fn waits_for(&self) -> Option<u32> {
        let rate = self.rate();
        if self.stage == DAMP && self.is_silent() {
            Some(0)
        } else if rate < 4 || self.is_silent() && self.stage != ATTACK {
            None
        } else {
            Some(13_u32.saturating_sub(u32::from(rate >> 2)))
        }
    }

    #[inline]
    pub(super) fn tick(&mut self, counter: u32) {
        if self.stage == DAMP && self.is_silent() {
            self.stage = ATTACK;
            self.phase = 0;
            if self.rates[usize::from(ATTACK)] >= 60 {
                self.attack_done();
            }
            return;
        }
        let rate = self.rate();
        let shift = 13_u32.saturating_sub(u32::from(rate >> 2));
        if rate < 4 || counter & ((1 << shift) - 1) != 0 {
            return;
        }
        let pattern = PATTERNS[usize::from(rate & 3)][(counter >> shift & 7) as usize];
        let step = match rate {
            60.. => 2,
            56.. => 1 + pattern,
            _ => pattern,
        };
        if self.stage == ATTACK {
            let level = i32::from(self.level);
            self.level = (level + ((!level * i32::from(step)) >> 2)).max(0) as u8;
            if self.level == 0 {
                self.attack_done();
            }
        } else {
            self.level = (self.level + step).min(SILENT);
        }
        if self.stage == DECAY && self.level >= self.sustain_level {
            self.stage = SUSTAIN;
        }
    }

    fn attack_done(&mut self) {
        self.level = 0;
        self.stage = if self.sustain_level == 0 {
            SUSTAIN
        } else {
            DECAY
        };
    }

    /// Repairs values from a damaged state.
    pub(super) fn limit(&mut self) {
        self.level = self.level.min(SILENT);
        self.stage = self.stage.min(RELEASE);
        self.phase &= 0x7_FFFF;
    }
}
