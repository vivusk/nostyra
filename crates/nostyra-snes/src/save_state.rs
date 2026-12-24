//! Save states: every chip's fields, plus validation of untrusted state files.

use crate::apu::{Apu, Timer};
use crate::apu_boot::BootLoader;
use crate::cartridge::MAX_SRAM;
use crate::console::{Console, LineEvent};
use crate::cpu_io::CpuIo;
use crate::cpu_registers::CpuRegisters;
use crate::dma::DmaChannel;
use crate::dsp::Dsp;
use crate::dsp_voice::{Phase, Voice};
use crate::ppu::{Background, Mode7, Ppu, WindowRule};
use crate::ppu_color::RgbPalette;
use crate::spc700::Spc700;
use crate::state_codec::{state_fields, StateCodec, StateItem};

const MAGIC: [u8; 8] = *b"NOSTSNES";
/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version. `state_tests` checks it.
pub const VERSION: u32 = 2;
/// The tag, the version, and how much battery RAM there is.
const HEADER: usize = 16;

state_fields!(CpuRegisters: a, x, y, s, d, pc, pb, db, carry, zero, irq_off, decimal, x8, m8,
    overflow, negative, emulation);
state_fields!(DmaChannel: control, b_address, a_address, a_bank, count, indirect_bank, table,
    line_counter, unused, active, transfer);
state_fields!(CpuIo: pads, auto_pads, serial, strobe, nmitimen, nmi_flag, nmi_pending, nmi_delayed,
    irq_flag, irq_done_on_line, h_time, v_time, in_vblank, hdma_enabled, wram_address, multiplicand,
    dividend, quotient, product, wrio; since 2: tap_pads, tap_serial, tap_auto);
state_fields!(Background: map_base, map_size, tile_base, big_tiles, mosaic, h_scroll, v_scroll);
state_fields!(Mode7: settings, a, b, c, d, center_x, center_y, h_scroll, v_scroll);
state_fields!(WindowRule: enable, logic);
state_fields!(Spc700: pc, a, x, y, sp, carry, zero, irq_on, half, brk, page, overflow, negative);
state_fields!(Timer: enabled, target, stage, counter, ticks_seen);
state_fields!(Voice: phase, envelope, key_on_delay, position, block, header, samples, last_output,
    just_started);

impl StateItem for Phase {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut byte = *self as u8;
        codec.item(&mut byte);
        *self = match byte {
            1 => Self::Attack,
            2 => Self::Decay,
            3 => Self::Sustain,
            _ => Self::Release,
        };
    }
}

impl StateItem for LineEvent {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut byte = *self as u8;
        codec.item(&mut byte);
        *self = match byte {
            0 => Self::Refresh,
            1 => Self::HBlank,
            _ => Self::LineEnd,
        };
    }
}

impl StateItem for BootLoader {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut bytes = self.to_bytes();
        codec.bytes(&mut bytes);
        *self = Self::from_bytes(bytes);
    }
}

impl StateItem for Ppu {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.vram[..]);
        codec.bytes(&mut self.oam);
        macro_rules! fields {
            ($($field:ident),* $(,)?) => { $(codec.field(stringify!($field), &mut self.$field);)* };
        }
        fields!(
            palette,
            blank,
            brightness,
            mode,
            bg3_on_top,
            backgrounds,
            mode7,
            mosaic_size,
            obj_select,
            main_layers,
            sub_layers,
            main_windowed,
            sub_windowed,
            window_edges,
            windows,
            math_control,
            math_layers,
            fixed_color,
            display_settings,
            vram_address,
            vram_step,
            vram_latch,
            oam_address,
            oam_reload,
            oam_latch,
            oam_rotate,
            palette_address,
            palette_latch,
            scroll_latch,
            scroll_latch_h,
            mode7_latch,
            h_counter,
            v_counter,
            counter_high,
            counters_latched,
            sprite_overflow,
            odd_field,
            in_vblank,
            line,
        );
        self.sprite_rows.stale = true;
        if codec.is_loading() {
            self.drawn.forget_all();
            self.rgb = RgbPalette::default();
        }
        // Values used as divisors, indexes or shifts must stay in range whatever the file says.
        self.mode &= 7;
        self.mosaic_size = self.mosaic_size.clamp(1, 16);
        self.brightness &= 0xF;
        self.oam_address &= 0x3FF;
        self.oam_reload &= 0x1FF;
        self.palette_address &= 0x1FF;
    }
}

