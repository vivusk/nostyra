//! Sound unit: SPC700 memory, timers, CPU ports and the catch-up scheduler.

use crate::apu_boot::BootLoader;
use crate::dsp::Dsp;
use crate::spc700::Spc700;

/// SPC700 clock: 32 cycles per output sample at the measured ~32040 Hz of real units.
const SMP_HZ: u64 = 32_040 * 32;
const NTSC_HZ: u64 = 21_477_272;
const PAL_HZ: u64 = 21_281_370;
/// SPC700 cycles per sample.
const SAMPLE_CYCLES: u64 = 32;

/// One of the three timers. `ticks_seen` counts base-clock ticks already applied.
#[derive(Clone, Default)]
pub struct Timer {
    pub enabled: bool,
    pub target: u8,
    pub stage: u8,
    pub counter: u8,
    pub ticks_seen: u64,
}

pub struct Apu {
    pub ram: Box<[u8; 0x1_0000]>,
    pub smp: Spc700,
    pub dsp: Dsp,
    pub boot: BootLoader,
    /// CPU → SPC700 ports.
    pub inputs: [u8; 4],
    /// SPC700 → CPU ports.
    pub outputs: [u8; 4],
    pub timers: [Timer; 3],
    pub boot_rom_mapped: bool,
    pub dsp_address: u8,
    /// SPC700 cycles since reset.
    pub cycles: u64,
    /// Cycle the SPC700 may run to.
    pub target: u64,
    /// Cycle up to which samples exist.
    pub dsp_cycles: u64,
    /// Remainder of the master-clock → SPC700-clock conversion.
    pub remainder: u64,
    /// Idle-loop detection, as on the main CPU.
    pub dirty: bool,
    pub idle_snapshot: Spc700,
    pub idle_cycles: u64,
}

/// Base-clock divider of each timer, as a shift.
const TIMER_SHIFTS: [u32; 3] = [7, 7, 4];

impl Apu {
    pub fn new() -> Self {
        Self {
            ram: Box::new([0; 0x1_0000]),
            smp: Spc700::default(),
            dsp: Dsp::new(),
            boot: BootLoader::default(),
            inputs: [0; 4],
            outputs: [0; 4],
            timers: Default::default(),
            boot_rom_mapped: true,
            dsp_address: 0,
            cycles: 0,
            target: 0,
            dsp_cycles: 0,
            remainder: 0,
            dirty: true,
            idle_snapshot: Spc700::default(),
            idle_cycles: 0,
        }
    }

    pub fn reset(&mut self) {
        self.smp = Spc700::default();
        self.dsp.reset();
        self.boot = BootLoader::start();
        self.inputs = [0; 4];
        self.outputs = [0; 4];
        self.boot_rom_mapped = true;
        self.dirty = true;
        for timer in &mut self.timers {
            *timer = Timer {
                ticks_seen: timer.ticks_seen,
                ..Timer::default()
            };
        }
    }

    pub fn read_port(&self, port: u8) -> u8 {
        self.outputs[usize::from(port)]
    }

    pub fn write_port(&mut self, port: u8, value: u8) {
        self.inputs[usize::from(port)] = value;
        self.dirty = true;
    }

    /// Lets `clocks` master clocks pass.
    pub fn run_for(&mut self, clocks: u32, pal: bool) {
        let master = if pal { PAL_HZ } else { NTSC_HZ };
        self.remainder += u64::from(clocks) * SMP_HZ;
        self.target += self.remainder / master;
        self.remainder %= master;
        loop {
            while self.boot.running() && self.cycles < self.target {
                self.run_boot_loader();
            }
            if self.boot.running() || !self.run_smp() {
                break;
            }
        }
        self.catch_up_dsp();
    }

    /// Produces every sample due at the SPC700's current time.
    pub fn catch_up_dsp(&mut self) {
        let samples = self.cycles.saturating_sub(self.dsp_cycles) / SAMPLE_CYCLES;
        if samples > 0 {
            self.dsp_cycles += samples * SAMPLE_CYCLES;
            self.dsp.run(&mut self.ram, samples as usize);
        }
    }

    fn update_timer(&mut self, index: usize) {
        let ticks = self.cycles >> TIMER_SHIFTS[index];
        let timer = &mut self.timers[index];
        let passed = ticks - timer.ticks_seen;
        timer.ticks_seen = ticks;
        if timer.enabled {
            let period = Self::period(timer.target);
            let first = Self::ticks_to_carry(timer);
            if passed < first {
                timer.stage = timer.stage.wrapping_add(passed as u8);
            } else {
                let after = passed - first;
                timer.counter = ((u64::from(timer.counter) + 1 + after / period) & 0xF) as u8;
                timer.stage = (after % period) as u8;
            }
        }
    }

