//! Volumes that change by themselves: the four phases of a voice, and sweeps. The same as
//! in the PlayStation before (psx-spx, "SPU Volume and ADSR Generator").

/// A value at a volume, which is a fraction of 0x8000.
#[inline(always)]
pub fn scale(value: i32, volume: i32) -> i32 {
    (value * volume) >> 15
}

/// How a level changes: linearly or not, up or down, and how fast.
#[derive(Clone, Copy)]
pub struct Rate {
    is_exponential: bool,
    falls: bool,
    /// The level is below 0, and "up" leads away from 0.
    is_negative: bool,
    shift: u32,
    step: i32,
    /// All bits of the rate are set.
    never: bool,
}

impl Rate {
    /// From seven bits: the shift, and two for the step.
    fn new(bits: u16, is_exponential: bool, falls: bool) -> Self {
        Self {
            is_exponential,
            falls,
            is_negative: false,
            shift: u32::from(bits >> 2 & 31),
            step: 7 - i32::from(bits & 3),
            never: bits & 0x7F == 0x7F,
        }
    }

    pub fn attack(low: u16) -> Self {
        Self::new(low >> 8, low & 0x8000 != 0, false)
    }

    pub fn decay(low: u16) -> Self {
        Self::new((low >> 4 & 15) << 2, true, true)
    }

    pub fn sustain(high: u16) -> Self {
        Self::new(high >> 6, high & 0x8000 != 0, high & 0x4000 != 0)
    }

    pub fn release(high: u16) -> Self {
        Self {
            never: high & 31 == 31,
            ..Self::new((high & 31) << 2, high & 0x20 != 0, true)
        }
    }

    pub fn sweep(register: u16) -> Self {
        let (is_exponential, falls) = (register & 0x4000 != 0, register & 0x2000 != 0);
        Self {
            // A level that falls in proportion to itself falls towards 0 from both sides, so the
            // bit changes nothing. The end of the fall is 0 from above all the same: a level
            // below 0 gets there with the first step. That is how the documentation has it;
            // nobody has checked it on a console.
            is_negative: register & 0x1000 != 0 && !(is_exponential && falls),
            ..Self::new(register, is_exponential, falls)
        }
    }

    /// What is added to the counter with every sample, and to the level when it runs over.
    fn pace(self, level: i16) -> (u16, i32) {
        let mut step = if self.falls != self.is_negative {
            !self.step
        } else {
            self.step
        };
        step <<= 11_u32.saturating_sub(self.shift);
        let mut increment = 0x8000_u32 >> self.shift.saturating_sub(11);
        if self.is_exponential && self.falls {
            step = scale(step, level.into());
        } else if self.is_exponential && level > 0x6000 {
            match self.shift {
                0..10 => step >>= 2,
                10 => {
                    step >>= 1;
                    increment >>= 1;
                }
                _ => increment >>= 2,
            }
        }
        (increment.max(u32::from(!self.never)) as u16, step)
    }

    fn limit(self, level: i32) -> i16 {
        let range = match (self.falls, self.is_negative) {
            (false, _) => (-0x8000, 0x7FFF),
            (true, true) => (-0x8000, 0),
            (true, false) => (0, 0x7FFF),
        };
        level.clamp(range.0, range.1) as i16
    }
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Envelope {
    pub level: i16,
    counter: u16,
}

kept!(Envelope { level, counter });

impl Envelope {
    pub fn new(level: i16) -> Self {
        Self { level, counter: 0 }
    }

    /// Goes on by one sample. True if the level was changed.
    #[inline]
    pub fn tick(&mut self, rate: Rate, pace: &mut Pace) -> bool {
        self.counter = (self.counter & 0x7FFF) + pace.increment;
        if self.counter & 0x8000 == 0 {
            return false;
        }
        self.counter = 0;
        self.level = rate.limit(i32::from(self.level) + pace.step);
        *pace = self.pace(rate);
        true
    }

    /// The current speed. Work it out again whenever rate or level change.
    pub fn pace(&self, rate: Rate) -> Pace {
        let (increment, step) = rate.pace(self.level);
        Pace { increment, step }
    }
}

#[derive(Clone, Copy)]
pub struct Pace {
    increment: u16,
    step: i32,
}

/// A volume register, and what it makes of the volume.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Volume {
    pub register: u16,
    pub now: Envelope,
}

kept!(Volume { register, now });

impl Volume {
    pub fn write(&mut self, value: u16) {
        self.register = value;
        if value & 0x8000 == 0 {
            self.now = Envelope::new((value << 1) as i16);
        }
    }

    /// Calls `each` with the volume for every one of `count` samples.
    #[inline]
    pub fn run(&mut self, count: usize, mut each: impl FnMut(usize, i32)) {
        if self.register & 0x8000 == 0 {
            let level = self.now.level.into();
            (0..count).for_each(|i| each(i, level));
            return;
        }
        let rate = Rate::sweep(self.register);
        let mut pace = self.now.pace(rate);
        for i in 0..count {
            self.now.tick(rate, &mut pace);
            each(i, self.now.level.into());
        }
    }
}
