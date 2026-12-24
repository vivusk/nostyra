//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec};

use crate::bus::RAM_SIZE;
use crate::console::Console;
use crate::eeprom::LARGEST;

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version. `state_tests` checks it.
pub const VERSION: u32 = 1;

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = LARGEST;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTLYNX"
    }

    fn battery_ram_size(&self) -> usize {
        self.bus.eeprom.as_ref().map_or(0, |chip| chip.cells.len())
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        let bus = &mut self.bus;
        if !codec.is_loading() {
            // Counts are worked out from the times, which are not saved.
            bus.settle(self.clock);
            bus.play_sound(self.clock);
            bus.timers.stop(self.clock);
        }
        codec.bytes(&mut bus.ram[..RAM_SIZE]);
        match &mut bus.eeprom {
            Some(chip) => {
                codec.battery_ram(&mut chip.cells, battery_ram);
                codec.field("eeprom", chip);
            }
            None => codec.battery_ram(&mut [], battery_ram),
        }
        codec.field("cpu", &mut self.cpu);
        codec.field("clock", &mut self.clock);
        codec.field("frame_end", &mut bus.frame_end);
        codec.field("bus", bus);
        self.after_syncing(codec.is_loading());
    }
}

impl Console {
    /// Restores what is not saved, and brings what a damaged file can hold back into reach.
    fn after_syncing(&mut self, loaded: bool) {
        /// More than a century.
        const LATEST: i64 = 1 << 56;
        let bus = &mut self.bus;
        if loaded {
            self.clock = self.clock.clamp(0, LATEST);
            self.cpu.carry &= 1;
            bus.frame_end = bus.frame_end.clamp(self.clock - FAR, self.clock + 1);
            bus.thief.repair(self.clock);
            bus.suzy.math_done = bus.suzy.math_done.min(self.clock + FAR);
            bus.suzy.engine.repair();
            bus.uart.repair();
            bus.video.repair();
            if let Some(chip) = &mut bus.eeprom {
                chip.repair();
            }
            bus.update_page_mode();
            bus.idle.dirty = true;
            bus.synth.resume(self.clock);
            bus.sound.resume();
            bus.sound.set_level(&mut bus.synth, self.clock);
        }
        bus.timers.start(self.clock);
        bus.reschedule();
    }
}

/// Longer than anything takes.
const FAR: i64 = 1 << 20;
