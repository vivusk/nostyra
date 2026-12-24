//! GP0: drawing commands.

use crate::gpu::{status, Gpu, Phase, MOST_WORK};
use crate::paint::{pack, shade, texture, Paint, HEIGHT, WIDTH};
use crate::shapes::{Canvas, Corner};

/// Bits of a drawing command.
mod bit {
    pub const RAW: u32 = 1 << 24;
    pub const BLENDS: u32 = 1 << 25;
    pub const TEXTURED: u32 = 1 << 26;
    /// A quad, or a line of several pieces.
    pub const LONG: u32 = 1 << 27;
    pub const SMOOTH: u32 = 1 << 28;
}

/// The palette cache holds none.
pub const NO_CLUT: u32 = u32::MAX;

/// Setup of a shape, in processor cycles.
const SETUP: u64 = 16;
const TRIANGLE_SETUP: u64 = 48;

/// How many words a command has. Lines of several pieces go on after that.
fn length(command: u32) -> usize {
    let has = |bit: u32| usize::from(command & bit != 0);
    match command >> 29 {
        0 if command >> 24 == 2 => 3,
        1 => {
            let corners = 3 + has(bit::LONG);
            corners * (1 + has(bit::TEXTURED) + has(bit::SMOOTH)) + 1 - has(bit::SMOOTH)
        }
        2 => 3 + has(bit::SMOOTH),
        3 => 2 + has(bit::TEXTURED) + usize::from(command >> 27 & 3 == 0),
        4 => 4,
        5 | 6 => 3,
        _ => 1,
    }
}

fn signed(value: u32) -> i32 {
    (value << 21) as i32 >> 21
}

fn channels(color: u32) -> [i32; 3] {
    [color, color >> 8, color >> 16].map(|channel| (channel & 0xFF) as i32)
}

impl Gpu {
    /// Takes a word for GP0.
    pub fn write_command(&mut self, word: u32, now: u64) {
        match self.phase {
            Phase::Receive => return self.receive(word),
            Phase::Line => return self.go_on_with_line(word, now),
            Phase::Command | Phase::Send => {}
        }
        self.command[self.received as usize & 15] = word;
        self.received += 1;
        if (self.received as usize) < length(self.command[0]) {
            return;
        }
        self.received = 0;
        let is_swamped = self.busy_until > now + MOST_WORK - (1 << 22);
        let time =
            if is_swamped && matches!(self.command[0] >> 24, 0x02 | 0x20..=0x3F | 0x60..=0x9F) {
                0
            } else {
                self.run_command()
            };
        self.add_work(time, now);
    }

    fn add_work(&mut self, time: u64, now: u64) {
        self.busy_until = (self.busy_until.max(now) + time).min(now + MOST_WORK);
    }

    /// Runs a complete command and returns how long it takes.
    fn run_command(&mut self) -> u64 {
        let command = self.command[0];
        match command >> 24 {
            0x01 => self.clut_place = NO_CLUT,
            0x02 => return 46 + u64::from(self.fill()) / 12,
            0x1F => self.status |= status::INTERRUPT,
            0x20..=0x3F => return self.draw_polygon(),
            0x40..=0x5F => return self.draw_line(),
            0x60..=0x7F => return self.draw_rectangle(),
            0x80..=0x9F => return 16 + u64::from(self.copy()) * 4 / 3,
            0xA0..=0xBF => self.start_transfer(Phase::Receive),
            0xC0..=0xDF => self.start_transfer(Phase::Send),
            0xE1 => {
                self.set_page(command, 0x7FF);
                self.flips = command >> 12 & 3;
            }
            0xE2 => self.window = command & 0xF_FFFF,
            0xE3 => self.area[0] = command & 0xF_FFFF,
            0xE4 => self.area[1] = command & 0xF_FFFF,
            0xE5 => self.offset = command & 0x3F_FFFF,
            0xE6 => self.status = self.status & !(3 << 11) | (command & 3) << 11,
            _ => {}
        }
        0
    }

    /// Changes the texture page and what else `mask` selects of the draw mode.
    fn set_page(&mut self, value: u32, mask: u32) {
        let upper = if self.has_large_memory {
            (value >> 11 & 1) << 15
        } else {
            0
        };
        self.status = self.status & !(mask | 1 << 15) | value & mask | upper;
    }

