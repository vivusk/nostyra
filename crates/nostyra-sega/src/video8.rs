//! The video chips of the 8-bit consoles: Texas Instruments' TMS9918 in the SG-1000 and its
//! successors by Sega, which add "mode 4" and keep the older modes.
//!
//! A line is drawn in one go, when it ends or before a write that comes too late for it. What the program can notice of the sprites is
//! worked out for every line, whether it is drawn or not.

mod mode4;
mod ports;
mod sprites;
#[cfg(test)]
mod tests;
mod tiles;
mod tms_modes;

use crate::paint::paint;
use crate::system::System;
use nostyra_core_kit::{state_fields, StateCodec, StateItem};
use sprites::SpriteRows;

pub const WIDTH: usize = 256;
pub const MAX_HEIGHT: usize = 240;
const VRAM: usize = 0x4000;
/// Colour numbers a line may have.
const COLORS: usize = 0x80;

/// Bits of the status register.
const FRAME_DONE: u8 = 0x80;
const TOO_MANY_SPRITES: u8 = 0x40;
const COLLISION: u8 = 0x20;

/// In a line of colour numbers: this background pixel covers sprites.
const IN_FRONT: u8 = 0x80;
/// Colour numbers from here on are the fixed colours of the older modes. The first one is
/// the backdrop, which shines through where they are transparent.
const FIXED_COLORS: u8 = 0x40;
const BACKDROP: u8 = FIXED_COLORS;

/// The colours of the older modes.
const TMS_COLORS: [u32; 16] = [
    0x00_0000, 0x00_0000, 0x21_C842, 0x5E_DC78, 0x54_55ED, 0x7D_76FC, 0xD4_524D, 0x42_EBF5,
    0xFC_5554, 0xFF_7978, 0xD4_C154, 0xE6_CE80, 0x21_B03B, 0xC9_5BBA, 0xCC_CCCC, 0xFF_FFFF,
];

/// The same on the Master System, which has to make do with its own 64 colours.
const SEGA_COLORS: [u8; 16] = [
    0x00, 0x00, 0x08, 0x0C, 0x10, 0x30, 0x01, 0x3C, 0x02, 0x03, 0x05, 0x0F, 0x04, 0x33, 0x15, 0x3F,
];

/// Video memory is watched for changes in blocks of 256 bytes, a bit each.
type Blocks = u64;

/// What a line was made of when it was drawn, to know whether it has to be drawn again.
#[derive(Clone, Copy, Default)]
struct DrawnLine {
    /// Registers and vertical scrolling; `None` if the line has never been drawn.
    settings: Option<[u8; 11]>,
    /// The counters of changes at that time.
    vram: u64,
    palette: u64,
    /// Names and patterns of background and sprites.
    blocks: Blocks,
    /// The sprites' entries in their table.
    sprites: [[u8; 4]; 8],
}

/// Two bits per channel.
fn sega_color(value: u8) -> u32 {
    let [r, g, b] = [value & 3, value >> 2 & 3, value >> 4 & 3].map(|c| c * 85);
    u32::from_be_bytes([0, r, g, b])
}

pub struct Video8 {
    system: System,
    pub pal: bool,
    vram: Box<[u8; VRAM]>,
    /// Master System: 32 colours of one byte; Game Gear: of two.
    colors: [u8; 64],
    registers: [u8; 16],
    address: u16,
    /// What the last command asked for: 0 read, 1 write, 2 register, 3 palette.
    command: u8,
    /// Whether the first half of a command has arrived.
    half_command: bool,
    read_buffer: u8,
    color_latch: u8,
    status: u8,
    line_counter: u8,
    line_done: bool,
    /// Vertical scrolling only changes between frames.
    scroll_y: u8,
    pub line: u16,
    /// From line 0 until the picture ends, which it does only once, whatever the program
    /// does to its height in between.
    in_picture: bool,

    /// The current line, until it is drawn.
    waiting: Option<usize>,
    /// Horizontal scrolling as the line started.
    scroll_x: u8,
    rows: SpriteRows,
    palette: Box<[u32; COLORS]>,
    /// Go up with every real change.
    vram_changes: u64,
    palette_changes: u64,
    /// `vram_changes` at the last change of each block.
    block_changes: [u64; VRAM >> 8],
    drawn: Box<[DrawnLine; MAX_HEIGHT]>,
    numbers: Box<[[u8; WIDTH]; MAX_HEIGHT]>,
    pixels: Vec<u32>,
}

