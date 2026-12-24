//! The pulse, triangle and noise channels.

use nostyra_core_kit::state_fields;

const LENGTHS: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22,
    192, 24, 72, 26, 16, 28, 32, 30,
];

/// Counts down while the note lasts.
#[derive(Clone, Default)]
pub struct Length {
    pub enabled: bool,
    pub halted: bool,
    pub left: u8,
}

impl Length {
    pub fn load(&mut self, value: u8) {
        if self.enabled {
            self.left = LENGTHS[usize::from(value >> 3)];
        }
    }

    pub fn enable(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.left = 0;
        }
    }

    pub fn clock(&mut self) {
        if !self.halted {
            self.left = self.left.saturating_sub(1);
        }
    }
}

#[derive(Clone, Default)]
pub struct Envelope {
    pub start: bool,
    pub constant: bool,
    pub period: u8,
    pub divider: u8,
    pub decay: u8,
}

impl Envelope {
    pub fn write(&mut self, value: u8) {
        self.constant = value & 0x10 != 0;
        self.period = value & 0xF;
    }

    pub fn clock(&mut self, looping: bool) {
        if self.start {
            self.start = false;
            self.decay = 15;
            self.divider = self.period;
        } else if self.divider > 0 {
            self.divider -= 1;
        } else {
            self.divider = self.period;
            if self.decay > 0 {
                self.decay -= 1;
            } else if looping {
                self.decay = 15;
            }
        }
    }

    pub fn repair(&mut self) {
        self.period &= 0xF;
        self.decay &= 0xF;
    }

    pub fn volume(&self) -> u8 {
        if self.constant {
            self.period
        } else {
            self.decay
        }
    }
}

/// Bit n: the wave is high in step n.
const DUTIES: [u8; 4] = [0b0000_0010, 0b0000_0110, 0b0001_1110, 0b1111_1001];

#[derive(Clone, Default)]
pub struct Pulse {
    pub length: Length,
    pub envelope: Envelope,
    pub duty: u8,
    /// 0 to 7, counted upwards.
    pub step: u8,
    pub period: u16,
    /// Clock of the next step.
    pub next: i32,
    pub sweep: u8,
    pub sweep_divider: u8,
    pub sweep_reload: bool,
}

impl Pulse {
    /// CPU cycles per step.
    #[inline(always)]
    pub fn step_cycles(&self) -> i32 {
        2 * (i32::from(self.period) + 1)
    }

    /// `second`: the second channel subtracts a little less when sweeping up.
    fn sweep_target(&self, second: bool) -> u16 {
        let change = self.period >> (self.sweep & 7);
        if self.sweep & 8 != 0 {
            self.period.saturating_sub(change + u16::from(!second))
        } else {
            self.period + change
        }
    }

    pub fn clock_sweep(&mut self, second: bool) {
        let target = self.sweep_target(second);
        let active = self.sweep & 0x80 != 0 && self.sweep & 7 != 0;
        if self.sweep_divider == 0 && active && self.period >= 8 && target < 0x800 {
            self.period = target;
        }
        if self.sweep_divider == 0 || self.sweep_reload {
            self.sweep_divider = self.sweep >> 4 & 7;
            self.sweep_reload = false;
        } else {
            self.sweep_divider -= 1;
        }
    }

    /// 0 if the channel is silent whatever its step. `sweeps`: a period that the sweep unit
    /// would take out of range silences it, too (the MMC5's channels have none).
    pub fn volume(&self, second: bool, sweeps: bool) -> u8 {
        let muted = sweeps && (self.period < 8 || self.sweep_target(second) >= 0x800);
        if self.length.left == 0 || muted {
            0
        } else {
            self.envelope.volume()
        }
    }

    #[inline(always)]
    pub fn high(&self) -> bool {
        DUTIES[usize::from(self.duty & 3)] >> (self.step & 7) & 1 != 0
    }

    /// The clock at which the wave changes next, and the step it is in then.
    #[inline(always)]
    pub fn next_edge(&self) -> (i32, u8) {
        let mut steps = 0;
        let mut probe = self.step;
        let high = self.high();
        let duty = DUTIES[usize::from(self.duty & 3)];
        while steps < 7 {
            probe = (probe + 1) & 7;
            if (duty >> probe & 1 != 0) != high {
                break;
            }
            steps += 1;
        }
        (self.next + steps * self.step_cycles(), probe)
    }

    /// Brings values from a damaged state into range, apart from `next`.
    pub fn repair(&mut self) {
        self.period &= 0x7FF;
        self.step &= 7;
        self.envelope.repair();
    }

    /// Lets the time up to `end` pass.
    #[inline(always)]
    pub fn skip_to(&mut self, end: i32) {
        if self.next < end {
            let cycles = self.step_cycles();
            let steps = (end - self.next + cycles - 1) / cycles;
            self.step = (i32::from(self.step) + steps) as u8 & 7;
            self.next += steps * cycles;
        }
    }

    pub fn write(&mut self, register: u16, value: u8) {
        match register {
            0 => {
                self.duty = value >> 6;
                self.length.halted = value & 0x20 != 0;
                self.envelope.write(value);
            }
            1 => {
                self.sweep = value;
                self.sweep_reload = true;
            }
            2 => self.period = self.period & 0x700 | u16::from(value),
            _ => {
                self.period = self.period & 0xFF | u16::from(value & 7) << 8;
                self.length.load(value);
                self.envelope.start = true;
                self.step = 0;
            }
        }
    }
}

