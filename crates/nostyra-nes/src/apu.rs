//! The sound unit in the CPU chip: runs its channels up to a given clock, from one change of
//! the level to the next.

use nostyra_core_kit::state_fields;

use crate::apu_channels::{Length, Noise, Pulse, Triangle};
use crate::apu_dmc::Dmc;
use crate::console::NEVER;
use crate::expansion_audio::Expansion;
use crate::synth::Synth;

/// The loudest the console itself gets.
const FULL_SCALE: f64 = 24_000.0;

/// Clocks after the start of the sequence and what happens then.
struct Sequence {
    steps: [(i32, u8); 6],
    length: i32,
}

const QUARTER: u8 = 1;
const HALF: u8 = 2;
const IRQ: u8 = 4;

const fn sequences(quarter: [i32; 5]) -> [Sequence; 2] {
    let [a, b, c, d, e] = quarter;
    [
        Sequence {
            steps: [
                (a, QUARTER),
                (b, QUARTER | HALF),
                (c, QUARTER),
                (d, IRQ),
                (d + 1, QUARTER | HALF | IRQ),
                (d + 2, IRQ),
            ],
            length: d + 2,
        },
        Sequence {
            steps: [
                (a, QUARTER),
                (b, QUARTER | HALF),
                (c, QUARTER),
                (e, QUARTER | HALF),
                (e + 1, 0),
                (e + 1, 0),
            ],
            length: e + 1,
        },
    ]
}

const NTSC: [Sequence; 2] = sequences([7457, 14_913, 22_371, 29_828, 37_281]);
const PAL: [Sequence; 2] = sequences([8313, 16_627, 24_939, 33_252, 41_565]);

/// Clocks envelopes, sweeps and lengths, and can interrupt the CPU.
#[derive(Default)]
pub struct FrameCounter {
    start: i32,
    step: u8,
    five_steps: bool,
    irq_off: bool,
    pub irq: bool,
}

impl FrameCounter {
    fn sequence(&self, pal: bool) -> &'static Sequence {
        &(if pal { &PAL } else { &NTSC })[usize::from(self.five_steps)]
    }

    fn next(&self, pal: bool) -> i32 {
        self.start + self.sequence(pal).steps[usize::from(self.step)].0
    }
}

pub struct Apu {
    pub pulses: [Pulse; 2],
    pub triangle: Triangle,
    pub noise: Noise,
    pub dmc: Dmc,
    pub frame: FrameCounter,
    pub pal: bool,
    /// Everything before this CPU clock is done.
    pub clock: i32,
    /// Clocks at which fetches for the sample channel try to stop the CPU; `NEVER` if none.
    pub halts: [i32; 2],
    pub synth: Synth,
    /// Level of the two groups of channels as last told to the synthesizer.
    pulse_level: i32,
    other_level: i32,
    pulse_levels: [i32; 31],
    other_levels: Box<[i32; 203]>,
}

impl Apu {
    pub fn new(cpu_hz: f64, pal: bool) -> Self {
        // The two groups are mixed by resistors, which is not linear.
        let mix = |top: f64, divisor: f64, sum: usize| match sum {
            0 => 0,
            _ => (FULL_SCALE * top / (divisor / sum as f64 + 100.0)).round() as i32,
        };
        Self {
            pulses: Default::default(),
            triangle: Triangle::default(),
            noise: Noise::default(),
            dmc: Dmc::default(),
            frame: FrameCounter::default(),
            pal,
            clock: 0,
            halts: [NEVER; 2],
            synth: Synth::new(cpu_hz),
            pulse_level: 0,
            other_level: 0,
            pulse_levels: std::array::from_fn(|sum| mix(95.88, 8128.0, sum)),
            other_levels: Box::new(std::array::from_fn(|sum| mix(163.67, 24_329.0, sum))),
        }
    }

    pub fn reset(&mut self) {
        self.write_status(0);
        self.frame.irq = false;
        self.dmc.irq = false;
        self.frame.start = self.clock;
        self.frame.step = 0;
    }

