//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec, StateItem};

use crate::console::{Console, ARM7};
use crate::memory::{SIZE, USED};

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version.
pub const VERSION: u32 = 1;

/// No processor is this far ahead of the other or of the next event: longer than any wait of
/// the BIOS and any DMA transfer.
const LONGEST_WAIT: u64 = 1 << 28;

struct Bytes<'a>(&'a mut [u8]);

impl StateItem for Bytes<'_> {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(self.0);
    }
}

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = crate::backup::MOST;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTNDS\0"
    }

    fn battery_ram_size(&self) -> usize {
        // The whole memory, however much of it the game uses: the size of a state must not
        // change while the frontend counts on it.
        crate::backup::MOST
    }

    /// Another game would overwrite the save of this one.
    fn accepts(&mut self, fields: &[u8]) -> bool {
        let is_same = fields.starts_with(&self.card.game.to_le_bytes());
        if !is_same {
            self.message = Some("This save state was made with another game.".into());
        }
        is_same
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        // `accepts` looks at the first one.
        let mut game = self.card.game;
        codec.field("game", &mut game);
        codec.field(
            "memory",
            &mut Bytes(&mut self.memory.bytes[..USED.min(SIZE)]),
        );
        codec.field("map", &mut self.memory.map);
        codec.field("cores", &mut self.cores);
        codec.field("vram", &mut self.vram);
        codec.field("video", &mut self.video);
        codec.field("dma", &mut self.dma);
        codec.field("timers", &mut self.timers);
        codec.field("ipc", &mut self.ipc);
        codec.field("math", &mut self.math);
        codec.field("gx", &mut self.gx);
        codec.field("raster", &mut self.raster.registers);
        codec.field("keys", &mut self.keys);
        codec.field("cursor", &mut self.cursor);
        codec.field("swap_was_pressed", &mut self.swap_was_pressed);
        codec.field("swaps_screens", &mut self.swaps_screens);
        codec.field("key_interrupt", &mut self.key_interrupt);
        codec.field("screens", &mut self.screens);
        codec.field("fifo", &mut self.fifo);
        self.card.backup.sync(codec, battery_ram);
        codec.field("card", &mut self.card.bus);
        codec.field("spi", &mut self.spi);
        codec.field("rtc", &mut self.rtc);
        codec.field("sound", &mut self.sound);
        codec.field("kept", &mut self.kept);
        codec.field("system", &mut self.system);
        codec.field("radio", &mut self.radio);
        if codec.is_loading() {
            self.after_loading();
        }
    }
}

impl Console {
    /// Restores what is not saved, and brings values of a damaged file back into reach.
    fn after_loading(&mut self) {
        // Far away from the end, so that times can be added.
        let now = self.cores[0].clock.min(self.cores[1].clock).min(1 << 60);
        let earliest = now.saturating_sub(LONGEST_WAIT);
        // What a processor started has a time up to its own clock.
        let mut latest = now;
        for core in &mut self.cores {
            core.clock = core.clock.clamp(now, now + LONGEST_WAIT);
            latest = latest.max(core.clock);
            core.waits = core.halted || core.stalled;
            core.stop_at = 0;
            core.code.clear();
        }
        self.kept.asleep &= self.cores[ARM7].halted;
        self.memory.marks.fill(0);
        self.vram.arrange();
        self.map_system(true);
        self.memory.map_all(&self.vram);
        self.raster.forget();
        self.video.repair(earliest, now);
        self.card.bus.repair(latest);
        self.spi.repair();
        self.rtc.repair();
        self.sound.repair(self.video.line_start, latest);
        self.cursor.x = self.cursor.x.clamp(0, 0xFFFF);
        self.cursor.y = self.cursor.y.clamp(0, 0xBFFF);
        for timers in &mut self.timers {
            timers.repair(latest);
        }
        self.dma
            .iter_mut()
            .enumerate()
            .for_each(|(side, dma)| dma.repair(side));
        self.gx.repair(latest);
        self.radio.repair(earliest, latest);
        self.ipc
            .queues
            .iter_mut()
            .for_each(crate::ipc::Queue::repair);
        self.restore_picture();
        // Whoever is due is looked for at once.
        self.next_event = now;
    }
}