    /// The bits that go into each pixel, and whether marked pixels are protected.
    pub(crate) fn masking(&self) -> (u16, bool) {
        (
            (self.status >> 11 & 1) as u16 * crate::paint::MASK,
            self.status >> 12 & 1 != 0,
        )
    }

    /// With interlace, the lines on display cannot be drawn unless a setting allows it.
    pub(crate) fn skipped_lines(&self) -> Option<i32> {
        const FULL_HEIGHT: u32 = 1 << 19 | 1 << 22;
        (self.status & FULL_HEIGHT == FULL_HEIGHT && self.status & 1 << 10 == 0)
            .then(|| i32::from(!self.draws_odd_lines))
    }

    /// `can_dither`: this kind of shape does so if the draw mode says so.
    fn paint(&mut self, command: u32, clut: u32, can_dither: bool) -> Paint {
        let has = |bit: u32| command & bit != 0;
        let texture = if !has(bit::TEXTURED) {
            texture::NONE
        } else {
            match self.status >> 7 & 3 {
                0 => texture::FOUR_BITS,
                1 => texture::EIGHT_BITS,
                _ => texture::DIRECT,
            }
        };
        let shade = match texture {
            texture::NONE if has(bit::SMOOTH) => shade::SMOOTH,
            texture::NONE => shade::FLAT,
            _ if has(bit::RAW) => shade::FLAT,
            _ if has(bit::SMOOTH) => shade::SMOOTH,
            _ => shade::TINT,
        };
        if matches!(texture, texture::FOUR_BITS | texture::EIGHT_BITS) {
            self.load_clut(clut, texture);
        }
        let (set_mask, checks_mask) = self.masking();
        let window = |shift: u32| (self.window >> shift & 31) * 8;
        Paint {
            texture,
            shade,
            blends: has(bit::BLENDS),
            blend_mode: (self.status >> 5 & 3) as u8,
            dithers: can_dither && self.status >> 9 & 1 != 0,
            flat: pack(channels(command).map(|channel| channel as u32)),
            set_mask,
            checks_mask,
            page: [(self.status & 15) * 64, (self.status >> 4 & 1) * 256],
            window_keep: [!window(0), !window(5)],
            window_add: [window(10) & window(0), window(15) & window(5)],
        }
    }

    /// Reads a palette, unless it is the one that was used last.
    fn load_clut(&mut self, place: u32, texture: u8) {
        let place = place & 0x7FFF;
        let is_long = texture == texture::EIGHT_BITS;
        let wanted = place | u32::from(is_long) << 16;
        // The long one of the same place serves both.
        if self.clut_place == wanted || self.clut_place == place | 1 << 16 {
            return;
        }
        self.clut_place = wanted;
        let (x, y) = (
            (place & 63) as usize * 16,
            (place >> 6) as usize & (HEIGHT - 1),
        );
        let count = if is_long { 256 } else { 16 };
        for (i, color) in self.clut[..count].iter_mut().enumerate() {
            *color = self.vram[y * WIDTH + ((x + i) & (WIDTH - 1))];
        }
    }

