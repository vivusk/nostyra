//! Save states: every chip's fields. The file around them is `nostyra_core_kit`'s.
//!
//! States are only made between two frames. The processor may be a few cycles into the first
//! line by then, but that is never one that shows.

use nostyra_core_kit::{state_fields, SavedState, StateCodec, StateItem};
use nostyra_cpu_6502::Cpu;

use crate::cart2600::dpc::Fetcher;
use crate::cart2600::Cart;
use crate::console2600::Console2600;
use crate::controls2600::Controls;
use crate::libretro_core::Console;
use crate::riot::Timer;

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version. `state_tests` checks it.
pub const VERSION: u32 = 1;

struct CpuState<'a>(&'a mut Cpu);

impl StateItem for CpuState<'_> {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let cpu = &mut self.0;
        let mut status = cpu.status();
        codec.field("pc", &mut cpu.pc);
        codec.field("a", &mut cpu.a);
        codec.field("x", &mut cpu.x);
        codec.field("y", &mut cpu.y);
        codec.field("s", &mut cpu.s);
        codec.field("status", &mut status);
        if codec.is_loading() {
            cpu.set_status(status);
        }
    }
}

state_fields!(Timer: ends, interval);
state_fields!(Fetcher: top, bottom, counter, flag, music);
state_fields!(Controls: switches, paddles, turning, asked_paddle, asked_fire, filling_since,
    emptying, latching, latched, outputs, directions);

impl StateItem for Cart {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(self.ram());
        codec.field("banks", &mut self.banks);
        codec.field("watching", &mut self.watching);
        if let Some(dpc) = &mut self.dpc {
            codec.field("fetchers", &mut dpc.fetchers);
            codec.field("random", &mut dpc.random);
            codec.field("clock", &mut dpc.clock);
            codec.field("rest", &mut dpc.rest);
        }
    }
}

impl Console2600 {
    fn sync_state(&mut self, codec: &mut StateCodec<'_>) {
        let bus = &mut self.bus;
        codec.bytes(&mut bus.ram);
        codec.field("cpu", &mut CpuState(&mut self.cpu));
        codec.field("clock", &mut bus.clock);
        codec.field("running", &mut bus.running);
        codec.field("cart", &mut bus.cart);
        codec.field("timer", &mut bus.timer);
        codec.field("controls", &mut bus.controls);
        codec.field("tia", &mut bus.tia);
        if codec.is_loading() {
            // A damaged file may hold anything.
            bus.clock = bus.clock.clamp(0, 1000);
            bus.cart.repair();
            bus.timer.repair();
            bus.controls.repair();
            bus.tia.repair();
        }
    }
}

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = 0;

    fn tag(&self) -> [u8; 8] {
        match self {
            Self::Atari2600(..) => *b"NOSTA26\0",
        }
    }

    fn battery_ram_size(&self) -> usize {
        0
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, _battery_ram: usize) {
        match self {
            Self::Atari2600(console, _) => console.sync_state(codec),
        }
    }
}
