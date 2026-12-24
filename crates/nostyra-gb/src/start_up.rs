//! The state the console's own start-up program leaves behind. We have no such program, so
//! games start right after it.

use crate::console::Console;
use crate::cpu_registers::Registers;
use crate::ppu::LCD_ON;
use crate::ppu_timing::{FRAME, LINE, VBLANK_IRQ};

/// Clocks the start-up program ran; long enough for its chime to fade away.
const POWER_ON_TIME: u64 = 80 * FRAME;
/// Counter behind the divider when the game takes over.
const COUNTER: u64 = 0xABCC;
const COUNTER_COLOR: u64 = 0x1EA0;
/// The beam is on the last line of the frame, this far into it.
const DOT: u64 = 400;
const DOT_COLOR: u64 = 400;

impl Console {
    pub(crate) fn start_up(&mut self) {
        let color = self.bus.color;
        self.cpu = if color {
            registers(0x1180, 0x0000, 0xFF56, 0x000D)
        } else {
            // The header's checksum was the last thing calculated.
            let flags = if self.bus.mem[0x14D] == 0 { 0x80 } else { 0xB0 };
            registers(0x0100 | flags, 0x0013, 0x00D8, 0x014D)
        };
        self.play_chime();
        let bus = &mut self.bus;
        bus.clock = POWER_ON_TIME;
        bus.map_memory();
        let counter = if color { COUNTER_COLOR } else { COUNTER };
        bus.timer.set_counter(POWER_ON_TIME, counter);
        let next = ((counter >> 13) + 1) << 13;
        bus.sound.set_next_tick(bus.timer.time_of(next));
        bus.irq_flags = VBLANK_IRQ;
        if !color {
            self.show_logo();
        }
        let bus = &mut self.bus;
        // Switched on so that line 153 is where it should be now.
        let dot = if color { DOT_COLOR } else { DOT };
        let on = POWER_ON_TIME - (153 * LINE + dot) + 4;
        bus.button_lines = 0;
        bus.ppu.write(0x47, 0xFC, 0);
        (bus.ppu.obp, bus.sprite_copy.source) = if color {
            ([0; 2], 0)
        } else {
            ([0xFF; 2], 0xFF)
        };
        bus.ppu.write(0x40, LCD_ON | 0x11, on);
        bus.ppu.beam.next_vblank += FRAME;
        bus.ppu.settle(POWER_ON_TIME);
        bus.ppu.warming_up = false;
        bus.watch_status(POWER_ON_TIME);
        bus.reschedule();
    }

    /// Programs read back what the chime was played with.
    fn play_chime(&mut self) {
        let color = self.bus.color;
        let sound = &mut self.bus.sound;
        for (register, value) in [
            (0x26, 0x80),
            (0x11, 0x80),
            (0x12, 0xF3),
            (0x25, 0xF3),
            (0x24, 0x77),
            (0x13, 0xC1),
            (0x14, 0x87),
        ] {
            sound.write(register, value, 0);
        }
        if color {
            for register in (0x31..0x40).step_by(2) {
                sound.write(register, 0xFF, 0);
            }
        }
        sound.set_muted(true);
        sound.finish(POWER_ON_TIME);
        sound.set_muted(false);
    }

    /// The logo from the cartridge's header, twice as large, in the middle of the screen.
    fn show_logo(&mut self) {
        let ppu = &mut self.bus.ppu;
        for (i, &byte) in self.bus.mem[0x104..0x134].iter().enumerate() {
            for (half, bits) in [byte >> 4, byte & 0xF].into_iter().enumerate() {
                let wide = (0..4).fold(0, |wide, bit| wide | (bits >> bit & 1) * 3 << (2 * bit));
                let at = 0x10 + 8 * i + 4 * half;
                (ppu.vram[at], ppu.vram[at + 2]) = (wide, wide);
            }
        }
        for i in 0..12 {
            ppu.vram[0x1904 + i] = 1 + i as u8;
            ppu.vram[0x1924 + i] = 13 + i as u8;
        }
    }
}

fn registers(af: u16, bc: u16, de: u16, hl: u16) -> Registers {
    let mut registers = Registers::default();
    registers.a = (af >> 8) as u8;
    (registers.sp, registers.pc) = (0xFFFE, 0x100);
    registers.set_flags(af as u8);
    registers.set_bc(bc);
    registers.set_de(de);
    registers.set_hl(hl);
    registers
}