    pub fn irq(&self) -> bool {
        self.frame.irq || self.dmc.irq
    }

    /// The next clock at which the channels need the CPU: for a byte or an interrupt.
    pub fn next_event(&self) -> i32 {
        if self.dmc.wants_byte() {
            return self.clock;
        }
        let mut next = self.dmc.next_fetch().unwrap_or(i32::MAX);
        if !(self.frame.five_steps || self.frame.irq_off || self.frame.irq) {
            let steps = &self.frame.sequence(self.pal).steps;
            let irq = usize::from(self.frame.step).max(3);
            next = next.min(self.frame.start + steps[irq].0);
        }
        next
    }

    /// Runs up to `end`; `read` is the CPU's view of memory.
    pub fn run(&mut self, end: i32, expansion: &mut Expansion, read: &dyn Fn(u16) -> u8) {
        while self.clock < end {
            let next = self.frame.next(self.pal);
            let until = next.min(end);
            if self.clock < until {
                self.run_pulses(until);
                self.run_others(until, read);
                expansion.run(self.clock, until, &mut self.synth);
                self.clock = until;
            }
            if next < end {
                self.clock_frame();
            }
        }
    }

    fn clock_frame(&mut self) {
        let sequence = self.frame.sequence(self.pal);
        let actions = sequence.steps[usize::from(self.frame.step)].1;
        if actions & QUARTER != 0 {
            self.clock_quarter();
        }
        if actions & HALF != 0 {
            self.clock_half();
        }
        if actions & IRQ != 0 && !self.frame.irq_off {
            self.frame.irq = true;
        }
        self.frame.step += 1;
        // The last two entries of the five step sequence are its end.
        let last = if self.frame.five_steps { 5 } else { 6 };
        if self.frame.step >= last {
            self.frame.step = 0;
            self.frame.start += sequence.length;
        }
    }

    fn clock_quarter(&mut self) {
        for pulse in &mut self.pulses {
            pulse.envelope.clock(pulse.length.halted);
        }
        self.noise.envelope.clock(self.noise.length.halted);
        self.triangle.clock_linear();
    }

    fn clock_half(&mut self) {
        for (number, pulse) in self.pulses.iter_mut().enumerate() {
            pulse.length.clock();
            pulse.clock_sweep(number == 1);
        }
        self.triangle.length.clock();
        self.noise.length.clock();
    }

    #[inline(always)]
    fn set_pulse_level(&mut self, clock: i32, sum: u8) {
        let level = self.pulse_levels[usize::from(sum.min(30))];
        self.synth.step(clock, level - self.pulse_level);
        self.pulse_level = level;
    }

    fn run_pulses(&mut self, end: i32) {
        let volumes = [
            self.pulses[0].volume(false, true),
            self.pulses[1].volume(true, true),
        ];
        let out = |pulse: &Pulse, volume| if pulse.high() { volume } else { 0 };
        let mut levels = [
            out(&self.pulses[0], volumes[0]),
            out(&self.pulses[1], volumes[1]),
        ];
        self.set_pulse_level(self.clock, levels[0] + levels[1]);
        if !self.synth.muted {
            let mut edges = [(i32::MAX, 0); 2];
            for channel in 0..2 {
                if volumes[channel] > 0 {
                    edges[channel] = self.pulses[channel].next_edge();
                }
            }
            loop {
                let channel = usize::from(edges[1].0 < edges[0].0);
                let (clock, step) = edges[channel];
                if clock >= end {
                    break;
                }
                let pulse = &mut self.pulses[channel];
                pulse.step = step;
                pulse.next = clock + pulse.step_cycles();
                levels[channel] = out(pulse, volumes[channel]);
                edges[channel] = pulse.next_edge();
                self.set_pulse_level(clock, levels[0] + levels[1]);
            }
        }
        for pulse in &mut self.pulses {
            pulse.skip_to(end);
        }
    }

