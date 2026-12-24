//! The interrupt counter of Konami's VRC4, VRC6 and VRC7.

use nostyra_core_kit::state_fields;

/// PPU dots per line; the counter thinks in thirds of a CPU cycle.
const LINE: i32 = 341;

pub struct VrcIrq {
    pub latch: u8,
    counter: u8,
    prescaler: i32,
    on: bool,
    on_after_acknowledge: bool,
    every_cycle: bool,
    irq: bool,
}

state_fields!(VrcIrq: latch, counter, prescaler, on, on_after_acknowledge, every_cycle, irq);

impl Default for VrcIrq {
    fn default() -> Self {
        Self {
            latch: 0,
            counter: 0,
            prescaler: LINE,
            on: false,
            on_after_acknowledge: false,
            every_cycle: false,
            irq: false,
        }
    }
}

impl VrcIrq {
    pub fn control(&mut self, value: u8) {
        self.on_after_acknowledge = value & 1 != 0;
        self.on = value & 2 != 0;
        self.every_cycle = value & 4 != 0;
        self.irq = false;
        if self.on {
            self.counter = self.latch;
            self.prescaler = LINE;
        }
    }

    pub fn acknowledge(&mut self) {
        self.irq = false;
        self.on = self.on_after_acknowledge;
    }

    pub fn repair(&mut self) {
        self.prescaler = self.prescaler.clamp(1, LINE);
    }

    pub fn count(&mut self, cycles: u32) {
        if !self.on {
            return;
        }
        let mut steps = cycles;
        if !self.every_cycle {
            let left = self.prescaler - 3 * cycles as i32;
            steps = if left > 0 {
                0
            } else {
                (-left / LINE + 1) as u32
            };
            self.prescaler = left + steps as i32 * LINE;
        }
        for _ in 0..steps {
            if self.counter == 0xFF {
                self.counter = self.latch;
                self.irq = true;
            } else {
                self.counter += 1;
            }
        }
    }

    pub fn cycles_to_irq(&self) -> Option<u32> {
        if !self.on || self.irq {
            return None;
        }
        let steps = 0x100 - u32::from(self.counter);
        if self.every_cycle {
            return Some(steps);
        }
        let thirds = self.prescaler + (steps as i32 - 1) * LINE;
        Some((thirds as u32).div_ceil(3))
    }

    pub fn irq(&self) -> bool {
        self.irq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foretells_its_interrupt() {
        for (latch, control) in [(0, 2), (0xF0, 2), (0xFF, 2), (0x80, 6), (0xFF, 6)] {
            let mut irq = VrcIrq {
                latch,
                ..Default::default()
            };
            irq.control(control);
            irq.count(37);
            let Some(cycles) = irq.cycles_to_irq() else {
                assert!(irq.irq());
                continue;
            };
            irq.count(cycles - 1);
            assert!(!irq.irq(), "{latch} {control}");
            irq.count(1);
            assert!(irq.irq(), "{latch} {control}");
        }
    }

    #[test]
    fn many_steps_are_as_good_as_single_ones() {
        let run = |step: usize| {
            let mut irq = VrcIrq {
                latch: 0xE1,
                ..Default::default()
            };
            irq.control(3);
            for _ in (0..6000).step_by(step) {
                irq.count(step as u32);
            }
            (irq.counter, irq.prescaler, irq.irq)
        };
        assert_eq!(run(1), run(60));
    }
}
