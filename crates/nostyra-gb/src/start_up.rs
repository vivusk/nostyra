//! The state the console's own start-up program leaves behind. We have no such program, so
//! games start right after it.

use crate::console::Console;
use crate::cpu_registers::{Flags, Registers};
use crate::ppu::LCD_ON;
use crate::ppu_timing::{FRAME, LINE, VBLANK_IRQ};

/// The logo in the cartridge's header.
const LOGO: std::ops::Range<usize> = 0x104..0x134;
/// Clocks the start-up program ran; long enough for its chime to fade away.
const POWER_ON_TIME: u64 = 80 * FRAME;
/// Counter behind the divider when the game takes over.
const COUNTER: u64 = 0xABCC;
const COUNTER_COLOR: u64 = 0x1EA0;
/// Where the beam is then: clocks since the top of the picture.
const BEAM: u64 = 153 * LINE + 400;
const BEAM_COLOR: u64 = 144 * LINE + 168;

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
        if color {
            // The logo was read to this place to check it. Super Mario Bros. Deluxe takes
            // a byte of it for a flag of its own before it writes there.
            let (logo, hram) = (&bus.mem[LOGO], &mut bus.hram[..LOGO.len()]);
            hram.copy_from_slice(logo);
        } else {
            self.show_logo();
        }
        let bus = &mut self.bus;
        let on = POWER_ON_TIME - if color { BEAM_COLOR } else { BEAM } + 4;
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
        for (i, &byte) in self.bus.mem[LOGO].iter().enumerate() {
            for (half, bits) in [byte >> 4, byte & 0xF].into_iter().enumerate() {
                let wide = (0..4).fold(0, |wide, bit| wide | ((bits >> bit & 1) * 3) << (2 * bit));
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
    Registers {
        a: (af >> 8) as u8,
        flags: Flags::from_byte(af as u8),
        bc,
        de,
        hl,
        sp: 0xFFFE,
        pc: 0x100,
    }
}

#[cfg(test)]
mod tests {
    use crate::test_programs::console;

    #[test]
    fn the_color_leaves_the_logo_in_high_ram() {
        let logo: Vec<u8> = (1..=48).collect();
        let color = console(0, 0, true, 0x8000, &[(0x104, &logo)]);
        assert_eq!(color.bus.hram[..48], logo);
        assert_eq!(color.bus.hram[48..], [0; 79]);
        assert_eq!(
            console(0, 0, false, 0x8000, &[(0x104, &logo)]).bus.hram,
            [0; 127]
        );
    }
}
