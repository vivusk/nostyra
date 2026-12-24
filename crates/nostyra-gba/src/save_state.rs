//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec};

use crate::cartridge::MAX_BACKUP;
use crate::console::Console;
use crate::cpu::{ABORT, FIQ, IRQ, SUPERVISOR, SYSTEM, UNDEFINED, USER};
use crate::memory::{IWRAM, OAM, PALETTE, ROM, VRAM};

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version. `state_tests` checks it.
///
/// The sound chip is shared with the Game Boy's core, which counts versions of its own: see
/// `nostyra_gb_sound`.
pub const VERSION: u32 = 1;

macro_rules! fields {
    ($codec:ident, $owner:expr, $($field:ident),* $(,)?) => {
        $($codec.field(stringify!($field), &mut $owner.$field);)*
    };
}

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = MAX_BACKUP;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTGBA\0"
    }

    fn battery_ram_size(&self) -> usize {
        self.backup.size()
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        let mut pc = self.pc();
        if !codec.is_loading() {
            // Lines not drawn yet are made from what is in memory now.
            self.catch_up_video(self.time.clock);
        }
        codec.bytes(&mut self.memory[IWRAM..VRAM + 0x1_8000]);
        codec.bytes(&mut self.memory[PALETTE..OAM]);
        codec.bytes(&mut self.memory[OAM..ROM]);
        codec.field("pc", &mut pc);
        fields!(
            codec,
            self,
            cpu,
            time,
            wait_control,
            bios_latch,
            halted,
            irq,
            keys,
            key_control,
            post_flag,
            timers,
            dma,
            ppu,
            serial,
            gpio
        );
        if codec.is_loading() {
            // Clocks are compared and subtracted: keep far away from both ends.
            self.time.clock = self.time.clock.clamp(crate::console::POWER_ON, 1 << 60);
        }
        self.backup.sync(codec, battery_ram, self.time.clock);
        self.sound.sync(codec, self.time.clock);
        if codec.is_loading() {
            self.after_loading(pc);
        }
    }
}

impl Console {
    /// Restores what is not saved, and brings values of a damaged file back into reach.
    fn after_loading(&mut self, pc: u32) {
        let mode = self.cpu.mode & 0x1F;
        self.cpu.mode = match mode {
            USER | FIQ | IRQ | SUPERVISOR | ABORT | UNDEFINED => mode,
            _ => SYSTEM,
        };
        self.cpu.c &= 1;
        let clock = self.time.clock;
        self.time.ready = self.time.ready.clamp(clock - 0x1000, clock + 0x1000);
        for timer in &mut self.timers.all {
            timer.repair(clock);
        }
        self.dma.repair(clock);
        self.ppu.repair(clock);
        self.gpio.clock.repair();
        self.irq.repair(clock);
        self.code.clear();
        self.waiting.forget();
        self.refresh_video();
        self.show_gpio();
        self.enter(pc);
        self.set_wait_states();
        self.schedule_video();
        self.timers_changed();
    }
}
