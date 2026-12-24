//! The Atari 7800: a processor, MARIA for the picture, TIA for the sound, RIOT and a
//! cartridge.
//!
//! The processor runs undisturbed until MARIA stops it to fetch the next line.

use nostyra_cpu_6502::Cpu;

use crate::bus7800::Bus;
use crate::cart7800::header::parse;
use crate::cart7800::Memory;
use crate::maria::{FETCH, LINE};
use crate::palette;

const NMI: u16 = 0xFFFA;
/// The processor finishes its instruction before it stands still, within this time.
const INSTRUCTION: i32 = 60;

/// The televisions the console was made for.
pub struct Television {
    pub hz: f64,
    /// Lines in a frame, those with a picture, and the one before the first of them.
    pub lines: i32,
    pub picture: i32,
    pub first: i32,
    /// Lines of the picture that one can see, from the second line after `first` on.
    pub top: i32,
    pub height: usize,
    pub aspect_ratio: f32,
}

pub static NTSC: Television = Television {
    hz: 7_159_090.0,
    lines: 263,
    picture: 243,
    first: 18,
    top: 9,
    height: 223,
    aspect_ratio: 4.0 / 3.0,
};

pub static PAL: Television = Television {
    hz: 7_093_788.0,
    lines: 313,
    picture: 293,
    first: 18,
    top: 9,
    height: 272,
    aspect_ratio: 4.0 / 3.0,
};

pub struct Console7800 {
    pub cpu: Cpu,
    pub bus: Bus,
    /// How far the processor was into this frame when the last one ended.
    pub ahead: i32,
    pub television: &'static Television,
}

impl Console7800 {
    /// `None` if the cartridge is not one this core knows.
    pub fn new(file: &[u8], name: Option<&str>) -> Option<Self> {
        let (rom, layout) = parse(file)?;
        let is_pal = layout
            .is_pal
            .unwrap_or_else(|| name.is_some_and(palette::is_pal_name));
        let television = if is_pal { &PAL } else { &NTSC };
        let mut bus = Bus::new(Memory::new(rom, layout), television.hz);
        bus.maria.display.top = television.first + 1 + television.top;
        bus.maria.display.height = television.height;
        bus.maria.display.set_palette(palette::maria(is_pal));
        bus.blank = [television.first, television.first + television.picture].map(|l| l * LINE);
        let mut console = Self {
            cpu: Cpu::default(),
            bus,
            ahead: 0,
            television,
        };
        console.cpu.zero = 1;
        console.reset();
        Some(console)
    }

    pub fn is_pal(&self) -> bool {
        std::ptr::eq(self.television, &PAL)
    }

    /// Starts the program anew: the cartridge's first bank, no picture and the older console's
    /// buttons. Memory, colours and the chips for sound and time keep what they have: programs
    /// set them up themselves, as they find anything there after power-on.
    pub fn reset(&mut self) {
        let bus = &mut self.bus;
        bus.memory.reset();
        bus.idle.dirty = true;
        bus.maria.zone = Default::default();
        bus.controls = Default::default();
        self.cpu.decimal = false;
        bus.restart_clock(self.ahead);
        let clock = self.cpu.reset(bus, 0);
        self.ahead = bus.time(clock);
    }

