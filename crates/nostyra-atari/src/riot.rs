//! RIOT: 128 bytes of RAM, a timer and the ports of joysticks and console switches.

/// Processor cycles per timer step for each of the four registers.
const INTERVALS: [i32; 4] = [1, 8, 64, 1024];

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
        self.ends = self.ends.clamp(-0x1_0000, 0x8_0000);
    }

    pub fn rebase(&mut self, clocks: i32) {
        self.ends -= clocks;
        // Long over: only the lowest eight bits still matter.
        if self.ends < -0x1_0000 {
            self.ends += 0x8000;
        }
    }
}