state_fields!(Video8: colors, registers, address, command, half_command, read_buffer,
    color_latch, status, line_counter, line_done, scroll_y, line, in_picture);

impl Video8 {
    pub fn new(system: System, pal: bool) -> Self {
        let mut video = Self {
            system,
            pal,
            vram: Box::new([0; VRAM]),
            colors: [0; 64],
            registers: [0; 16],
            address: 0,
            command: 0,
            half_command: false,
            read_buffer: 0,
            color_latch: 0,
            status: 0,
            line_counter: 0xFF,
            line_done: false,
            scroll_y: 0,
            line: crate::vdp::FIRST_LINE,
            in_picture: true,
            waiting: None,
            scroll_x: 0,
            rows: SpriteRows::default(),
            palette: Box::new([0; COLORS]),
            vram_changes: 0,
            palette_changes: 0,
            block_changes: [0; VRAM >> 8],
            drawn: Box::new([DrawnLine::default(); MAX_HEIGHT]),
            numbers: Box::new([[0; WIDTH]; MAX_HEIGHT]),
            pixels: vec![0; WIDTH * MAX_HEIGHT],
        };
        if system != System::Sg1000 {
            // As the console's own start-up program leaves them.
            video.registers[..11]
                .copy_from_slice(&[0x36, 0x80, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB, 0, 0, 0, 0xFF]);
        }
        video.refresh_palette();
        video
    }

    pub fn lines_per_frame(&self) -> u16 {
        if self.pal {
            313
        } else {
            262
        }
    }

    fn mode4(&self) -> bool {
        self.registers[0] & 4 != 0
    }

    fn enabled(&self) -> bool {
        self.registers[1] & 0x40 != 0
    }

    /// Lines of the picture: 192, or 224 or 240 on later chips.
    pub fn height(&self) -> usize {
        if self.system != System::Sg1000 && self.registers[0] & 6 == 6 {
            match self.registers[1] & 0x18 {
                0x10 => return 224,
                0x08 => return 240,
                _ => {}
            }
        }
        192
    }

    pub fn irq(&self) -> bool {
        self.status & FRAME_DONE != 0 && self.registers[1] & 0x20 != 0
            || self.line_done && self.registers[0] & 0x10 != 0
    }

    /// Lines from the start of the current one, which has begun, to the next moment that
    /// matters to the processor even if it does not look: an interrupt or the end of the
    /// picture.
    pub fn lines_until_event(&self) -> u16 {
        let (line, height, all) = (self.line, self.height() as u16, self.lines_per_frame());
        if line == height && self.registers[1] & 0x20 != 0 {
            return 1;
        }
        let end = if self.in_picture {
            height.saturating_sub(line).max(1)
        } else {
            all - line + height
        };
        if self.registers[0] & 0x10 == 0 || self.line_done {
            return end;
        }
        let counter = if line < height || line == all - 1 {
            u16::from(self.line_counter) + 1
        } else {
            all - line + u16::from(self.registers[10])
        };
        end.min(counter)
    }

    /// Starts the current line; `draw` says whether anybody will look at it.
    pub fn start_line(&mut self, draw: bool) {
        let (line, height) = (usize::from(self.line), self.height());
        if line == 0 {
            self.scroll_y = self.registers[9];
        }
        if line < height {
            self.visible_line(line, draw);
        }
        if line > height {
            self.line_counter = self.registers[10];
        } else if self.line_counter == 0 {
            self.line_counter = self.registers[10];
            self.line_done = true;
        } else {
            self.line_counter -= 1;
        }
    }

    /// Ends the current line and goes to the next one.
    pub fn end_line(&mut self) {
        self.draw_waiting();
        if usize::from(self.line) == self.height() {
            self.status |= FRAME_DONE;
        }
        self.line = (self.line + 1) % self.lines_per_frame();
        self.in_picture |= self.line == 0;
    }

    /// Whether the picture has ended with the last line.
    pub fn takes_picture(&mut self) -> bool {
        let ends = self.in_picture && usize::from(self.line) >= self.height();
        self.in_picture &= !ends;
        ends
    }

    fn visible_line(&mut self, line: usize, draw: bool) {
        if self.enabled() {
            self.check_sprites(line);
        }
        // The Game Gear shows a part of the picture only.
        self.waiting = (draw && self.visible_rows().contains(&line)).then_some(line);
        self.scroll_x = self.registers[8];
    }

    /// Draws the current line if a write `since` cycles after its start comes too late to
    /// change it. Without such a write there is time until the line ends.
    #[inline]
    fn draw_before(&mut self, since: i32, too_late: i32) {
        if self.waiting.is_some() && since >= too_late {
            self.draw_waiting();
        }
    }

