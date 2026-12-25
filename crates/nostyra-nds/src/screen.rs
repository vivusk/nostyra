//! The two 2D units: their registers, and what they draw line by line.

use nostyra_core_kit::state_fields;

use crate::memory::{Memory, PALETTES};
use crate::screen_layers::Layers;
use crate::video::WIDTH;
use crate::vram::Vram;

/// Offsets of registers.
pub const DISPCNT: usize = 0x00;
const BGCNT: usize = 0x08;
const SCROLL: usize = 0x10;
const MATRICES: usize = 0x20;
const WINDOW_X: usize = 0x40;
const WINDOW_Y: usize = 0x44;
const WINDOW_LAYERS: usize = 0x48;
const MOSAIC: usize = 0x4C;
const BLEND: usize = 0x50;
const BRIGHTNESS: usize = 0x54;
pub const CAPTURE: usize = 0x64;
const MASTER_BRIGHTNESS: usize = 0x6C;
const REGISTERS: usize = 0x70 / 4;

/// How a program switched on a display.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shows {
    /// Nothing, which is white whatever the brightness.
    Off,
    /// Switched off for a moment.
    Blank,
    Layers,
    /// One of the first four banks of video memory.
    Bank(usize),
    MainMemory,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Screen {
    registers: [u32; REGISTERS],
    /// Where the rotated backgrounds 2 and 3 are read in this line: x and y.
    origins: [[i32; 2]; 2],
}

state_fields!(Screen: registers, origins);

fn signed(value: u32, bits: u32) -> i32 {
    (value << (32 - bits)) as i32 >> (32 - bits)
}

impl Screen {
    fn half(&self, offset: usize) -> u32 {
        self.registers[(offset / 4) % REGISTERS] >> (8 * (offset & 2)) & 0xFFFF
    }

    pub fn register(&self, offset: usize) -> u32 {
        self.registers[(offset / 4) % REGISTERS]
    }

    /// Most registers can only be written.
    pub fn read(&self, offset: usize) -> u32 {
        match offset {
            DISPCNT | 0x08 | 0x0C | WINDOW_LAYERS | BLEND | CAPTURE | MASTER_BRIGHTNESS => {
                self.register(offset)
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, offset: usize, value: u32, mask: u32) {
        let register = &mut self.registers[(offset / 4) % REGISTERS];
        *register = *register & !mask | value & mask;
        if let 0x28 | 0x2C | 0x38 | 0x3C = offset {
            let background = offset >> 4 & 1;
            self.origins[background][offset >> 2 & 1] = signed(*register, 28);
        }
    }

    pub fn capture_ends(&mut self) {
        self.registers[CAPTURE / 4] &= !(1 << 31);
    }

    /// Background 0 is the 3D picture, which only the first unit can show.
    pub fn has_solid(&self) -> bool {
        self.control() >> 3 & 1 != 0 || self.control() & 7 == 6
    }

    /// The first line begins.
    pub fn begin_frame(&mut self) {
        for background in 0..2 {
            for axis in 0..2 {
                let offset = 0x28 + 0x10 * background + 4 * axis;
                self.origins[background][axis] = signed(self.register(offset), 28);
            }
        }
    }

    pub fn end_line(&mut self) {
        for background in 0..2 {
            let [_, dx, _, dy] = self.matrix(background);
            let [x, y] = &mut self.origins[background];
            *x = signed(x.wrapping_add(dx) as u32, 28);
            *y = signed(y.wrapping_add(dy) as u32, 28);
        }
    }

    pub fn control(&self) -> u32 {
        self.register(DISPCNT)
    }

    pub fn shows(&self, unit: usize) -> Shows {
        let control = self.control();
        // The second unit has one bit for it.
        match control >> 16 & if unit == 0 { 3 } else { 1 } {
            0 => Shows::Off,
            1 if control & 0x80 == 0 => Shows::Layers,
            1 => Shows::Blank,
            2 => Shows::Bank((control >> 18 & 3) as usize),
            _ => Shows::MainMemory,
        }
    }

    pub fn background(&self, index: usize) -> u32 {
        self.half(BGCNT + 2 * index)
    }

    /// Scroll values of a background: x and y.
    pub fn scroll(&self, index: usize) -> [u32; 2] {
        [0, 2].map(|axis| self.half(SCROLL + 4 * index + axis) & 0x1FF)
    }

    /// Steps along a line (first and third) and from line to line, for background 2 or 3.
    pub fn matrix(&self, background: usize) -> [i32; 4] {
        std::array::from_fn(|i| signed(self.half(MATRICES + 0x10 * background + 2 * i), 16))
    }

    pub fn origin(&self, background: usize) -> [i32; 2] {
        self.origins[background]
    }

    /// First and last edge of a window, x or y.
    pub fn window(&self, index: usize, vertical: bool) -> [u32; 2] {
        let edges = self.half(if vertical { WINDOW_Y } else { WINDOW_X } + 2 * index);
        [edges >> 8, edges & 0xFF]
    }

    /// What is visible in both windows, outside, and in the window of sprites, 8 bits each.
    pub fn window_layers(&self) -> [u32; 4] {
        self.register(WINDOW_LAYERS)
            .to_le_bytes()
            .map(|layers| u32::from(layers & 0x3F))
    }

    /// Width and height of the blocks, for backgrounds and for sprites.
    pub fn mosaic(&self, sprites: bool) -> [usize; 2] {
        let sizes = self.register(MOSAIC) >> if sprites { 8 } else { 0 };
        [sizes & 15, sizes >> 4 & 15].map(|size| size as usize + 1)
    }

    pub fn blend(&self) -> u32 {
        self.half(BLEND)
    }

    /// Shares of the upper and lower layer, in 16ths.
    pub fn shares(&self) -> [u32; 2] {
        let shares = self.half(BLEND + 2);
        [shares & 31, shares >> 8 & 31].map(|share| share.min(16))
    }

    pub fn brightness(&self) -> u32 {
        (self.half(BRIGHTNESS) & 31).min(16)
    }

    /// For the finished picture: how (1 lighter, 2 darker) and by how many 16ths.
    pub fn master_brightness(&self) -> (u32, u32) {
        let value = self.register(MASTER_BRIGHTNESS);
        (value >> 14 & 3, (value & 31).min(16))
    }
}

/// What a unit sees of the machine.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub unit: usize,
    pub memory: &'a Memory,
    pub vram: &'a Vram,
    /// The 3D picture's line.
    pub solid: &'a [u32; WIDTH],
}

impl View<'_> {
    /// The place of an address in the memory for backgrounds.
    #[inline(always)]
    pub fn background(&self, address: u32) -> usize {
        let blocks = &self.vram.views.background[self.unit & 1];
        (blocks[(address >> 14 & 31) as usize] | address & 0x3FFF) as usize
    }

