//! The two sound channels.
//!
//! Each has a divider and two shift registers: one of 5 bits that makes noise, and one of 4
//! bits whose last bit is what one hears. AUDC picks when the second is clocked and what
//! goes into it. The sound changes at two points of every line, so that is also the rate of
//! the samples: nothing is lost and nothing has to be filtered.

/// Colour clocks of a line at which something happens: in turn, the noise register's input is
/// settled, the level is sampled, and the shift registers are clocked.
pub const POINTS: [i32; 6] = [24, 84, 90, 180, 201, 207];
/// A frame of the longest kind, and some more.
const LENGTH: usize = 1024;

/// Bits 0-3 of a register state are the pulse register, 4-8 the noise register.
const STATES: usize = 1 << 9;
/// The upper half of AUDC picks what goes into the pulse register; if it is 0, nothing does.
const SOURCES: usize = 5;
const NOTHING: usize = 4;

/// What the registers hold after the next clock, for each AUDC when it was settled what goes
/// into the noise register, and for what goes into the pulse register now.
static NEXT: [[[u16; STATES]; SOURCES]; 16] = {
    let mut table = [[[0; STATES]; SOURCES]; 16];
    let mut control = 0;
    while control < 16 {
        let mut source = 0;
        while source < SOURCES {
            let mut state = 0;
            while state < STATES {
                table[control][source][state] = next(control as u16, source as u16, state as u16);
                state += 1;
            }
            source += 1;
        }
        control += 1;
    }
    table
};

const fn next(control: u16, source: u16, state: u16) -> u16 {
    let (pulse, noise) = (state & 0xF, state >> 4);
    let clocking = control & 3;
    // Usually a maximal sequence of 31 steps. With `clocking` 0 both registers form one of
    // 511 steps, and AUDC 0 only fills them with ones.
    let noise_in = if clocking != 0 {
        noise == 0 || (noise ^ noise >> 2) & 1 != 0
    } else if control == 0 {
        true
    } else {
        (noise == 0 && pulse == 0xA) || (noise ^ pulse) & 1 != 0
    };
    let clocked = match clocking {
        0 | 1 => true,
        // Twice in 31 steps.
        2 => noise & 0x1E == 2,
        _ => noise & 1 != 0,
    };
    let pulse_in = match source {
        // A maximal sequence of 15 steps.
        0 => pulse != 0xA && (pulse ^ pulse >> 1) & 1 != 0,
        1 => pulse & 8 == 0,
        2 => noise & 1 == 0,
        // Three steps high, three low.
        3 => pulse & 2 == 0 && pulse & 0xE != 0,
        _ => false,
    };
    let noise = noise >> 1 | (noise_in as u16) << 4;
    let pulse = if clocked {
        !(pulse >> 1) & 7 | (pulse_in as u16) << 3
    } else {
        pulse
    };
    noise << 4 | pulse
}

/// The level for both volumes added up. Each output is a current through a resistor of its
/// own into a common one, so louder adds less.
pub fn level(volume: usize) -> i16 {
    const MOST: f64 = 30.0;
    const RESISTANCE: f64 = 30.0;
    let volume = volume as f64;
    (32767.0 * volume / MOST * (RESISTANCE + MOST) / (RESISTANCE + volume)) as i16
}

#[derive(Clone, Copy, Default)]
pub struct Channel {
    pub control: u8,
    pub frequency: u8,
    pub volume: u8,
    pub divider: u8,
    pub state: u16,
    /// The control that settled what the noise register does next.
    pub settled: u8,
    /// The divider ran out when that was settled.
    pub due: bool,
}

impl Channel {
    #[inline(always)]
    pub fn settle(&mut self) {
        // That is settled right after a clock and waits for the next.
        if self.divider == 0 {
            self.settled = self.control;
        }
        self.due = self.divider == self.frequency;
        self.divider = if self.due {
            0
        } else {
            (self.divider + 1) & 0x1F
        };
    }

    #[inline(always)]
    pub fn clock(&mut self) {
        if self.due {
            let source = match self.control & 0xF {
                0 => NOTHING,
                control => usize::from(control >> 2),
            };
            self.state =
                NEXT[usize::from(self.settled & 0xF)][source][usize::from(self.state) % STATES];
        }
    }

    #[inline(always)]
    pub fn output(&self) -> usize {
        usize::from(self.state & 1) * usize::from(self.volume)
    }

    /// AUDC, AUDF or AUDV.
    pub fn write(&mut self, register: usize, value: u8) {
        match register {
            0 => self.control = value & 0xF,
            1 => self.frequency = value & 0x1F,
            _ => self.volume = value & 0xF,
        }
    }

    pub fn repair(&mut self) {
        self.divider &= 0x1F;
        self.volume &= 0xF;
    }
}

pub struct Audio {
    pub channels: [Channel; 2],
    /// Points of this frame that are over, six per line.
    pub done: i32,
    levels: [i16; 31],
    pub muted: bool,
    /// Volume sums, one per sample.
    volumes: Box<[u8; LENGTH]>,
    count: usize,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            channels: Default::default(),
            done: 0,
            levels: std::array::from_fn(level),
            muted: false,
            volumes: Box::new([0; LENGTH]),
            count: 0,
        }
    }
}

impl Audio {
    /// Runs up to this place in the frame.
    #[inline]
    pub fn run_to(&mut self, line: i32, at: i32) {
        let passed = POINTS.iter().filter(|&&point| at >= point).count() as i32;
        while self.done < POINTS.len() as i32 * line + passed {
            self.done += 1;
            match self.done % 3 {
                0 => self.channels.iter_mut().for_each(Channel::clock),
                1 => self.channels.iter_mut().for_each(Channel::settle),
                _ => self.sample(),
            }
        }
    }

    #[inline(always)]
    fn sample(&mut self) {
        let volume = self.channels[0].output() + self.channels[1].output();
        if let Some(slot) = self.volumes.get_mut(self.count) {
            *slot = volume as u8;
            self.count += 1;
        }
    }

    pub fn write(&mut self, register: usize, value: u8) {
        self.channels[register & 1].write(register >> 1, value);
    }

    /// The next frame begins `lines` lines after this one did.
    pub fn finish_frame(&mut self, lines: i32) {
        self.done -= POINTS.len() as i32 * lines;
    }

    pub fn repair(&mut self) {
        self.done = self.done.clamp(-(POINTS.len() as i32), POINTS.len() as i32);
        self.channels.iter_mut().for_each(Channel::repair);
    }

    /// The sum of both volumes in each sample since the last call.
    pub fn take(&mut self) -> &[u8] {
        &self.volumes[..std::mem::take(&mut self.count)]
    }

    /// Appends stereo samples, two per line.
    pub fn samples(&mut self, out: &mut Vec<i16>) {
        let count = std::mem::take(&mut self.count);
        if self.muted {
            return;
        }
        out.extend(self.volumes[..count].iter().flat_map(|&volume| {
            let level = self.levels[usize::from(volume)];
            [level, level]
        }));
    }
}
