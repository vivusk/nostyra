//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec, StateItem};

use crate::cartridge::MAX_RAM;
use crate::console::Console;
use crate::ppu::{Ppu, VRAM_BANK};

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version. `state_tests` checks it.
pub const VERSION: u32 = 1;

macro_rules! fields {
    ($codec:ident, $owner:expr, $($field:ident),* $(,)?) => {
        $($codec.field(stringify!($field), &mut $owner.$field);)*
    };
}

impl StateItem for Ppu {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let vram = if self.color { 2 } else { 1 } * VRAM_BANK;
        codec.bytes(&mut self.vram[..vram]);
        codec.bytes(&mut self.oam);
        fields!(
            codec,
            self,
            lcdc,
            stat,
            scy,
            scx,
            lyc,
            bgp,
            obp,
            wy,
            wx,
            beam,
            next_line,
            next_x,
            window_line,
            window_x,
            line_scroll,
            window_seen,
            window_reached,
            warming_up
        );
        if self.color {
            for palette in &mut self.palettes {
                codec.bytes(palette);
            }
            fields!(codec, self, vram_bank, palette_address, left_wins);
        }
        if codec.is_loading() {
            self.next_x = self.next_x.min(crate::ppu::WIDTH as u8);
            self.next_line = self.next_line.min(crate::ppu::HEIGHT as u8);
            self.window_line = self.window_line.min(crate::ppu::HEIGHT as u8);
            self.line_scroll &= 7;
            self.palette_address = self.palette_address.map(|address| address & 0xBF);
            self.beam.line %= crate::ppu_timing::LINES;
            self.sprites.stale = true;
            self.refresh_colors();
            // The next picture may leave lines out, or all of them with the LCD off.
            self.turned_white = true;
            self.beam.announced = false;
        }
    }
}

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = MAX_RAM;

    /// The Game Boy has less memory than the Color, and so smaller states.
    fn tag(&self) -> [u8; 8] {
        *if self.bus.color {
            b"NOSTGBC\0"
        } else {
            b"NOSTGB\0\0"
        }
    }

    fn battery_ram_size(&self) -> usize {
        self.bus.mem.len() - self.bus.ram_at
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        let bus = &mut self.bus;
        if !codec.is_loading() {
            // What the picture chip has not worked out yet would be lost.
            bus.settle_picture(bus.clock);
        }
        codec.bytes(bus.wram());
        codec.battery_ram(bus.cartridge_ram(), battery_ram);
        codec.bytes(&mut bus.hram);
        codec.field("cpu", &mut self.cpu);
        fields!(codec, self, stopped, hung, repeat_byte);
        fields!(
            codec,
            bus,
            clock,
            irq_flags,
            irq_enable,
            ime,
            halted,
            buttons,
            button_lines,
            timer,
            serial,
            ppu,
            sprite_copy
        );
        if bus.color {
            fields!(
                codec,
                bus,
                wram_bank,
                speed_armed,
                infrared,
                scratch,
                block_copy
            );
        }
        bus.sound.sync(codec);
        bus.mapper.sync(codec);
        if codec.is_loading() {
            self.after_loading();
        }
    }
}

impl Console {
    /// Restores what is not saved, and brings times of a damaged file back into reach.
    fn after_loading(&mut self) {
        let bus = &mut self.bus;
        bus.timer.speed &= u8::from(bus.color);
        bus.cycle = 4 >> bus.timer.speed;
        bus.ppu.fast = bus.timer.speed == 1;
        bus.repair_times();
        bus.map_memory();
        bus.watch_status(bus.clock);
        bus.reschedule();
        self.copy_registers();
    }
}