#[derive(Default)]
pub struct Triangle {
    pub length: Length,
    pub linear: u8,
    pub linear_period: u8,
    pub linear_reload: bool,
    pub period: u16,
    /// 0 to 31.
    pub step: u8,
    pub next: i32,
}

impl Triangle {
    #[inline(always)]
    pub fn step_cycles(&self) -> i32 {
        i32::from(self.period) + 1
    }

    /// Periods this short are far beyond hearing: the wave stands still instead.
    #[inline(always)]
    pub fn runs(&self) -> bool {
        self.length.left > 0 && self.linear > 0 && self.period >= 2
    }

    #[inline(always)]
    pub fn level(&self) -> u8 {
        if self.step < 16 {
            15 - self.step
        } else {
            self.step - 16
        }
    }

    pub fn clock_linear(&mut self) {
        if self.linear_reload {
            self.linear = self.linear_period;
        } else {
            self.linear = self.linear.saturating_sub(1);
        }
        if !self.length.halted {
            self.linear_reload = false;
        }
    }

    /// Lets the time up to `end` pass. The timer runs even if the wave stands still.
    pub fn skip_to(&mut self, end: i32) {
        if self.next < end {
            let cycles = self.step_cycles();
            let steps = (end - self.next + cycles - 1) / cycles;
            self.next += steps * cycles;
            if self.runs() {
                self.step = (i32::from(self.step) + steps) as u8 & 31;
            }
        }
    }

    pub fn write(&mut self, register: u16, value: u8) {
        match register {
            0 => {
                self.length.halted = value & 0x80 != 0;
                self.linear_period = value & 0x7F;
            }
            2 => self.period = self.period & 0x700 | u16::from(value),
            3 => {
                self.period = self.period & 0xFF | u16::from(value & 7) << 8;
                self.length.load(value);
                self.linear_reload = true;
            }
            _ => {}
        }
    }
}

const NOISE_NTSC: [u16; 16] = [
    4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068,
];
const NOISE_PAL: [u16; 16] = [
    4, 8, 14, 30, 60, 88, 118, 148, 188, 236, 354, 472, 708, 944, 1890, 3778,
];

pub struct Noise {
    pub length: Length,
    pub envelope: Envelope,
    pub short: bool,
    pub period: u16,
    /// 15 bits; the lowest one silences the channel.
    pub shift: u16,
    pub next: i32,
}

impl Default for Noise {
    fn default() -> Self {
        Self {
            length: Length::default(),
            envelope: Envelope::default(),
            short: false,
            period: NOISE_NTSC[0],
            shift: 1,
            next: 0,
        }
    }
}

impl Noise {
    pub fn volume(&self) -> u8 {
        if self.length.left == 0 {
            0
        } else {
            self.envelope.volume()
        }
    }

    #[inline(always)]
    pub fn clock(&mut self) {
        self.shift_by(1);
        self.next += i32::from(self.period);
    }

    /// As many steps at once as have their feedback in the register already.
    #[inline(always)]
    fn shift_by(&mut self, steps: u32) {
        let tap = if self.short { 6 } else { 1 };
        let feedback = (self.shift ^ self.shift >> tap) & ((1 << steps) - 1);
        self.shift = self.shift >> steps | feedback << (15 - steps);
    }

    pub fn skip_to(&mut self, end: i32) {
        if self.next >= end {
            return;
        }
        let period = i32::from(self.period);
        let mut steps = (end - self.next + period - 1) / period;
        self.next += steps * period;
        let most = if self.short { 9 } else { 14 };
        while steps > 0 {
            let some = steps.min(most);
            self.shift_by(some as u32);
            steps -= some;
        }
    }

    pub fn write(&mut self, register: u16, value: u8, pal: bool) {
        match register {
            0 => {
                self.length.halted = value & 0x20 != 0;
                self.envelope.write(value);
            }
            2 => {
                self.short = value & 0x80 != 0;
                let periods = if pal { NOISE_PAL } else { NOISE_NTSC };
                self.period = periods[usize::from(value & 0xF)];
            }
            3 => {
                self.length.load(value);
                self.envelope.start = true;
            }
            _ => {}
        }
    }
}

state_fields!(Length: enabled, halted, left);
state_fields!(Envelope: start, constant, period, divider, decay);
state_fields!(Pulse: length, envelope, duty, step, period, next, sweep, sweep_divider, sweep_reload);
state_fields!(Triangle: length, linear, linear_period, linear_reload, period, step, next);
state_fields!(Noise: length, envelope, short, period, shift, next);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_skips_like_it_steps() {
        for short in [false, true] {
            for cycles in [1, 4, 5, 100, 1000, 12_345] {
                let mut noise = Noise {
                    short,
                    shift: 0x2A5B,
                    next: 3,
                    ..Noise::default()
                };
                let (mut shift, mut next) = (noise.shift, noise.next);
                while next < cycles {
                    let bit = (shift ^ shift >> if short { 6 } else { 1 }) & 1;
                    shift = shift >> 1 | bit << 14;
                    next += 4;
                }
                noise.skip_to(cycles);
                assert_eq!((noise.shift, noise.next), (shift, next));
            }
        }
    }

    #[test]
    fn pulse_edges_match_its_steps() {
        for duty in 0..4 {
            for step in 0..8 {
                let pulse = Pulse {
                    duty,
                    step,
                    period: 9,
                    next: 5,
                    ..Pulse::default()
                };
                let mut slow = pulse.clone();
                let high = slow.high();
                while slow.high() == high {
                    let end = slow.next + 1;
                    slow.skip_to(end);
                }
                let (clock, to) = pulse.next_edge();
                assert_eq!((clock + 20, to), (slow.next, slow.step));
            }
        }
    }
}
