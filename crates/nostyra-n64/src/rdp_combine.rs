//! The colour combiner: (a - b) * c + d, once or twice per pixel.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::rdp_pixel::{each, Wide, BLOCKS};
use crate::save_state::fields;

/// Where an input comes from. Numbers in commands mean different things for each input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Combined,
    CombinedAlpha,
    Texture0,
    Texture0Alpha,
    Texture1,
    Texture1Alpha,
    Shade,
    ShadeAlpha,
    Noise,
    /// How far the size of the texture is on the way to the next one.
    LodFraction,
    /// One of the constants, for each of the four channels.
    Constant(u8),
    /// The same constant for all colours.
    ConstantAlpha(u8),
}

const ZERO: u8 = 0;
const ONE: u8 = 1;
const PRIMITIVE: u8 = 2;
const ENVIRONMENT: u8 = 3;
const CENTER: u8 = 4;
const SCALE: u8 = 5;
const K4: u8 = 6;
const K5: u8 = 7;
const PRIMITIVE_LOD: u8 = 8;
const CONSTANTS: usize = 9;

/// a, b, c and d.
pub type Inputs = [Source; 4];

#[derive(Clone, Copy)]
pub struct Combiner {
    pub raw: u64,
    pub colour: [Inputs; 2],
    pub alpha: [Inputs; 2],
    /// With one cycle and with two.
    pub needs: [Needs; 2],
}

/// Which of the inputs that take work have to be there.
#[derive(Clone, Copy, Default)]
pub struct Needs {
    pub textures: [bool; 2],
    pub noise: bool,
    pub lod_fraction: bool,
}

fn usual(code: u64) -> Option<Source> {
    Some(match code {
        0 => Source::Combined,
        1 => Source::Texture0,
        2 => Source::Texture1,
        3 => Source::Constant(PRIMITIVE),
        4 => Source::Shade,
        5 => Source::Constant(ENVIRONMENT),
        _ => return None,
    })
}

fn colour_inputs(a: u64, b: u64, c: u64, d: u64) -> Inputs {
    let zero = Source::Constant(ZERO);
    [
        usual(a).unwrap_or(match a {
            6 => Source::Constant(ONE),
            7 => Source::Noise,
            _ => zero,
        }),
        usual(b).unwrap_or(match b {
            6 => Source::Constant(CENTER),
            7 => Source::Constant(K4),
            _ => zero,
        }),
        usual(c).unwrap_or(match c {
            6 => Source::Constant(SCALE),
            7 => Source::CombinedAlpha,
            8 => Source::Texture0Alpha,
            9 => Source::Texture1Alpha,
            10 => Source::ConstantAlpha(PRIMITIVE),
            11 => Source::ShadeAlpha,
            12 => Source::ConstantAlpha(ENVIRONMENT),
            13 => Source::LodFraction,
            14 => Source::Constant(PRIMITIVE_LOD),
            15 => Source::Constant(K5),
            _ => zero,
        }),
        usual(d).unwrap_or(match d {
            6 => Source::Constant(ONE),
            _ => zero,
        }),
    ]
}

fn alpha_inputs(a: u64, b: u64, c: u64, d: u64) -> Inputs {
    let zero = Source::Constant(ZERO);
    let other = |code| {
        usual(code).unwrap_or(match code {
            6 => Source::Constant(ONE),
            _ => zero,
        })
    };
    let factor = match c {
        0 => Source::LodFraction,
        7 => zero,
        6 => Source::Constant(PRIMITIVE_LOD),
        _ => other(c),
    };
    [other(a), other(b), factor, other(d)]
}