    fn canvas(&mut self) -> Canvas<'_> {
        let skipped = self.skipped_lines();
        let bounds =
            |shift: u32, mask: u32| self.area.map(|corner| (corner >> shift & mask) as i32);
        Canvas {
            columns: bounds(0, 0x3FF),
            lines: bounds(10, 0x1FF),
            vram: &mut self.vram,
            clut: &self.clut,
            skipped,
        }
    }

    /// Applies the drawing offset.
    fn corner(&self, place: u32) -> Corner {
        Corner {
            x: signed((place & 0x7FF).wrapping_add(self.offset & 0x7FF)),
            y: signed((place >> 16 & 0x7FF).wrapping_add(self.offset >> 11)),
            ..Corner::default()
        }
    }

    fn draw_polygon(&mut self) -> u64 {
        let command = self.command[0];
        let has = |bit: u32| command & bit != 0;
        let count = if has(bit::LONG) { 4 } else { 3 };
        let mut corners = [Corner::default(); 4];
        let mut attributes = [0; 4];
        let mut color = command;
        let mut at = 1;
        for i in 0..count {
            if has(bit::SMOOTH) && i > 0 {
                color = self.command[at];
                at += 1;
            }
            corners[i] = self.corner(self.command[at]);
            corners[i].color = channels(color);
            at += 1;
            if has(bit::TEXTURED) {
                let word = self.command[at];
                corners[i].place = [(word & 0xFF) as i32, (word >> 8 & 0xFF) as i32];
                attributes[i] = word >> 16;
                at += 1;
            }
        }
        if has(bit::TEXTURED) {
            self.set_page(attributes[1], 0x1FF);
        }
        let modulates = has(bit::TEXTURED) && !has(bit::RAW);
        let paint = self.paint(command, attributes[0], has(bit::SMOOTH) || modulates);
        let mut canvas = self.canvas();
        let [a, b, c, d] = corners;
        let mut pixels = canvas.triangle([a, b, c], &paint);
        if count == 4 {
            pixels += canvas.triangle([b, c, d], &paint);
        }
        TRIANGLE_SETUP * (count as u64 - 2) + time_for(pixels, &paint)
    }

    fn draw_rectangle(&mut self) -> u64 {
        let command = self.command[0];
        let is_textured = command & bit::TEXTURED != 0;
        let mut corner = self.corner(self.command[1]);
        corner.color = channels(command);
        let texture = if is_textured { self.command[2] } else { 0 };
        corner.place = [(texture & 0xFF) as i32, (texture >> 8 & 0xFF) as i32];
        let size = match command >> 27 & 3 {
            0 => {
                let size = self.command[2 + usize::from(is_textured)];
                [(size & 0x3FF) as i32, (size >> 16 & 0x1FF) as i32]
            }
            1 => [1, 1],
            2 => [8, 8],
            _ => [16, 16],
        };
        // The bit for smooth shades belongs to the size.
        let paint = self.paint(command & !bit::SMOOTH, texture >> 16, false);
        let flips = [self.flips & 1 != 0, self.flips & 2 != 0];
        let pixels = self.canvas().rectangle(corner, size, flips, &paint);
        SETUP + time_for(pixels, &paint)
    }

    fn draw_line(&mut self) -> u64 {
        let command = self.command[0];
        let is_smooth = command & bit::SMOOTH != 0;
        let mut from = self.corner(self.command[1]);
        from.color = channels(command);
        let (color, place) = if is_smooth {
            (self.command[2], self.command[3])
        } else {
            (command, self.command[2])
        };
        let mut to = self.corner(place);
        to.color = channels(color);
        let mut paint = self.paint(command & !bit::TEXTURED, 0, true);
        if paint.dithers {
            // Lines are dithered, even with one colour.
            paint.shade = shade::SMOOTH;
        }
        let pixels = self.canvas().line(from, to, &paint);
        if command & bit::LONG != 0 {
            // The end is where the next piece starts.
            self.command[0] = command & 0xFF00_0000 | color & 0xFF_FFFF;
            self.command[1] = place;
            self.received = 0;
            self.phase = Phase::Line;
        }
        SETUP + time_for(pixels, &paint)
    }

    fn go_on_with_line(&mut self, word: u32, now: u64) {
        let is_smooth = self.command[0] & bit::SMOOTH != 0;
        if self.received == 0 && word & 0xF000_F000 == 0x5000_5000 {
            self.phase = Phase::Command;
            return;
        }
        self.command[(2 + self.received as usize) & 15] = word;
        self.received += 1;
        if self.received > u32::from(is_smooth) {
            let time = self.draw_line();
            self.add_work(time, now);
        }
    }
}

/// Measured on the hardware with large shapes, but for textures with 8 bits: those are
/// between the others, as they need half as much from video memory as those with 15.
fn time_for(pixels: u32, paint: &Paint) -> u64 {
    let pixels = u64::from(pixels);
    let time = match paint.texture {
        texture::NONE if paint.blends || paint.checks_mask => pixels * 3 / 4,
        texture::NONE => pixels / 2,
        texture::FOUR_BITS => pixels,
        texture::EIGHT_BITS => pixels * 4 / 3,
        _ => pixels * 8 / 3,
    };
    // The display takes its share.
    time + time / 18
}