impl StateItem for Dsp {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.registers);
        macro_rules! fields {
            ($($field:ident),* $(,)?) => { $(codec.field(stringify!($field), &mut self.$field);)* };
        }
        fields!(
            voices,
            counter,
            noise,
            new_keys,
            echo_offset,
            echo_length,
            echo_history,
            echo_history_at
        );
        self.counter %= crate::dsp_tables::COUNTER_RANGE;
        self.echo_history_at &= 7;
        self.echo_offset &= 0x7FFC;
        for voice in &mut self.voices {
            voice.position &= 0xFFFF;
            voice.envelope = voice.envelope.clamp(0, 0x7FF);
            voice.last_output = voice.last_output.clamp(-0x8000, 0x7FFF);
        }
        for value in self.echo_history.iter_mut().flatten() {
            *value = (*value).clamp(-0x4000, 0x3FFF);
        }
    }
}

impl StateItem for Apu {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.ram[..]);
        macro_rules! fields {
            ($($field:ident),* $(,)?) => { $(codec.field(stringify!($field), &mut self.$field);)* };
        }
        fields!(
            smp,
            dsp,
            boot,
            inputs,
            outputs,
            timers,
            boot_rom_mapped,
            dsp_address,
            cycles,
            target,
            dsp_cycles,
            remainder
        );
        // Clocks from a damaged file must not make the catch-up loops run for ages.
        const LIMIT: u64 = 1 << 48;
        const MAX_LAG: u64 = 1 << 16;
        self.smp.page &= 0x100;
        self.cycles %= LIMIT;
        self.target = self
            .target
            .clamp(self.cycles.saturating_sub(MAX_LAG), self.cycles + MAX_LAG);
        self.dsp_cycles = self
            .dsp_cycles
            .clamp(self.cycles.saturating_sub(MAX_LAG), self.cycles);
        self.remainder %= 21_000_000;
        for timer in &mut self.timers {
            timer.ticks_seen = timer.ticks_seen.min(self.cycles >> 7);
        }
        self.dirty = true;
    }
}

impl Console {
    pub(crate) fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        codec.bytes(self.map.wram_mut());
        codec.battery_ram(self.map.sram_mut(), battery_ram);
        macro_rules! fields {
            ($($field:ident),* $(,)?) => { $(codec.field(stringify!($field), &mut self.$field);)* };
        }
        let mut fast_rom = self.bus.fast_rom;
        codec.item(&mut fast_rom);
        self.set_fast_rom(fast_rom);
        fields!(cpu, clock, waiting, stopped);
        macro_rules! bus_fields {
            ($($field:ident),* $(,)?) => { $(codec.field(stringify!($field), &mut self.bus.$field);)* };
        }
        bus_fields!(io, dma, ppu, apu, line_event, apu_clock, line);
        self.sync_chip_state(codec);
        self.cpu.pb &= 0xFF_0000;
        self.cpu.db &= 0xFF_0000;
        self.cpu.apply_index_width();
        self.bus.io.wram_address &= 0x1_FFFF;
        self.clock = self.clock.clamp(0, 4 * crate::console::LINE_CLOCKS);
        self.bus.apu_clock = self.bus.apu_clock.clamp(self.clock - 0x1_0000, self.clock);
        self.bus.line %= self.bus.lines_per_frame;
        self.idle.dirty = true;
    }

    fn size_of_version(&mut self, version: u32, battery_ram: usize) -> usize {
        let mut codec = StateCodec::measure(HEADER, version);
        self.sync_state(&mut codec, battery_ram);
        codec.position()
    }

    pub fn state_size(&mut self) -> usize {
        self.size_of_version(VERSION, self.map.sram_size)
    }

    /// Writes a state; false if the buffer is too small.
    pub fn save_state(&mut self, buffer: &mut [u8]) -> bool {
        if buffer.len() < self.state_size() {
            return false;
        }
        let battery_ram = self.map.sram_size;
        buffer[..8].copy_from_slice(&MAGIC);
        buffer[8..12].copy_from_slice(&VERSION.to_le_bytes());
        buffer[12..HEADER].copy_from_slice(&(battery_ram as u32).to_le_bytes());
        self.sync_state(&mut StateCodec::save(buffer, HEADER, VERSION), battery_ram);
        true
    }

    /// Restores a state of this or an earlier version; false (and no change) if it is not
    /// one of ours.
    pub fn load_state(&mut self, buffer: &[u8]) -> bool {
        let Some((header, _)) = buffer.split_first_chunk::<HEADER>() else {
            return false;
        };
        let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| header[at + i]));
        let (version, battery_ram) = (word(8), word(12) as usize);
        if header[..8] != MAGIC
            || !(1..=VERSION).contains(&version)
            || battery_ram > MAX_SRAM
            || buffer.len() < self.size_of_version(version, battery_ram)
        {
            return false;
        }
        self.sync_state(&mut StateCodec::load(buffer, HEADER, version), battery_ram);
        true
    }
}