impl Combiner {
    pub fn new(raw: u64) -> Self {
        let bits = |low: u32, count: u32| raw >> low & ((1 << count) - 1);
        let mut combiner = Self {
            raw,
            colour: [
                colour_inputs(bits(52, 4), bits(28, 4), bits(47, 5), bits(15, 3)),
                colour_inputs(bits(37, 4), bits(24, 4), bits(32, 5), bits(6, 3)),
            ],
            alpha: [
                alpha_inputs(bits(44, 3), bits(12, 3), bits(41, 3), bits(9, 3)),
                alpha_inputs(bits(21, 3), bits(3, 3), bits(18, 3), bits(0, 3)),
            ],
            needs: Default::default(),
        };
        let first = |step| combiner.uses(step, Source::Texture0, Source::Texture0Alpha);
        let second = |step| combiner.uses(step, Source::Texture1, Source::Texture1Alpha);
        let both = |source| [0, 1].map(|step| combiner.uses(step, source, source));
        let (noise, fraction) = (both(Source::Noise), both(Source::LodFraction));
        combiner.needs = [
            Needs {
                textures: [first(1), second(1)],
                noise: noise[1],
                lod_fraction: fraction[1],
            },
            // The two textures change places after the first step.
            Needs {
                textures: [first(0) || second(1), second(0) || first(1)],
                noise: noise[0] || noise[1],
                lod_fraction: fraction[0] || fraction[1],
            },
        ];
        combiner
    }

    fn uses(&self, step: usize, one: Source, other: Source) -> bool {
        self.colour[step]
            .iter()
            .chain(&self.alpha[step])
            .any(|source| *source == one || *source == other)
    }
}

/// The settings that are the same for all pixels, ready to be used like the others.
pub struct Constants {
    lanes: Box<[[Wide; 4]; CONSTANTS]>,
    pub fog: [i32; 4],
    pub blend: [i32; 4],
    /// How far from its center a colour is still a part of the key, for red, green and blue.
    pub key_width: [i32; 3],
    /// K0 to K3 of the conversion from YUV.
    pub convert: [i32; 4],
}

fn channels(colour: u32) -> [i32; 4] {
    colour.to_be_bytes().map(i32::from)
}

impl Constants {
    pub fn new() -> Self {
        let mut constants = Self {
            lanes: Box::new([[[[0; 8]; BLOCKS]; 4]; CONSTANTS]),
            fog: [0; 4],
            blend: [0; 4],
            key_width: [0; 3],
            convert: [0; 4],
        };
        constants.set(ONE, [256; 4]);
        constants
    }

    fn set(&mut self, which: u8, values: [i32; 4]) {
        for (lanes, value) in self.lanes[usize::from(which)].iter_mut().zip(values) {
            *lanes = [[value; 8]; BLOCKS];
        }
    }

    pub fn set_key(&mut self, channel: usize, width: u32, center: u32, scale: u32) {
        self.key_width[channel] = (width & 0xFFF) as i32;
        self.lanes[usize::from(CENTER)][channel] = [[(center & 0xFF) as i32; 8]; BLOCKS];
        self.lanes[usize::from(SCALE)][channel] = [[(scale & 0xFF) as i32; 8]; BLOCKS];
    }

    pub fn set_convert(&mut self, word: u64) {
        let signed = |at: u32| (((word >> at) as u32) << 23) as i32 >> 23;
        self.convert = [signed(45), signed(36), signed(27), signed(18)];
        self.set(K4, [signed(9); 4]);
        self.set(K5, [signed(0); 4]);
    }

    pub fn set_fog(&mut self, colour: u32) {
        self.fog = channels(colour);
    }

    pub fn set_blend(&mut self, colour: u32) {
        self.blend = channels(colour);
    }

    pub fn set_primitive(&mut self, colour: u32, lod: u32) {
        self.set(PRIMITIVE, channels(colour));
        self.set(PRIMITIVE_LOD, [lod as i32; 4]);
    }

    pub fn set_environment(&mut self, colour: u32) {
        self.set(ENVIRONMENT, channels(colour));
    }
}

