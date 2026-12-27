//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec};

use crate::clock::{half_cycle, PICTURE, SECOND};
use crate::console::Console;
use crate::system::files::lose_writers;
use crate::system::THREADS;

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version.
pub const VERSION: u32 = 2;

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = 0;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTPSP\0"
    }

    fn battery_ram_size(&self) -> usize {
        0
    }

    fn accepts(&mut self, fields: &[u8]) -> bool {
        let id = fields.first_chunk().map(|id| u64::from_le_bytes(*id));
        if id == Some(self.id) {
            return true;
        }
        self.message = Some("This save state was made with another game.".into());
        false
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, _battery_ram: usize) {
        // Whatever is on its way to video memory goes there first. That changes nothing that
        // a program could see.
        self.bus.ge.finish();
        // `accepts` looks at the first one.
        let mut id = self.id;
        codec.field("id", &mut id);
        codec.bytes(&mut self.memory.ram[..]);
        codec.bytes(&mut self.bus.scratch[..]);
        codec.field("clock", &mut self.clock);
        codec.field("cpu", &mut self.cpu);
        codec.field("kernel", &mut self.kernel);
        self.bus.ge.sync(codec);
        codec.field("speaker", &mut self.speaker);
        if codec.is_loading() {
            self.after_loading();
        }
    }
}

impl Console {
    /// Brings numbers back to where they can be, and forgets what was made from old memory.
    fn after_loading(&mut self) {
        // Longer than any console lives, and far from what a number can hold.
        self.clock = self.clock.min(1 << 60);
        let kernel = &mut self.kernel;
        kernel.next_gap = kernel.next_gap.clamp(self.clock + 1, self.clock + PICTURE);
        kernel.current = kernel.current.min(THREADS as u32);
        kernel.interrupt_count = kernel.interrupt_count.min(kernel.interrupts.len() as u32);
        kernel.megahertz = [
            kernel.megahertz[0].clamp(1, 333),
            kernel.megahertz[1].clamp(1, 166),
        ];
        kernel.after_loading();
        crate::system::dialog::after_loading(kernel);
        self.is_loaded = true;
        let last = self.clock + crate::system::graphics::MOST_WORK;
        kernel.busy_until = kernel.busy_until.min(last);
        // The memory stick is not in the state. What was written of a file until then may not
        // be there any more, or be of another one.
        self.stick.discard_drafts();
        lose_writers(&mut kernel.handles);
        // Nobody can write this register, so what reads it does not look at it.
        self.cpu.r[0] = 0;
        kernel.cpu_before.r[0] = 0;
        for thread in &mut kernel.threads {
            thread.cpu.r[0] = 0;
            thread.cpu_before.r[0] = 0;
        }
        for channel in &mut kernel.channels {
            // As long as the longest piece takes at the lowest rate, for every thread.
            channel.free_at = channel
                .free_at
                .min(self.clock + 9 * THREADS as u64 * SECOND);
            channel.length = channel.length.min(65_472);
            if channel.rate != 0 {
                channel.rate = channel.rate.clamp(8_000, 48_000);
            }
        }
        self.speaker.go_to(self.clock);
        for list in &mut kernel.lists {
            list.list.depth = list.list.depth.min(list.list.stack.len() as u32);
        }
        self.half_cycle = half_cycle(kernel.megahertz[0]);
        self.memory.parts().forget_everything();
        self.bus.ge.forget();
        self.find_functions();
    }
}
