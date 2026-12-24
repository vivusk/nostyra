//! Kept lines must be what drawing them again would give.

use crate::ppu::Ppu;

const SEEDS: u32 = 16;

struct Random(u32);

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 12) % limit
    }

    fn byte(&mut self) -> u8 {
        self.below(256) as u8
    }
}

/// Two picture units that get the same writes. The second one has to draw every line.
struct Pair {
    reusing: Ppu,
    drawing: Ppu,
    /// The mode register above and below line 100, as many games split their screen.
    modes: [u8; 2],
    kept: usize,
}

impl Pair {
    fn write(&mut self, register: u8, value: u8) {
        self.reusing.write(register, value);
        self.drawing.write(register, value);
    }

    /// Memories full of noise and random settings.
    fn new(random: &mut Random, seed: u32) -> Self {
        let mode = random.byte() & 0xF8 | (seed % 8) as u8;
        let mut pair = Self {
            reusing: Ppu::new(false),
            drawing: Ppu::new(false),
            modes: [mode, if seed & 8 == 0 { mode } else { mode ^ 4 }],
            kept: 0,
        };
        pair.write(0x15, 0x80);
        for _ in 0..0x8000 {
            // Half of the bytes are empty, or the front layer would hide all others.
            let low = random.byte() * (random.below(2) as u8);
            pair.write(0x18, low);
            pair.write(0x19, random.byte());
            pair.write(0x22, random.byte());
        }
        for _ in 0..544 {
            pair.write(0x04, random.byte());
        }
        for register in (0x07..=0x0C).chain(0x23..=0x32) {
            pair.write(register, random.byte());
        }
        pair.write(0x01, random.byte());
        pair.write(0x06, random.byte() & random.byte());
        // A mode 7 picture of about the normal size.
        for (register, high) in [(0x1B, 1), (0x1C, 0), (0x1D, 0), (0x1E, 1)] {
            pair.write(register, random.byte());
            pair.write(register, high);
        }
        // Few layers, or every line would depend on all of the noise.
        pair.write(0x2C, 1 << random.below(4) | (random.below(2) as u8) << 4);
        pair.write(0x2D, 1 << random.below(4));
        // Interlaced lines differ in every frame.
        let interlace = if random.below(4) == 0 { 2 } else { 0 };
        pair.write(0x33, random.byte() & 0xFC | interlace);
        pair
    }

    fn change(&mut self, random: &mut Random) {
        match random.below(8) {
            0 => {
                for _ in 0..=random.below(3) {
                    self.write(0x16, random.byte());
                    self.write(0x17, random.byte());
                    self.write(0x18, random.byte());
                    self.write(0x19, random.byte());
                }
            }
            1 => {
                self.write(0x21, random.byte());
                self.write(0x22, random.byte());
                self.write(0x22, random.byte());
            }
            2 => {
                self.write(0x02, random.byte());
                self.write(0x03, random.below(2) as u8);
                self.write(0x04, random.byte());
                self.write(0x04, random.byte());
            }
            3 => {
                let register = 0x0D + random.below(8) as u8;
                self.write(register, random.byte());
                self.write(register, random.below(4) as u8);
            }
            4 => {
                let registers = [0x01, 0x07, 0x0B, 0x1A, 0x1B, 0x23, 0x26, 0x2C, 0x31, 0x32];
                let register = registers[random.below(10) as usize];
                self.write(register, random.byte());
            }
            _ => {}
        }
    }

    /// Whether both units made the same picture.
    fn draw_frame(&mut self, random: &mut Random) -> bool {
        let brightness = if random.below(4) == 0 { 7 } else { 15 };
        for ppu in [&mut self.reusing, &mut self.drawing] {
            ppu.start_frame();
            ppu.write(0x00, brightness);
        }
        // Nor may it profit from anything else that is kept.
        self.drawing.scratch = None;
        self.drawing.rgb = Default::default();
        let changes_inside = random.below(4) == 0;
        for line in 1..225 {
            if matches!(line, 1 | 100) {
                self.write(0x05, self.modes[usize::from(line / 100)]);
            }
            if changes_inside && random.below(60) == 0 {
                self.change(random);
            }
            let before = self.reusing.drawn.next();
            self.drawing.drawn.forget_all();
            for ppu in [&mut self.reusing, &mut self.drawing] {
                ppu.line = line;
                ppu.draw_line(line);
            }
            self.kept += usize::from(self.reusing.drawn.next() == before);
            if self.reusing.sprite_overflow != self.drawing.sprite_overflow {
                return false;
            }
        }
        let widths = [&mut self.reusing, &mut self.drawing].map(|ppu| {
            ppu.enter_vblank();
            ppu.settle_width(224)
        });
        widths[0] == widths[1] && self.reusing.frame == self.drawing.frame
    }
}

