//! Sound chips in cartridges. They run whether or not anybody listens: some games read
//! their memory back.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::cartridge::Cartridge;
use crate::synth::{Source, Synth};

mod mmc5;
mod namco163;
mod sunsoft5b;
mod vrc6;
mod vrc7;
mod vrc7_tables;

/// One of the chips. Clocks are the CPU's, as everywhere.
trait Chip: StateItem + Send {
    /// The CPU wrote to the cartridge at `clock`.
    fn write(&mut self, address: u16, value: u8, clock: i32);

    fn read(&mut self, _address: u16) -> Option<u8> {
        None
    }

    /// Clock of the next step, at which the level may change.
    fn next(&self) -> i32;

    fn step(&mut self);

    /// The level now, on the scale of the console's own channels.
    fn level(&self) -> i32;

    /// The clock starts again at `cycles` less.
    fn finish_frame(&mut self, cycles: i32);

    /// Memory of the chip in which games without other RAM save.
    fn ram(&mut self) -> Option<&mut [u8]> {
        None
    }

    /// The state was loaded and may be damaged. The sound has run up to `clock`.
    fn repair(&mut self, clock: i32);
}

#[derive(Default)]
pub struct Expansion {
    chip: Option<Box<dyn Chip>>,
}

impl Expansion {
    pub fn new(cart: &Cartridge<'_>) -> Self {
        let chip: Option<Box<dyn Chip>> = match cart.mapper {
            5 => Some(Box::new(mmc5::Mmc5Sound::default())),
            19 => Some(Box::new(namco163::Namco163Sound::new(cart.submapper))),
            24 | 26 => Some(Box::new(vrc6::Vrc6Sound::new(cart.mapper == 26))),
            69 => Some(Box::new(sunsoft5b::Sunsoft5b::default())),
            85 => Some(Box::new(vrc7::Vrc7Sound::default())),
            _ => None,
        };
        Self { chip }
    }

    #[inline(always)]
    pub fn is_some(&self) -> bool {
        self.chip.is_some()
    }

    /// Runs from `clock` to `end`.
    #[inline(always)]
    pub fn run(&mut self, clock: i32, end: i32, synth: &mut Synth) {
        if self.is_some() {
            self.run_chip(clock, end, synth);
        }
    }

    fn run_chip(&mut self, clock: i32, end: i32, synth: &mut Synth) {
        let Some(chip) = &mut self.chip else {
            return;
        };
        let mut at = clock;
        loop {
            synth.set(Source::Expansion, at, chip.level());
            at = chip.next();
            if at >= end {
                break;
            }
            chip.step();
        }
    }

    pub fn read(&mut self, address: u16) -> Option<u8> {
        self.chip.as_mut()?.read(address)
    }

    pub fn ram(&mut self) -> Option<&mut [u8]> {
        self.chip.as_mut()?.ram()
    }

    pub fn write(&mut self, address: u16, value: u8, clock: i32) {
        if let Some(chip) = &mut self.chip {
            chip.write(address, value, clock);
        }
    }

    pub fn finish_frame(&mut self, cycles: i32) {
        if let Some(chip) = &mut self.chip {
            chip.finish_frame(cycles);
        }
    }

    pub fn repair(&mut self, clock: i32) {
        if let Some(chip) = &mut self.chip {
            chip.repair(clock);
        }
    }
}

impl StateItem for Expansion {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        if let Some(chip) = &mut self.chip {
            chip.sync(codec);
        }
    }
}

const LONGEST: i32 = 0x1_0000;

/// Brings the next step of a voice from a damaged state into range. It may lie behind if the
/// voice has stopped.
fn repair_voice(next: &mut i32, clock: i32) {
    *next = (*next).clamp(clock - LONGEST, clock + LONGEST);
}

/// The same for a timer that never stops. Steps behind would be heard in the wrong order.
fn repair_timer(next: &mut i32, clock: i32) {
    *next = (*next).clamp(clock, clock + LONGEST);
}