impl StateItem for Constants {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for which in 0..CONSTANTS {
            let mut values: [i32; 4] =
                std::array::from_fn(|channel| self.lanes[which][channel][0][0]);
            codec.field("constant", &mut values);
            if codec.is_loading() {
                self.set(which as u8, values.map(|value| value.clamp(-256, 256)));
            }
        }
        fields!(codec, self, fog, blend, key_width, convert);
        if codec.is_loading() {
            for value in self.fog.iter_mut().chain(&mut self.blend) {
                *value &= 0xFF;
            }
            for factor in &mut self.convert {
                *factor = (*factor).clamp(-256, 255);
            }
            for width in &mut self.key_width {
                *width &= 0xFFF;
            }
        }
    }
}

/// What the combiner can choose from. All values are 0 to 255, or 256 for one.
pub struct Sources<'a> {
    pub constants: &'a Constants,
    pub textures: [&'a [Wide; 4]; 2],
    pub shade: &'a [Wide; 4],
    pub noise: &'a Wide,
    pub lod_fraction: &'a Wide,
}

impl Sources<'_> {
    fn get<'a>(&'a self, source: Source, channel: usize, combined: &'a [Wide; 4]) -> &'a Wide {
        match source {
            Source::Combined => &combined[channel],
            Source::CombinedAlpha => &combined[3],
            Source::Texture0 => &self.textures[0][channel],
            Source::Texture0Alpha => &self.textures[0][3],
            Source::Texture1 => &self.textures[1][channel],
            Source::Texture1Alpha => &self.textures[1][3],
            Source::Shade => &self.shade[channel],
            Source::ShadeAlpha => &self.shade[3],
            Source::Noise => self.noise,
            Source::LodFraction => self.lod_fraction,
            Source::Constant(which) => &self.constants.lanes[usize::from(which)][channel],
            Source::ConstantAlpha(which) => &self.constants.lanes[usize::from(which)][3],
        }
    }

    /// One step for all channels. Results have nine bits, from -128 to 383.
    #[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
    pub fn combine(
        &self,
        combiner: &Combiner,
        step: usize,
        blocks: usize,
        combined: &[Wide; 4],
        out: &mut [Wide; 4],
    ) {
        for (channel, out) in out.iter_mut().enumerate() {
            let inputs = if channel == 3 {
                combiner.alpha[step]
            } else {
                combiner.colour[step]
            };
            let [a, b, c, d] = inputs.map(|source| self.get(source, channel, combined));
            let factor_is_combined = matches!(inputs[2], Source::Combined | Source::CombinedAlpha);
            for block in 0..blocks {
                let (a, b, d) = (&a[block], &b[block], &d[block]);
                let mut c = c[block];
                if factor_is_combined {
                    // This input alone reads the ninth bit as the sign.
                    c = each(|i| ((c[i] + 0x100) & 0x1FF) - 0x100);
                }
                out[block] = each(|i| {
                    let sum = (a[i] - b[i]) * c[i] + (d[i] << 8) + 0x80;
                    (((sum >> 8) + 0x80) & 0x1FF) - 0x80
                });
            }
        }
    }
    /// Chroma key, in place of what the last step gave: alpha says how close to the center of
    /// the key all three colours are, and the colour is the one that was compared.
    pub fn key(
        &self,
        combiner: &Combiner,
        blocks: usize,
        combined: &[Wide; 4],
        out: &mut [Wide; 4],
    ) {
        let [colours @ .., alpha] = out;
        alpha[..blocks].fill([255; 8]);
        for (channel, out) in colours.iter_mut().enumerate() {
            let inputs = combiner.colour[1];
            let [a, b, c, d] = inputs.map(|source| self.get(source, channel, combined));
            let width = self.constants.key_width[channel] << 4;
            for block in 0..blocks {
                let (a, b, c, d) = (&a[block], &b[block], &c[block], &d[block]);
                alpha[block] = each(|i| {
                    let factor = ((c[i] + 0x100) & 0x1FF) - 0x100;
                    let sum = (a[i] - b[i]) * factor + (d[i] << 8) + 0x80;
                    // The sum has 17 bits.
                    let sum = sum << 15 >> 15;
                    alpha[block][i].min((width - sum.abs()).clamp(0, 255))
                });
                out[block] = *a;
            }
        }
    }
}