#[test]
fn kept_lines_are_what_would_be_drawn() {
    let mut kept = 0;
    for seed in 0..SEEDS {
        let mut random = Random(seed * 7919 + 1);
        let mut pair = Pair::new(&mut random, seed);
        for frame in 0..15 {
            assert!(pair.draw_frame(&mut random), "seed {seed}, frame {frame}");
            pair.change(&mut random);
        }
        kept += pair.kept;
    }
    assert!(kept > SEEDS as usize * 500, "only {kept} lines were kept");
}

/// Mode 1 with solid tiles in BG1 and one solid sprite on lines 51-58.
fn simple_picture() -> Ppu {
    let mut ppu = Ppu::new(false);
    ppu.write(0x15, 0x80);
    // Bit planes 0 and 2 are set everywhere: colour 5.
    for _ in 0..0x8000 {
        ppu.write(0x18, 0xFF);
        ppu.write(0x19, 0);
    }
    ppu.oam = [0xF0; 544];
    ppu.oam[512..].fill(0);
    ppu.oam[..4].copy_from_slice(&[100, 50, 0, 0x30]);
    for (index, color) in [(5, 0x1F), (133, 0x3E0)] {
        ppu.write(0x21, index);
        ppu.write(0x22, color as u8);
        ppu.write(0x22, (color >> 8) as u8);
    }
    ppu.write(0x05, 1);
    ppu.write(0x2C, 0x11);
    ppu
}

fn draw(ppu: &mut Ppu, mut before_line: impl FnMut(&mut Ppu, u16)) -> Vec<u32> {
    ppu.start_frame();
    ppu.write(0x00, 0x0F);
    for line in 1..225 {
        before_line(ppu, line);
        ppu.line = line;
        ppu.draw_line(line);
    }
    ppu.enter_vblank();
    ppu.settle_width(224);
    ppu.frame.clone()
}

#[test]
fn a_moved_sprite_disappears_from_its_old_lines() {
    let mut ppu = simple_picture();
    let first = draw(&mut ppu, |_, _| ());
    assert_ne!(first[52 * 512 + 104], first[152 * 512 + 104]);
    for (register, value) in [(0x02, 0), (0x03, 0), (0x04, 100), (0x04, 150)] {
        ppu.write(register, value);
    }
    let second = draw(&mut ppu, |_, _| ());
    assert_eq!(second[52 * 512 + 104], first[152 * 512 + 104]);
    assert_eq!(second[152 * 512 + 104], first[52 * 512 + 104]);
}

#[test]
fn a_new_color_shows_at_once() {
    let mut ppu = simple_picture();
    assert_eq!(draw(&mut ppu, |_, _| ())[0], 0xFF_0000);
    for (register, value) in [(0x21, 5), (0x22, 0), (0x22, 0x7C)] {
        ppu.write(register, value);
    }
    assert_eq!(draw(&mut ppu, |_, _| ())[0], 0x00_00FF);
}

#[test]
fn stretched_lines_are_not_stretched_twice() {
    // The lower half is hi-res, so the upper one is stretched to its width.
    let split = |ppu: &mut Ppu, line| match line {
        1 => ppu.write(0x05, 1),
        100 => ppu.write(0x05, 5),
        _ => (),
    };
    let mut ppu = simple_picture();
    let first = draw(&mut ppu, split);
    assert_ne!(first[52 * 512 + 200], first[52 * 512 + 199]);
    assert!(first == draw(&mut ppu, split));
}
