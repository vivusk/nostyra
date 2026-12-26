//! The part of the RDP that draws: its settings, and what each command does to them and to
//! the picture in RAM.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::memory::Ram;
use crate::rdp_combine::{Combiner, Constants};
use crate::rdp_modes::Modes;
use crate::rdp_outline::time_of_other;
use crate::rdp_pixel::Batch;
use crate::rdp_texture::{Textures, Tile};
use crate::save_state::fields;

/// A picture in RAM: where, how wide and with how many bits per pixel (as 4 << size).
#[derive(Clone, Copy, Default)]
pub struct Image {
    pub address: u32,
    pub width: u32,
    pub size: u32,
}

impl Image {
    pub fn from_command(word: u64) -> Self {
        Self {
            address: word as u32 & 0x00FF_FFFF,
            width: (word >> 32 & 0x3FF) as u32 + 1,
            size: (word >> 51 & 3) as u32,
        }
    }

    /// Only what a command can set, also in a damaged state. The same goes for the others.
    fn mend(&mut self) {
        self.address &= 0x00FF_FFFF;
        self.width = self.width.min(1024);
        self.size &= 3;
    }
}

/// Borders in quarters of a pixel.
#[derive(Clone, Copy, Default)]
pub struct Scissor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub interlaced: bool,
    pub odd: bool,
}

impl Scissor {
    pub fn from_command(word: u64) -> Self {
        let (high, low) = ((word >> 32) as u32, word as u32);
        Self {
            left: (high >> 12 & 0xFFF) as i32,
            top: (high & 0xFFF) as i32,
            right: (low >> 12 & 0xFFF) as i32,
            bottom: (low & 0xFFF) as i32,
            interlaced: low >> 25 & 1 != 0,
            odd: low >> 24 & 1 != 0,
        }
    }

    fn mend(&mut self) {
        for side in [
            &mut self.left,
            &mut self.top,
            &mut self.right,
            &mut self.bottom,
        ] {
            *side &= 0xFFF;
        }
    }

    /// Whether a line may be drawn: only every other one if the picture is interlaced.
    pub fn shows(&self, y: i32) -> bool {
        !self.interlaced || (y & 1 != 0) == self.odd
    }
}

pub struct Pipeline {
    /// Work since the last look, in cycles of the RCP.
    pub work: u64,

    pub image: Image,
    pub depth_address: u32,
    pub texture_image: Image,
    pub scissor: Scissor,
    pub fill_colour: u32,
    pub depth: i32,
    pub depth_slope: u32,
    /// The finest step from pixel to pixel that counts for the size of a texture.
    pub lowest_lod: u32,
    pub modes: Modes,
    pub combiner: Combiner,
    pub constants: Constants,
    pub textures: Textures,
    pub noise: u32,
    /// Pixels and shapes drawn since the last look, for measurements.
    pub drawn: (u64, u64),
    pub(crate) batch: Box<Batch>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            work: 0,
            image: Image::default(),
            depth_address: 0,
            texture_image: Image::default(),
            scissor: Scissor::default(),
            fill_colour: 0,
            depth: 0,
            depth_slope: 1,
            lowest_lod: 0,
            modes: Modes::new(0),
            combiner: Combiner::new(0),
            constants: Constants::new(),
            textures: Textures::new(),
            noise: 1,
            drawn: (0, 0),
            batch: Box::new(Batch::new()),
        }
    }

    /// Carries a whole command out. Says whether it was the last one of a list.
    pub fn command(&mut self, words: &[u64], ram: &mut Ram) -> bool {
        let word = words[0];
        let low = word as u32;
        let high = (word >> 32) as u32;
        let code = high >> 24 & 0x3F;
        self.work += 1 + time_of_other(code);
        match code {
            0x08..=0x0F => self.triangle(code, words, ram),
            0x24 | 0x25 => self.texture_rectangle(word, words[1], code == 0x25, ram),
            0x29 => return true,
            0x2A => {
                self.constants.set_key(1, high >> 12, low >> 24, low >> 16);
                self.constants.set_key(2, high, low >> 8, low);
            }
            0x2B => self.constants.set_key(0, low >> 16, low >> 8, low),
            0x2C => self.constants.set_convert(word),
            0x2D => self.scissor = Scissor::from_command(word),
            0x2E => {
                self.depth = ((low >> 16 & 0x7FFF) << 3) as i32;
                self.depth_slope = low & 0xFFFF;
            }
            0x2F => {
                self.modes = Modes::new(word);
                self.textures
                    .set_palettes(word >> 47 & 1 != 0, word >> 46 & 1 != 0);
            }
            0x30 => {
                self.work += self.textures.load_palette(word, &self.texture_image, ram);
            }
            0x32 => self.textures.set_size(word),
            0x33 => {
                self.work += self.textures.load_block(word, &self.texture_image, ram);
            }
            0x34 => {
                self.work += self.textures.load_tile(word, &self.texture_image, ram);
            }
            0x35 => self
                .textures
                .set_tile((low >> 24 & 7) as usize, Tile::from_command(word)),
            0x36 => self.fill_rectangle(word, ram),
            0x37 => self.fill_colour = low,
            0x38 => self.constants.set_fog(low),
            0x39 => self.constants.set_blend(low),
            0x3A => {
                self.constants.set_primitive(low, high & 0xFF);
                self.lowest_lod = high >> 8 & 31;
            }
            0x3B => self.constants.set_environment(low),
            0x3C => self.combiner = Combiner::new(word),
            0x3D => self.texture_image = Image::from_command(word),
            0x3E => self.depth_address = low & 0x00FF_FFFF,
            0x3F => self.image = Image::from_command(word),
            _ => {}
        }
        false
    }
}

nostyra_core_kit::state_fields!(Image: address, width, size);
nostyra_core_kit::state_fields!(Scissor: left, top, right, bottom, interlaced, odd);

impl StateItem for Pipeline {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        fields!(
            codec,
            self,
            image,
            depth_address,
            texture_image,
            scissor,
            fill_colour
        );
        fields!(codec, self, depth, depth_slope, lowest_lod);
        fields!(codec, self, constants, textures, noise);
        let (mut modes, mut combiner) = (self.modes.raw, self.combiner.raw);
        codec.field("modes", &mut modes);
        codec.field("combiner", &mut combiner);
        if codec.is_loading() {
            self.modes = Modes::new(modes);
            self.combiner = Combiner::new(combiner);
            self.image.mend();
            self.texture_image.mend();
            self.scissor.mend();
            self.depth_address &= 0x00FF_FFFF;
            self.depth &= 0x3_FFF8;
            self.depth_slope &= 0xFFFF;
            self.lowest_lod &= 31;
        }
    }
}

/// Words of a command, by its first one.
pub fn length(word: u64) -> usize {
    match word >> 56 & 0x3F {
        code @ 0x08..=0x0F => {
            let has = |bit: u64| usize::from(code >> bit & 1 != 0);
            4 + 8 * has(2) + 8 * has(1) + 2 * has(0)
        }
        0x24 | 0x25 => 2,
        _ => 1,
    }
}
