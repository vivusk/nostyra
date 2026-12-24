//! MMC5: two pulses like the console's own but without sweep, and a level to write samples
//! to.

use nostyra_core_kit::state_fields;

use super::{repair_timer, repair_voice, Chip};
use crate::apu_channels::Pulse;

/// CPU cycles between the clocks of envelopes and lengths.
const QUARTER: i32 = 7457;
/// One step of a pulse's volume, and of the written level.
const PULSE: i32 = 238;
const SAMPLE: i32 = 42;

#[derive(Default)]
pub struct Mmc5Sound {
    pulses: [Pulse; 2],
    sample: u8,
    next_quarter: i32,
}

state_fields!(Mmc5Sound: pulses, sample, next_quarter);

impl Chip for Mmc5Sound {
    fn write(&mut self, address: u16, value: u8, clock: i32) {
        // Silent ones may be behind.
        for pulse in &mut self.pulses {
            pulse.skip_to(clock);
        }
        match address {
            0x5000..=0x5007 if address & 3 != 1 => {
                self.pulses[usize::from(address >> 2 & 1)].write(address & 3, value);
            }
            // Writing 0 does nothing.
            0x5011 if value != 0 => self.sample = value,
            0x5015 => {
                self.pulses[0].length.enable(value & 1 != 0);
                self.pulses[1].length.enable(value & 2 != 0);
            }
            _ => {}
        }
    }

    fn read(&mut self, address: u16) -> Option<u8> {
        let playing = |pulse: &Pulse| u8::from(pulse.length.left > 0);
        (address == 0x5015).then(|| playing(&self.pulses[0]) | playing(&self.pulses[1]) << 1)
    }

    fn next(&self) -> i32 {
        let audible = self
            .pulses
            .iter()
            .filter(|pulse| pulse.volume(false, false) > 0);
        audible.fold(self.next_quarter, |next, pulse| pulse.next.min(next))
    }

    fn step(&mut self) {
        let at = self.next();
        for pulse in &mut self.pulses {
            pulse.skip_to(at + 1);
        }
        if self.next_quarter == at {
            self.next_quarter += QUARTER;
            for pulse in &mut self.pulses {
                pulse.envelope.clock(pulse.length.halted);
                pulse.length.clock();
            }
        }
    }

    fn level(&self) -> i32 {
        let output = |pulse: &Pulse| match pulse.high() {
            true => i32::from(pulse.volume(false, false)),
            false => 0,
        };
        (output(&self.pulses[0]) + output(&self.pulses[1])) * PULSE
            + i32::from(self.sample) * SAMPLE
    }

    fn finish_frame(&mut self, cycles: i32) {
        self.next_quarter -= cycles;
        for pulse in &mut self.pulses {
            pulse.next -= cycles;
        }
    }

    fn repair(&mut self, clock: i32) {
        repair_timer(&mut self.next_quarter, clock);
        for pulse in &mut self.pulses {
            pulse.repair();
            repair_voice(&mut pulse.next, clock);
        }
    }
}