    #[inline(always)]
    fn set_other_level(&mut self, clock: i32, noise_volume: u8) {
        let noise = if self.noise.shift & 1 == 0 {
            noise_volume
        } else {
            0
        };
        let sum = 3 * usize::from(self.triangle.level())
            + 2 * usize::from(noise & 0xF)
            + usize::from(self.dmc.level);
        let level = self.other_levels[sum.min(202)];
        self.synth.step(clock, level - self.other_level);
        self.other_level = level;
    }

    fn run_others(&mut self, end: i32, read: &dyn Fn(u16) -> u8) {
        let noise_volume = if self.synth.muted {
            0
        } else {
            self.noise.volume()
        };
        if self.dmc.wants_byte() {
            self.fetch_sample(read);
        }
        let triangle = self.triangle.runs() && !self.synth.muted;
        let dmc = self.dmc.plays();
        self.set_other_level(self.clock, noise_volume);
        loop {
            let triangle_at = if triangle {
                self.triangle.next
            } else {
                i32::MAX
            };
            let noise_at = if noise_volume > 0 {
                self.noise.next
            } else {
                i32::MAX
            };
            let dmc_at = if dmc { self.dmc.next } else { i32::MAX };
            let clock = triangle_at.min(noise_at).min(dmc_at);
            if clock >= end {
                break;
            }
            if clock == triangle_at {
                self.triangle.step = (self.triangle.step + 1) & 31;
                self.triangle.next += self.triangle.step_cycles();
            }
            if clock == noise_at {
                self.noise.clock();
            }
            if clock == dmc_at && self.dmc.clock() && self.dmc.wants_byte() {
                self.request_halt(clock + 1);
                self.fetch_sample(read);
            }
            self.set_other_level(clock, noise_volume);
        }
        self.triangle.skip_to(end);
        self.noise.skip_to(end);
        self.dmc.skip_to(end);
    }

    fn fetch_sample(&mut self, read: &dyn Fn(u16) -> u8) {
        self.dmc.take_byte(read(self.dmc.address));
    }

    fn request_halt(&mut self, clock: i32) {
        if self.halts[0] == NEVER {
            self.halts[0] = clock;
        } else {
            self.halts[1] = clock.max(self.halts[0]);
        }
    }

    /// When the next fetch will try to stop the CPU if nothing changes.
    #[inline(always)]
    pub fn next_halt(&self) -> i32 {
        if self.halts[0] != NEVER {
            return self.halts[0];
        }
        self.dmc.next_fetch().map_or(NEVER, |clock| clock + 1)
    }

    /// The channels are at `clock` already. `odd`: whether this is an odd CPU cycle.
    pub fn write(&mut self, address: u16, value: u8, clock: i32, odd: bool) {
        let register = address & 3;
        if address < 0x4010 && self.frame.next(self.pal) == clock {
            self.write_while_clocked(address, value);
            return;
        }
        match address {
            0x4000..=0x4003 => self.pulses[0].write(register, value),
            0x4004..=0x4007 => self.pulses[1].write(register, value),
            0x4008..=0x400B => self.triangle.write(register, value),
            0x400C..=0x400F => self.noise.write(register, value, self.pal),
            0x4010..=0x4013 => self.dmc.write(register, value, self.pal),
            0x4015 => {
                self.write_status(value);
                if self.dmc.wants_byte() {
                    // In a get cycle.
                    self.request_halt(clock + if odd { 4 } else { 3 });
                }
            }
            0x4017 => {
                self.frame.five_steps = value & 0x80 != 0;
                self.frame.irq_off = value & 0x40 != 0;
                self.frame.irq &= !self.frame.irq_off;
                self.frame.step = 0;
                self.frame.start = clock + if odd { 3 } else { 2 };
                if self.frame.five_steps {
                    self.clock_quarter();
                    self.clock_half();
                }
            }
            _ => {}
        }
    }

    /// Lengths and envelopes are clocked in the cycle of the write: that comes first, and a
    /// length that counts is then not loaded.
    fn write_while_clocked(&mut self, address: u16, value: u8) {
        let channel = usize::from(address >> 2 & 3);
        let before = self.length(channel).left;
        self.clock_frame();
        let after = self.length(channel).left;
        self.write(address, value, i32::MIN, false);
        if address & 3 == 3 && before > 0 && after != before {
            self.length(channel).left = after;
        }
    }