    #[inline(always)]
    pub fn sprite(&self, address: u32) -> usize {
        let blocks = &self.vram.views.sprites[self.unit & 1];
        (blocks[(address >> 14 & 15) as usize] | address & 0x3FFF) as usize
    }

    /// The usual palette for backgrounds or sprites.
    pub fn palette(&self, sprites: bool) -> usize {
        PALETTES + 0x400 * self.unit + 0x200 * usize::from(sprites)
    }

    /// One of the four large sets of palettes for backgrounds.
    pub fn large_palettes(&self, slot: usize) -> usize {
        let block = self.vram.views.background_palettes[self.unit & 1][slot >> 1 & 1];
        block as usize + 0x2000 * (slot & 1)
    }

    pub fn large_sprite_palettes(&self) -> usize {
        self.vram.views.sprite_palettes[self.unit & 1] as usize
    }

    /// `N` colours.
    #[inline(always)]
    pub fn colors<const N: usize>(&self, place: usize) -> &[[u8; 2]; N] {
        const EMPTY: &[[u8; 2]; 256] = &[[0; 2]; 256];
        let colors = self.memory.bytes.as_chunks::<2>().0;
        let found = colors.get(place / 2..).and_then(|rest| rest.first_chunk());
        found.unwrap_or_else(|| EMPTY.first_chunk().unwrap_or(&[[0; 2]; N]))
    }
}

/// Draws a line of the layers of a unit: 6 bits per colour from bits 0, 8 and 16 on.
pub fn draw_line(screen: &Screen, view: &View<'_>, line: usize, layers: &mut Layers) {
    layers.begin(screen, view, line);
    let control = screen.control();
    let mode = control & 7;
    for priority in (0..4).rev() {
        for index in (0..4).rev() {
            if control >> (8 + index) & 1 == 0 || screen.background(index) & 3 != priority {
                continue;
            }
            if index == 0 && layers.has_solid {
                layers.add_solid(view.solid, screen.scroll(0)[0] as usize);
            } else {
                layers.add_background(screen, view, index, mode, line);
            }
        }
        if control >> 12 & 1 != 0 {
            layers.add_sprites(priority);
        }
    }
    layers.finish(screen);
}
