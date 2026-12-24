//! RIOT: 128 bytes of RAM, a timer and the ports of joysticks and console switches.

/// Processor cycles per timer step for each of the four registers.
const INTERVALS: [i32; 4] = [1, 8, 64, 1024];
/// Further back than this the end does not move.
const LONG_OVER: i32 = -0x1_0000;

#[derive(Clone, Copy)]
pub struct Timer {
    /// Clock at which the timer reaches 0 for the last cycle, having counted `interval` each.
    /// From then on it counts every cycle.
    pub ends: i32,
    pub interval: i32,
}

impl Default for Timer {
    fn default() -> Self {
        Self {
            ends: 0,
            interval: 1024,
        }
    }
}

impl Timer {
    pub fn write(&mut self, register: u16, value: u8, clock: i32) {
        self.interval = INTERVALS[usize::from(register & 3)];
        // The first step comes right after the write.
        self.ends = clock + i32::from(value) * self.interval + 1;
    }

    pub fn value(&self, clock: i32) -> u8 {
        let left = self.ends - clock;
        if left > 0 {
            // Counts down to 0, which lasts a whole interval, too.
            ((left - 1) / self.interval) as u8
        } else {
            (left - 1) as u8
        }
    }

    /// Reading the timer after its end takes back the flag and lets it count slowly again. In
    /// the very cycle in which it ends, that comes too early.
    pub fn read(&mut self, clock: i32) -> u8 {
        let value = self.value(clock);
        if clock > self.ends {
            let step = self.interval - (clock - self.ends) % self.interval;
            self.ends = clock + step + i32::from(value) * self.interval;
        }
        value
    }

    pub fn flag(&self, clock: i32) -> bool {
        clock >= self.ends
    }

    /// The clock at which a value read at `clock` is no longer right.
    pub fn changes_after(&self, clock: i32) -> i32 {
        let left = self.ends - clock;
        if left > 0 {
            clock + (left - 1) % self.interval + 1
        } else {
            clock + 1
        }
    }

    pub fn repair(&mut self) {
        if !INTERVALS.contains(&self.interval) {
            self.interval = 1024;
        }
        self.ends = self.ends.clamp(LONG_OVER, 0x8_0000);
    }

    pub fn rebase(&mut self, clocks: i32) {
        self.ends -= clocks;
        // Long over: what still matters is the value, and where in an interval it is when the
        // program reads it. Both are the same again after 1024 clocks.
        if self.ends < LONG_OVER {
            self.ends = LONG_OVER + (self.ends - LONG_OVER).rem_euclid(0x400);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that leaves the timer alone for hours, in frames of the PAL 7800.
    #[test]
    fn time_after_the_end_never_runs_out() {
        const FRAME: i32 = 35_525;
        for (register, interval) in INTERVALS.into_iter().enumerate() {
            let mut timer = Timer::default();
            timer.write(register as u16, 5, 0);
            let mut ends = i64::from(timer.ends);
            for frame in 0..1_000_000 {
                timer.rebase(FRAME);
                ends -= i64::from(FRAME);
                if frame % 1000 == 0 {
                    let mut again = timer;
                    again.repair();
                    assert_eq!(again.ends, timer.ends);
                    let value = (ends - 1001) as u8;
                    assert_eq!(timer.read(1000), value, "interval {interval}");
                    // Reading it begins to count slowly again, in step with before.
                    let step = i64::from(interval) - (1000 - ends) % i64::from(interval);
                    ends = 1000 + step + i64::from(value) * i64::from(interval);
                    assert_eq!(i64::from(timer.ends), ends);
                }
            }
        }
    }
}