    fn length(&mut self, channel: usize) -> &mut Length {
        match channel {
            0 | 1 => &mut self.pulses[channel].length,
            2 => &mut self.triangle.length,
            _ => &mut self.noise.length,
        }
    }

    fn write_status(&mut self, value: u8) {
        self.pulses[0].length.enable(value & 1 != 0);
        self.pulses[1].length.enable(value & 2 != 0);
        self.triangle.length.enable(value & 4 != 0);
        self.noise.length.enable(value & 8 != 0);
        self.dmc.enable(value & 0x10 != 0);
    }

    pub fn read_status(&mut self) -> u8 {
        let bit = |set: bool, bit: u8| u8::from(set) << bit;
        bit(self.pulses[0].length.left > 0, 0)
            | bit(self.pulses[1].length.left > 0, 1)
            | bit(self.triangle.length.left > 0, 2)
            | bit(self.noise.length.left > 0, 3)
            | bit(self.dmc.bytes_left > 0, 4)
            | bit(std::mem::take(&mut self.frame.irq), 6)
            | bit(self.dmc.irq, 7)
    }

    /// The clock starts again at `cycles` less.
    pub fn finish_frame(&mut self, cycles: i32) {
        self.synth.finish_frame(cycles);
        self.clock -= cycles;
        self.frame.start -= cycles;
        for pulse in &mut self.pulses {
            pulse.next -= cycles;
        }
        self.triangle.next -= cycles;
        self.noise.next -= cycles;
        self.dmc.next -= cycles;
        for halt in self.halts.iter_mut().filter(|halt| **halt != NEVER) {
            *halt -= cycles;
        }
    }

    /// Sound on or off. The channels run either way.
    /// True if that is a change: the sound then starts from silence.
    pub fn set_muted(&mut self, muted: bool) -> bool {
        let changes = self.synth.muted != muted;
        if changes {
            self.synth.muted = muted;
            self.restart_sound();
        }
        changes
    }

    fn restart_sound(&mut self) {
        self.synth.restart();
        (self.pulse_level, self.other_level) = (0, 0);
    }

    /// After loading a state, which may be damaged; the console's clock is `now`.
    pub fn repair_state(&mut self, now: i32) {
        const LONGEST: i32 = 0x1_0000;
        self.clock = self.clock.clamp(now - 0x1000, now);
        let soon = self.clock..=self.clock + LONGEST;
        for pulse in &mut self.pulses {
            pulse.repair();
            pulse.next = pulse.next.clamp(*soon.start(), *soon.end());
        }
        self.triangle.period &= 0x7FF;
        self.triangle.step &= 31;
        self.triangle.next = self.triangle.next.clamp(*soon.start(), *soon.end());
        self.noise.envelope.repair();
        self.noise.period = self.noise.period.max(4);
        self.noise.shift &= 0x7FFF;
        self.noise.next = self.noise.next.clamp(*soon.start(), *soon.end());
        self.dmc.period = self.dmc.period.max(50);
        self.dmc.level &= 0x7F;
        self.dmc.bits_left = self.dmc.bits_left.clamp(1, 8);
        self.dmc.next = self.dmc.next.clamp(*soon.start(), *soon.end());
        for halt in self.halts.iter_mut().filter(|halt| **halt != NEVER) {
            *halt = (*halt).clamp(now - 8, now + 8);
        }
        self.frame.step = self
            .frame
            .step
            .min(if self.frame.five_steps { 4 } else { 5 });
        self.frame.start = self.frame.start.clamp(self.clock - LONGEST, self.clock + 8);
        // A step that should be over already would never come.
        self.frame.start += (self.clock - self.frame.next(self.pal)).max(0);
        self.restart_sound();
    }
}

state_fields!(FrameCounter: start, step, five_steps, irq_off, irq);