    fn period(target: u8) -> u64 {
        if target == 0 {
            256
        } else {
            u64::from(target)
        }
    }

    /// Ticks until the stage counter hits its target. It is an 8-bit equality compare, so
    /// a stage already past a lowered target goes round through 256.
    fn ticks_to_carry(timer: &Timer) -> u64 {
        match timer.target.wrapping_sub(timer.stage) {
            0 => 256,
            ticks => u64::from(ticks),
        }
    }

    /// Cycle at which some timer's output next changes, or `None` if one has changed after
    /// cycle `since`: whoever read the timers then may not have seen it.
    fn next_timer_change(&mut self, since: u64) -> Option<u64> {
        let mut next = u64::MAX;
        for (index, shift) in TIMER_SHIFTS.into_iter().enumerate() {
            self.update_timer(index);
            let timer = &self.timers[index];
            if timer.enabled {
                let last = timer.ticks_seen.saturating_sub(u64::from(timer.stage)) << shift;
                if timer.counter != 0 && last > since {
                    return None;
                }
                next = next.min((timer.ticks_seen + Self::ticks_to_carry(timer)) << shift);
            }
        }
        Some(next)
    }

    /// The SPC700 is at the head of a loop: skips whole iterations while nothing it can
    /// see changes. CPU ports only change between `run_for` calls.
    #[inline(always)]
    pub fn skip_idle_loop(&mut self) {
        if !self.dirty && self.idle_snapshot == self.smp {
            self.skip_iterations();
        }
        self.idle_snapshot = self.smp.clone();
        self.idle_cycles = self.cycles;
        self.dirty = false;
    }

    #[cold]
    fn skip_iterations(&mut self) {
        // A timer that moved during the iteration just done must be seen by the next one.
        let Some(change) = self.next_timer_change(self.idle_cycles) else {
            return;
        };
        let limit = change.min(self.target);
        let period = self.cycles - self.idle_cycles;
        if period > 0 && limit > self.cycles {
            self.cycles += (limit - self.cycles) / period * period;
        }
    }

    pub fn read_register(&mut self, address: u16) -> u8 {
        match address & 0xF {
            0x2 => self.dsp_address,
            0x3 => {
                self.dirty = true;
                self.catch_up_dsp();
                self.dsp.registers[usize::from(self.dsp_address & 0x7F)]
            }
            port @ 0x4..=0x7 => self.inputs[usize::from(port - 4)],
            0x8 | 0x9 => self.ram[usize::from(address)],
            timer @ 0xD..=0xF => {
                let index = usize::from(timer - 0xD);
                self.update_timer(index);
                let count = std::mem::take(&mut self.timers[index].counter);
                self.dirty |= count != 0;
                count
            }
            _ => 0,
        }
    }

    pub fn write_register(&mut self, address: u16, value: u8) {
        match address & 0xF {
            0x1 => self.write_control(value),
            0x2 => self.dsp_address = value,
            0x3 if self.dsp_address < 0x80 => {
                self.catch_up_dsp();
                self.dsp.write(self.dsp_address, value);
            }
            port @ 0x4..=0x7 => self.outputs[usize::from(port - 4)] = value,
            timer @ 0xA..=0xC => {
                let index = usize::from(timer - 0xA);
                self.update_timer(index);
                self.timers[index].target = value;
            }
            _ => {}
        }
    }

    fn write_control(&mut self, value: u8) {
        for index in 0..3 {
            self.update_timer(index);
            let enable = value >> index & 1 != 0;
            let timer = &mut self.timers[index];
            if enable && !timer.enabled {
                (timer.stage, timer.counter) = (0, 0);
            }
            timer.enabled = enable;
        }
        if value & 0x10 != 0 {
            self.inputs[..2].fill(0);
        }
        if value & 0x20 != 0 {
            self.inputs[2..].fill(0);
        }
        self.boot_rom_mapped = value & 0x80 != 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_counts_carries_across_a_long_gap() {
        let mut apu = Apu::new();
        apu.write_register(0xFA, 4);
        apu.write_register(0xF1, 1);
        apu.cycles = 128 * 13;
        assert_eq!(apu.next_timer_change(128 * 12), Some(128 * 16));
        assert_eq!(apu.next_timer_change(128 * 11), None);
        assert_eq!(apu.read_register(0xFD), 3);
        assert_eq!(apu.read_register(0xFD), 0);
        apu.cycles = 128 * 16;
        assert_eq!(apu.read_register(0xFD), 1);
    }
}