    /// Runs from the end of one picture to the end of the next.
    pub fn run_frame(&mut self, render: bool) {
        let television = self.television;
        let bus = &mut self.bus;
        bus.maria.render = render;
        bus.idle.dirty = true;
        bus.begin_frame();
        bus.restart_clock(self.ahead);
        let mut clock = 0;
        let end = television.first + television.picture;
        // The line after the last is only shown.
        for line in television.first - 1..=end {
            let begins = line * LINE + FETCH;
            bus.stop_at(begins);
            clock = self.cpu.run(bus, clock);
            let left = if line < television.first {
                0
            } else {
                end - line
            };
            let (mut halted, mut interrupts) = bus.maria.next_line(&bus.memory, line, left);
            if line < television.first {
                (halted, interrupts) = bus.maria.begin_picture(&bus.memory);
            }
            let time = bus.time(clock);
            // A program that waits for the next line does not notice.
            if halted > 0 && time < begins + INSTRUCTION {
                clock = bus.wait_until(time + halted, clock);
                bus.idle.halted(halted);
            }
            if interrupts {
                bus.idle.dirty = true;
                clock = self.cpu.interrupt(bus, NMI, clock);
            }
        }
        let clocks = television.lines * LINE;
        bus.stop_at(clocks);
        clock = self.cpu.run(bus, clock);
        self.ahead = bus.time(clock) - clocks;
        bus.finish_frame(clocks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A console that counts interrupts at $90 and does nothing else.
    fn counting() -> Console7800 {
        let mut rom = vec![0; 0xC000];
        rom[0xB000..][..11].copy_from_slice(&[
            0xA9, 0x40, 0x85, 0x3C, // 0xF000: lda #0x40, sta CTRL
            0x4C, 0x04, 0xF0, // 0xF004: jmp 0xF004
            0xE6, 0x90, 0x40, 0, // 0xF007: inc 0x90, rti
        ]);
        rom[0xBFFA..].copy_from_slice(&[0x07, 0xF0, 0, 0xF0, 0, 0xF0]);
        let mut console = Console7800::new(&rom, None).unwrap();
        console.bus.maria.zones = 0x1800;
        console
    }

    /// How many interrupts a frame has with zones of these modes.
    fn interrupts(zones: &[u8]) -> u8 {
        let mut console = counting();
        for (at, &mode) in zones.iter().enumerate() {
            // Their lists are in the empty RAM behind.
            for (i, byte) in [mode, 0x24, 0].into_iter().enumerate() {
                console.bus.memory.write(0x1800 + (3 * at + i) as u16, byte);
            }
        }
        console.run_frame(true);
        let before = console.bus.memory.read(0x2090);
        console.run_frame(true);
        console.bus.memory.read(0x2090) - before
    }

    /// The Software Guide's table, and the 8 clocks that it has measured on top.
    #[test]
    fn a_frame_takes_what_the_guide_says_from_the_processor() {
        const FRAMES: usize = 16;
        // 0xF004: inc 0x90, bne 0xF004, inc 0x91, jmp 0xF004
        let mut rom = vec![0; 0xC000];
        rom[0xB000..][..13].copy_from_slice(&[
            0xA9, 0x40, 0x85, 0x3C, 0xE6, 0x90, 0xD0, 0xFC, 0xE6, 0x91, 0x4C, 0x04, 0xF0,
        ]);
        rom[0xBFFA..].copy_from_slice(&[0, 0xF0, 0, 0xF0, 0, 0xF0]);
        let turns = |fetches: bool| {
            let mut console = Console7800::new(&rom, None).unwrap();
            console.bus.maria.zones = 0x1800;
            for (at, byte) in [[0x0F, 0x24, 0].repeat(15), vec![2, 0x24, 0]]
                .concat()
                .into_iter()
                .enumerate()
            {
                console.bus.memory.write(0x1800 + at as u16, byte);
            }
            console.run_frame(false);
            if !fetches {
                console.bus.maria.zone.control = 0;
            }
            let count = |console: &mut Console7800| {
                let [low, high] = [0x2090, 0x2091].map(|at| console.bus.memory.read(at));
                u16::from_le_bytes([low, high])
            };
            let before = count(&mut console);
            // Several frames, so that parts of a turn do not matter.
            for _ in 0..FRAMES {
                console.run_frame(false);
            }
            f64::from(count(&mut console).wrapping_sub(before))
        };
        // A turn is 8 cycles, and 7 more every 256th time.
        let cycles = (turns(false) - turns(true)) * (8.0 + 7.0 / 256.0) / FRAMES as f64;
        // 16 zones of empty lists in 243 lines, the last of which has no zone after it.
        let expected = f64::from(243 * 16 + 16 * 8 + 8) / 4.0;
        assert!((cycles - expected).abs() < 1.0, "{cycles} {expected}");
    }

    #[test]
    fn zones_can_ask_for_an_interrupt() {
        // 243 lines, as many as the picture has.
        let mut zones = [vec![0x0F; 15], vec![2]].concat();
        assert_eq!(interrupts(&zones), 0);
        zones[0] |= 0x80;
        assert_eq!(interrupts(&zones), 1);
        zones[15] |= 0x80;
        assert_eq!(interrupts(&zones), 2);
        // There is no zone after the picture, whatever is in memory there.
        zones.push(0x8F);
        assert_eq!(interrupts(&zones), 2);
        zones[14] = 0x0E;
        assert_eq!(interrupts(&zones), 3);
    }
}