    fn draw_waiting(&mut self) {
        if let Some(line) = self.waiting.take() {
            self.show_line(line);
        }
    }

    /// Draws a line unless the last picture has it already.
    fn show_line(&mut self, line: usize) {
        let settings = std::array::from_fn(|i| match i {
            // The backdrop is a matter of the palette, but not in the text mode.
            7 if self.mode4() || self.registers[1] & 0x10 == 0 => 0,
            8 => self.scroll_x,
            10 => self.scroll_y,
            _ => self.registers[i],
        });
        // Written to since the line started.
        self.refresh_rows();
        let same = self.drawn[line].settings == Some(settings) && self.has_same_memory(line);
        if !same {
            let mut numbers = [0; WIDTH];
            let blocks = if !self.enabled() {
                numbers.fill(BACKDROP);
                0
            } else if self.mode4() {
                self.draw_mode4(line, &mut numbers)
            } else {
                self.draw_tms(line, &mut numbers)
            };
            self.numbers[line] = numbers;
            let sprites = self.sprites_on(line);
            let drawn = &mut self.drawn[line];
            drawn.settings = Some(settings);
            drawn.blocks = blocks;
            drawn.sprites = sprites;
        }
        let palette = std::mem::replace(&mut self.drawn[line].palette, self.palette_changes);
        self.drawn[line].vram = self.vram_changes;
        if same && palette == self.palette_changes {
            return;
        }
        let row = &mut self.pixels[line * WIDTH..][..WIDTH];
        paint(&self.numbers[line], &self.palette, row);
    }

    /// Whether the memory that a line was made of is still the same.
    fn has_same_memory(&mut self, line: usize) -> bool {
        let old = &self.drawn[line];
        if old.vram == self.vram_changes {
            return true;
        }
        let changed = |block: usize| self.block_changes[block % (VRAM >> 8)] > old.vram;
        let mut blocks = old.blocks;
        while blocks != 0 {
            if changed(blocks.trailing_zeros() as usize) {
                return false;
            }
            blocks &= blocks - 1;
        }
        !changed(self.sprite_table() >> 8) || self.sprites_on(line) == old.sprites
    }

    /// Colour 0 of the older modes and the border: the colour register 7 chooses.
    fn update_backdrop(&mut self) {
        let color = usize::from(self.registers[7] & 0xF);
        let first = if self.system != System::Sg1000 && self.mode4() {
            16
        } else {
            usize::from(FIXED_COLORS)
        };
        // The backdrop itself cannot shine through: colour 0 is black.
        let rgb = if first + color == usize::from(BACKDROP) {
            0
        } else {
            self.palette[first + color]
        };
        self.palette[usize::from(BACKDROP)] = rgb;
        self.palette_changes += 1;
    }

    fn refresh_palette(&mut self) {
        for number in 0..32 {
            self.palette[number] = self.color(number);
        }
        let fixed = if self.system == System::Sg1000 {
            TMS_COLORS
        } else {
            SEGA_COLORS.map(sega_color)
        };
        self.palette[usize::from(FIXED_COLORS)..][..16].copy_from_slice(&fixed);
        self.update_backdrop();
    }

    fn color(&self, number: usize) -> u32 {
        let [r, g, b] = if self.system == System::GameGear {
            let [low, high] = [self.colors[number * 2], self.colors[number * 2 + 1]];
            [low & 0xF, low >> 4, high & 0xF].map(|c| c * 17)
        } else {
            return sega_color(self.colors[number]);
        };
        u32::from_be_bytes([0, r, g, b])
    }

    /// The lines of the picture that the console shows.
    pub fn visible_rows(&self) -> std::ops::Range<usize> {
        let height = self.height();
        if self.system == System::GameGear {
            let top = (height - 144) / 2;
            top..top + 144
        } else {
            0..height
        }
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(&mut self.vram[..]);
        StateItem::sync(self, codec);
        if codec.is_loading() {
            self.command &= 3;
            self.address &= 0x3FFF;
            self.line %= self.lines_per_frame();
            self.vram_changes += 1;
            self.block_changes.fill(self.vram_changes);
            self.rows.stale = true;
            self.refresh_palette();
        }
    }

    #[inline]
    fn vram_changed(&mut self, address: usize) {
        self.vram_changes += 1;
        self.block_changes[address >> 8 & 0x3F] = self.vram_changes;
        self.rows.stale |= address >> 8 == self.sprite_table() >> 8;
    }
}
