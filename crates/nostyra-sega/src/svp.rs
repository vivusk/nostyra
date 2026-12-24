//! The Sega Virtua Processor, the chip in Virtua Racing's cartridge: a signal processor with
//! 128 KiB of memory of its own, from which the video chip copies the finished picture.
//!
//! Written from the "SVP doc" by notaz (Grazvydas Ignotas), which builds on Tasco Deluxe's
//! work. How fast the processor is nobody has measured; programs do not depend on it.

mod controller;
mod processor;
#[cfg(test)]
mod tests;

use controller::Controller;
use nostyra_core_kit::{StateCodec, StateItem};
use processor::Processor;

/// Master clocks per instruction: 13.4 million per second, at which Virtua Racing draws its
/// pictures as often as it wants to.
const STEP: i32 = 4;

pub struct Svp {
    processor: Processor,
    controller: Controller,
    /// How far the processor has come, in master clocks.
    clock: i32,
}

impl Svp {
    /// Whether the cartridge's header asks for the chip.
    pub fn is_wanted(rom: &[u8]) -> bool {
        rom.get(0x1C8..0x1CA) == Some(b"SV")
    }

    pub fn of_cartridge(rom: &[u8]) -> Option<Box<Self>> {
        Self::is_wanted(rom).then(|| {
            Box::new(Self {
                processor: Processor::default(),
                controller: Controller::new(rom),
                clock: 0,
            })
        })
    }

    pub fn reset(&mut self) {
        self.processor = Processor::default();
        self.controller.reset();
    }

    pub fn catch_up(&mut self, now: i32) {
        let steps = (now - self.clock) / STEP;
        if steps > 0 {
            self.processor.run(&mut self.controller, steps);
            self.clock += steps * STEP;
        }
    }

    pub fn rebase(&mut self, clocks: i32) {
        self.catch_up(clocks);
        self.clock -= clocks;
    }

    /// Whether the chip answers the 68000 at this address.
    pub fn is_at(address: u32) -> bool {
        matches!(address >> 16 & 0xFF, 0x30..0x38) || address >> 4 & 0xF_FFFF == 0xA_1500
    }

    /// A word for the 68000.
    pub fn read(&mut self, address: u32, now: i32) -> u16 {
        self.catch_up(now);
        if address >> 16 & 0xFF != 0xA1 {
            return self.memory(address);
        }
        match address & 0xE {
            0 | 2 => self.controller.message,
            4 => self.controller.take_flag(controller::FROM_CHIP),
            _ => 0xFFFF,
        }
    }

    /// The chip's memory as it is now.
    pub fn memory(&self, address: u32) -> u16 {
        self.controller.memory[(address >> 1 & 0xFFFF) as usize]
    }

    pub fn write(&mut self, address: u32, value: u16, now: i32) {
        self.catch_up(now);
        if address >> 16 & 0xFF != 0xA1 {
            self.controller.memory[(address >> 1 & 0xFFFF) as usize] = value;
        } else if address & 0xE < 4 {
            self.controller.message = value;
            self.controller.flags |= controller::FROM_CONSOLE;
        }
    }

    pub fn write8(&mut self, address: u32, value: u8, now: i32) {
        let memory = address >> 16 & 0xFF != 0xA1;
        let old = if memory { self.memory(address) } else { 0 };
        let mut bytes = old.to_be_bytes();
        bytes[address as usize & 1] = value;
        self.write(address, u16::from_be_bytes(bytes), now);
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, now: i32) {
        codec.field("svp_clock", &mut self.clock);
        codec.field("svp_processor", &mut self.processor);
        StateItem::sync(&mut self.controller, codec);
        if codec.is_loading() {
            self.clock = self.clock.clamp(-0x1000, now.max(0) + 0x1000);
            self.processor.limit();
        }
    }
}
