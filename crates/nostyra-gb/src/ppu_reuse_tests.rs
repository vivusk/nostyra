//! Lines kept from the last frame must be what drawing them again would give.

use crate::ppu::Ppu;
use crate::ppu_timing::{FRAME, LINE};
use crate::test_programs::Random;

/// The time of the first writes.
const BEGIN: u64 = 1 << 20;

/// Two picture chips that get the same writes. The second one has to draw every line.
struct Pair {
    keeping: Ppu,
    drawing: Ppu,
}

impl Pair {
    fn each(&mut self, change: impl Fn(&mut Ppu)) {
        change(&mut self.keeping);
        change(&mut self.drawing);
    }

    fn new(random: &mut Random, color: bool) -> Self {
        let mut pair = Self {
            keeping: Ppu::new(color),
            drawing: Ppu::new(color),
        };
        for bank in 0..if color { 2 } else { 1 } {
            pair.each(|ppu| ppu.vram_bank = bank);
            for at in 0..0x2000 {
                // Half of the bytes are empty, so that something shows behind the front.
                let value = random.byte() * random.below(2) as u8;
                pair.each(|ppu| ppu.write_vram(0x8000 + at, value, BEGIN));
            }
        }
        for at in 0..160 {
            let value = random.byte();
            pair.each(|ppu| ppu.write_oam(0xFE00 + at, value, BEGIN));
        }
        if color {
            for side in 0..2 {
                pair.each(|ppu| ppu.palette_address[side] = 0x80);
                for _ in 0..64 {
                    let value = random.byte();
                    pair.each(|ppu| ppu.write_palette(side, value, BEGIN));
                }
            }
        }
        for register in [0x42, 0x43, 0x47, 0x48, 0x49, 0x4A, 0x4B] {
            let value = random.byte();
            pair.each(|ppu| ppu.write(register, value, BEGIN));
        }
        let control = random.byte() | 0x80;
        pair.each(|ppu| ppu.write(0x40, control, BEGIN));
        pair
    }

    /// One change of a random kind.
    fn change(&mut self, random: &mut Random, clock: u64) {
        // Whether the program looked at the beam before must not matter either.
        self.drawing.read_ly(clock);
        let (value, place) = (random.byte(), random.below(0x2000) as u16);
        match random.below(12) {
            0 => self.each(|ppu| ppu.write(0x40, value | 0x80, clock)),
            kind @ 1..=6 => {
                let register = [0x42, 0x43, 0x47, 0x48, 0x4A, 0x4B][kind as usize - 1];
                self.each(|ppu| ppu.write(register, value, clock));
            }
            7 | 8 => self.each(|ppu| ppu.write_vram(0x8000 + place, value, clock)),
            9 | 10 => self.each(|ppu| ppu.write_oam(0xFE00 + place % 160, value, clock)),
            _ => self.each(|ppu| {
                ppu.palette_address[usize::from(value & 1)] = value >> 1 & 63;
                ppu.write_palette(usize::from(value & 1), value ^ 0x5A, clock);
            }),
        }
    }
}

#[test]
fn kept_lines_look_like_drawn_ones() {
    for seed in 0..24 {
        let mut random = Random(seed * 77 + 5);
        let color = seed & 1 != 0;
        let mut pair = Pair::new(&mut random, color);
        let mut pictures = Vec::new();
        for frame in 1..40u64 {
            // Some frames change nothing, some a little, some in the middle of lines.
            let mut clock = BEGIN + (frame - 1) * FRAME + 145 * LINE;
            for _ in 0..random.below(5) {
                clock += u64::from(random.below(16_000));
                pair.change(&mut random, clock);
            }
            pair.drawing.drawn.forget_all();
            pair.each(|ppu| {
                ppu.run_events(BEGIN + frame * FRAME + 145 * LINE);
            });
            assert!(
                pair.keeping.pixels == pair.drawing.pixels,
                "seed {seed}, frame {frame}"
            );
            pictures.push(pair.keeping.pixels.clone());
        }
        pictures.dedup();
        assert!(pictures.len() > 5, "seed {seed} shows too little");
    }
}
