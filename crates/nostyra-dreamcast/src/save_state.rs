//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec};

use crate::console::Console;

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version.
pub const VERSION: u32 = 1;

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = 0;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTDC\0\0"
    }

    fn battery_ram_size(&self) -> usize {
        0
    }

    /// A state names its game and the region of the console.
    fn accepts(&mut self, fields: &[u8]) -> bool {
        let id = fields.first_chunk().map(|id| u64::from_le_bytes(*id));
        if id == Some(self.id) && fields.get(8) == Some(&self.region) {
            return true;
        }
        self.message = Some("This save state was made with another game.".into());
        false
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, _battery_ram: usize) {
        // Whatever is on its way to memory goes there first. That changes nothing that a
        // program could see.
        if !codec.is_loading() {
            let pvr = &mut self.bus.pvr;
            pvr.sort_tiles();
            pvr.renderer.finish(&mut pvr.vram);
        }
        // `accepts` looks at the first two.
        let (mut id, mut region) = (self.id, self.region);
        codec.field("id", &mut id);
        codec.field("region", &mut region);
        codec.bytes(&mut self.memory.ram[..]);
        codec.bytes(&mut self.bus.pvr.vram.data[..]);
        codec.field("halves", &mut self.bus.pvr.vram.halves);
        codec.field("clock", &mut self.clock);
        codec.field("cpu", &mut self.cpu);
        let bus = &mut self.bus;
        codec.field("now", &mut bus.now);
        codec.field("next event", &mut bus.next_event);
        codec.field("due", &mut bus.due);
        codec.field("asic", &mut bus.asic);
        codec.field("on chip", &mut bus.onchip);
        bus.pvr.sync(codec);
        codec.field("maple", &mut bus.maple);
        codec.field("drive", &mut bus.drive);
        codec.field("aica", &mut bus.aica);
        codec.bytes(&mut bus.flash);
        codec.bytes(&mut bus.own_cache[..]);
        if codec.is_loading() {
            // Longer than any console lives, and far from what a number can hold.
            self.clock = self.clock.min(1 << 60);
            self.memory.parts().forget_everything();
            self.bus.after_loading(self.clock);
        }
    }
}
