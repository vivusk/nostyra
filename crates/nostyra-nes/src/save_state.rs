//! Save states: every chip's fields. The file around them is `nostyra_core_kit`'s.
//!
//! States are only made between two frames, so nothing of a half drawn line is in them.

use crate::boards::MAX_RAM;
use crate::cartridge::Region;
use crate::console::{Console, NEVER};
use crate::ppu::Ppu;
use nostyra_core_kit::{state_fields, SavedState, StateCodec, StateItem};
use nostyra_cpu_6502::Cpu;

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version. `state_tests` checks it.
pub const VERSION: u32 = 1;

/// A frame takes less than this many CPU cycles.
const FRAME_CYCLES: i32 = 40_000;

/// A machine with nothing but an opcode that stops the CPU. The CPU keeps to itself whether
/// that has happened, but here it shows, and can be brought about again.
struct Stopping;

impl nostyra_cpu_6502::Bus for Stopping {
    const DECIMAL: bool = false;

    fn deadline(&self) -> i32 {
        1
    }

    fn code(&mut self, _pc: u16) -> u32 {
        0x02
    }

    fn read(&mut self, _address: u16, _clock: i32) -> u8 {
        0
    }

    fn write(&mut self, _address: u16, _value: u8, clock: i32) -> i32 {
        clock
    }
}

struct CpuState<'a>(&'a mut Cpu);

impl StateItem for CpuState<'_> {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let cpu = &mut self.0;
        let mut status = cpu.status();
        let mut stopped = cpu.clone().interrupt(&mut Stopping, 0xFFFE, 0) == 0;
        codec.field("pc", &mut cpu.pc);
        codec.field("a", &mut cpu.a);
        codec.field("x", &mut cpu.x);
        codec.field("y", &mut cpu.y);
        codec.field("s", &mut cpu.s);
        codec.field("status", &mut status);
        codec.field("stopped", &mut stopped);
        if codec.is_loading() {
            let (pc, a, x, y, s) = (cpu.pc, cpu.a, cpu.x, cpu.y, cpu.s);
            **cpu = Cpu::default();
            (cpu.pc, cpu.a, cpu.x, cpu.y, cpu.s) = (pc, a, x, y, s);
            cpu.set_status(status);
            if stopped {
                cpu.run(&mut Stopping, 0);
            }
        }
    }
}

state_fields!(Ppu: palette, oam, latches, oam_address, control, mask, vblank, sprite_hit,
    sprite_overflow, v, t, fine_x, second_write, read_buffer, bus, odd_frame, suppress_vblank);

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    /// Room for the kilobyte that Mesen adds on the MMC5.
    const MAX_BATTERY_RAM: usize = MAX_RAM + 0x400;

    fn tag(&self) -> [u8; 8] {
        // The regions run at other speeds: a state does not fit the other one.
        match self.bus.region {
            Region::Ntsc => *b"NOSTNES\0",
            Region::Pal => *b"NOSTNESP",
            Region::Dendy => *b"NOSTNESD",
        }
    }

    fn battery_ram_size(&self) -> usize {
        self.bus.battery_size
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        let bus = &mut self.bus;
        codec.bytes(bus.map.work_ram());
        codec.battery_ram(bus.battery_ram(), battery_ram);
        codec.bytes(bus.map.other_ram());
        codec.bytes(bus.ppu.own_nametables());
        codec.bytes(bus.ppu.chr_ram());
        codec.field("cpu", &mut CpuState(&mut self.cpu));
        codec.field("ppu", &mut bus.ppu);
        macro_rules! fields {
            ($($field:ident).+) => {
                codec.field(stringify!($($field).+), &mut bus.$($field).+)
            };
        }
        fields!(apu.pulses);
        fields!(apu.triangle);
        fields!(apu.noise);
        fields!(apu.dmc);
        fields!(apu.frame);
        fields!(apu.clock);
        fields!(apu.halts);
        fields!(controllers);
        fields!(board_clock);
        fields!(clock);
        fields!(parity);
        fields!(nmi_at);
        fields!(irq_let_through);
        fields!(one_more);
        fields!(running);
        codec.field("origin", bus.clocks.origin());
        bus.board.sync(codec);
        bus.expansion.sync(codec);
        if codec.is_loading() {
            self.repair_state();
        }
    }
}

impl Console {
    /// Brings values that a damaged file may hold into range, and everything that is worked
    /// out from the state up to date.
    fn repair_state(&mut self) {
        let bus = &mut self.bus;
        bus.clock = bus.clock.clamp(0, FRAME_CYCLES);
        bus.parity &= 1;
        bus.clocks.repair();
        bus.board_clock = bus.board_clock.clamp(bus.clock - FRAME_CYCLES, bus.clock);
        if bus.nmi_at != NEVER {
            bus.nmi_at = bus.nmi_at.clamp(bus.clock - FRAME_CYCLES, bus.clock);
        }
        bus.vblank_seen = false;
        bus.sound_ram_loaded = true;
        bus.board.repair();
        bus.timer = bus.board.timer();
        bus.ppu.rises.watched = bus.timer;
        bus.apu.repair_state(bus.clock);
        bus.expansion.repair(bus.clock);
        bus.ppu.repair_state();
        bus.show_banks();
        bus.idle.dirty = true;
    }
}

impl Ppu {
    fn repair_state(&mut self) {
        self.v &= 0x7FFF;
        self.t &= 0x7FFF;
        self.fine_x &= 7;
        self.latches = self.latches.map(|latch| latch & 1);
        self.start_frame();
        self.sprite_rows.invalidate();
        self.cache.forget_all(&self.palette, self.mask);
        self.show_latched_banks();
    }
}
