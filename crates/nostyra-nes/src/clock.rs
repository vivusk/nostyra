//! CPU cycles and PPU dots.

/// Converts between the two within a frame. The CPU's clock starts near 0 in every frame.
#[derive(Clone, Copy)]
pub struct Clocks {
    /// `per_cycle / per_dot` dots pass in a CPU cycle.
    per_cycle: i32,
    per_dot: i32,
    /// The start of the frame's first dot; in units of a dot / `per_dot`, as the above.
    origin: i32,
}

impl Clocks {
    pub fn new(per_cycle: i32, per_dot: i32) -> Self {
        Self {
            per_cycle,
            per_dot,
            origin: 0,
        }
    }

    /// Dots that are over at the end of this CPU cycle.
    #[inline(always)]
    pub fn dot(&self, clock: i32) -> i32 {
        let units = clock * self.per_cycle - self.origin;
        if self.per_dot == 1 {
            units
        } else {
            units.div_euclid(self.per_dot)
        }
    }

    /// The first clock at which `dot` dots are over.
    #[inline(always)]
    pub fn clock(&self, dot: i32) -> i32 {
        let units = dot * self.per_dot + self.origin;
        (units + self.per_cycle - 1).div_euclid(self.per_cycle)
    }

    /// The PPU leaves out a dot.
    pub fn skip_dot(&mut self) {
        self.origin -= self.per_dot;
    }

    /// A frame of `dots` is over: returns the CPU cycles by which its clock goes back.
    pub fn finish_frame(&mut self, dots: i32) -> i32 {
        self.origin += dots * self.per_dot;
        let cycles = self.origin.div_euclid(self.per_cycle);
        self.origin -= cycles * self.per_cycle;
        cycles
    }

    pub fn origin(&mut self) -> &mut i32 {
        &mut self.origin
    }

    /// Brings a value from a damaged state into range. Before the first frame it can be below
    /// 0; another whole cycle would then be missing from the CPU's clock.
    pub fn repair(&mut self) {
        if !(-self.per_cycle..self.per_cycle).contains(&self.origin) {
            self.origin = self.origin.rem_euclid(self.per_cycle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_directions_agree() {
        for (per_cycle, per_dot) in [(3, 1), (16, 5), (15, 5)] {
            let mut clocks = Clocks::new(per_cycle, per_dot);
            for frame in 0..20 {
                for dot in (0..90_000).step_by(7) {
                    let clock = clocks.clock(dot);
                    assert!(clocks.dot(clock) >= dot && clocks.dot(clock - 1) < dot);
                }
                if frame % 2 == 0 {
                    clocks.skip_dot();
                }
                clocks.finish_frame(89_342);
                assert!((0..per_cycle).contains(&clocks.origin));
            }
        }
    }
}
