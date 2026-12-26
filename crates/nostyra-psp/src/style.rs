//! How the dots of a drawing get their colours: the registers, taken apart once per drawing.

use std::sync::Arc;

use crate::ge_state::{cmd, State};
use crate::texture::Texture;

/// Comparisons of the depth, alpha, stencil and colour tests.
pub mod compare {
    pub const NEVER: u8 = 0;
    pub const ALWAYS: u8 = 1;
}

#[derive(Clone, Copy, Debug)]
pub struct Test {
    pub how: u8,
    pub reference: u8,
    pub mask: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct Stencil {
    pub test: Test,
    /// If the test fails, if the depth test fails, and if both hold.
    pub changes: [u8; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct Blend {
    pub how: u8,
    pub source: u8,
    pub target: u8,
    pub fixed: [u32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct ColorTest {
    pub how: u8,
    pub reference: u32,
    pub mask: u32,
}

pub struct Look {
    pub texture: Arc<Texture>,
    pub clamps: [bool; 2],
    /// Between four texels, if the texture is made smaller, or larger.
    pub is_soft: [bool; 2],
    pub function: u8,
    pub has_alpha: bool,
    pub doubles: bool,
    pub color: u32,
    pub levels: LevelChoice,
}

/// How the level of a texture is chosen, for each dot. Levels are counted in sixteenths.
pub struct LevelChoice {
    /// 0 for the size of texels, 2 for the distance, and otherwise it is always the same.
    pub mode: u8,
    pub bias: i32,
    pub slope: f32,
    /// The last one.
    pub most: i32,
    /// Between two of them.
    pub mixes: bool,
    /// Whether anything depends on it at all.
    pub counts: bool,
}

impl LevelChoice {
    fn new(state: &State, texture: &Texture) -> Self {
        let filter = state.get(cmd::FILTER);
        let level = state.get(cmd::LEVEL);
        let most = if filter & 4 != 0 {
            texture.key.count as i32 - 1
        } else {
            0
        };
        Self {
            mode: level as u8 & 3,
            bias: i32::from((level >> 16) as i8),
            slope: state.float(cmd::LEVEL_SLOPE),
            most,
            mixes: filter & 2 != 0 && most > 0,
            counts: most > 0 || (filter ^ filter >> 8) & 1 != 0,
        }
    }
}

pub struct Style {
    /// Columns and rows from, and to but without the last.
    pub clip: [i32; 4],
    pub clears: bool,
    /// Bits of the colour that change.
    pub mask: u32,
    pub depth_test: u8,
    pub writes_depth: bool,
    /// Dots with a depth outside of this are not drawn, whatever the tests say.
    pub depth_range: Option<[u16; 2]>,
    pub look: Option<Look>,
    pub is_smooth: bool,
    pub has_shine: bool,
    pub fog: Option<u32>,
    pub alpha_test: Option<Test>,
    pub color_test: Option<ColorTest>,
    pub stencil: Option<Stencil>,
    pub blend: Option<Blend>,
    pub logic: Option<u8>,
    pub dither: Option<[[i16; 4]; 4]>,
    /// Of the target.
    pub format: u32,
}

fn test(bits: u32) -> Test {
    Test {
        how: bits as u8 & 7,
        reference: (bits >> 8) as u8,
        mask: (bits >> 16) as u8,
    }
}

/// Columns and rows that a drawing may touch. Rows are never wider than the picture.
pub fn clip(state: &State) -> [i32; 4] {
    let corner = |command| {
        let bits = state.get(command);
        [(bits & 1023) as i32, (bits >> 10 & 1023) as i32]
    };
    let ([x, y], [right, below]) = (corner(cmd::CLIP_FROM), corner(cmd::CLIP_TO));
    let (from, to) = (corner(cmd::REGION_FROM), corner(cmd::REGION_TO));
    [
        x.max(from[0]),
        y.max(from[1]),
        (right.min(to[0]) + 1).min((state.get(cmd::FRAME_STRIDE) as i32 & 0x7FC).max(8)),
        below.min(to[1]) + 1,
    ]
}

impl Style {
    pub fn new(state: &State, texture: Option<Arc<Texture>>) -> Self {
        let clears = state.clears();
        let clear = state.get(cmd::CLEAR);
        let mut protected = state.get(cmd::MASK) | (state.get(cmd::ALPHA_MASK) & 0xFF) << 24;
        if clears {
            protected = 0;
            if clear & 0x100 == 0 {
                protected |= 0x00FF_FFFF;
            }
            if clear & 0x200 == 0 {
                protected |= 0xFF00_0000;
            }
        }
        let on = |command| !clears && state.is_on(command);
        let depth_on = on(cmd::TESTS_DEPTH);
        let stencil = on(cmd::TESTS_STENCIL).then(|| {
            let bits = state.get(cmd::STENCIL_CHANGE);
            Stencil {
                test: test(state.get(cmd::STENCIL_TEST)),
                changes: [0, 8, 16].map(|at| (bits >> at & 7) as u8),
            }
        });
        if !clears && stencil.is_none() {
            // Nothing else changes the stencil, which is the alpha of the picture.
            protected |= 0xFF00_0000;
        }
        let format = state.get(cmd::FRAME_FORMAT) & 3;
        let function = state.get(cmd::FUNCTION);
        let wrap = state.get(cmd::WRAP);
        let filter = state.get(cmd::FILTER);
        Self {
            clip: clip(state),
            clears,
            mask: !protected,
            depth_test: if depth_on {
                state.get(cmd::DEPTH_TEST) as u8 & 7
            } else {
                compare::ALWAYS
            },
            writes_depth: if clears {
                clear & 0x400 != 0
            } else {
                depth_on && !state.is_on(cmd::KEEPS_DEPTH)
            },
            depth_range: Some([0, 1].map(|i| state.get(cmd::DEPTH_RANGE + i) as u16))
                .filter(|range| *range != [0, u16::MAX] && !state.is_flat()),
            look: texture.map(|texture| Look {
                levels: LevelChoice::new(state, &texture),
                texture,
                clamps: [wrap & 1 != 0, wrap >> 8 & 1 != 0],
                is_soft: [filter & 1 != 0, filter >> 8 & 1 != 0],
                function: function as u8 & 7,
                has_alpha: function >> 8 & 1 != 0,
                doubles: function >> 16 & 1 != 0,
                color: state.get(cmd::TEXTURE_COLOR),
            }),
            is_smooth: state.is_on(cmd::IS_SMOOTH) && !clears,
            has_shine: on(cmd::HAS_LIGHT) && state.is_on(cmd::SPECULAR_APART) && !state.is_flat(),
            fog: (on(cmd::HAS_FOG) && !state.is_flat()).then(|| state.get(cmd::FOG_COLOR)),
            alpha_test: on(cmd::TESTS_ALPHA)
                .then(|| test(state.get(cmd::ALPHA_TEST)))
                .filter(|test| test.how != compare::ALWAYS),
            color_test: on(cmd::TESTS_COLOR)
                .then(|| ColorTest {
                    how: state.get(cmd::COLOR_TEST) as u8 & 3,
                    reference: state.get(cmd::COLOR_REFERENCE),
                    mask: state.get(cmd::COLOR_MASK),
                })
                .filter(|test| test.how != compare::ALWAYS),
            stencil,
            blend: on(cmd::BLENDS).then(|| {
                let bits = state.get(cmd::BLEND);
                Blend {
                    source: bits as u8 & 15,
                    target: (bits >> 4) as u8 & 15,
                    how: (bits >> 8) as u8 & 7,
                    fixed: [state.get(cmd::SOURCE_FACTOR), state.get(cmd::TARGET_FACTOR)],
                }
            }),
            logic: on(cmd::HAS_LOGIC).then(|| state.get(cmd::LOGIC) as u8 & 15),
            dither: (state.is_on(cmd::DITHERS) && format != 3).then(|| {
                std::array::from_fn(|row| {
                    let bits = state.get(cmd::DITHER + row);
                    std::array::from_fn(|column| {
                        // Four bits with a sign.
                        ((bits >> (4 * column)) as i16) << 12 >> 12
                    })
                })
            }),
            format,
        }
    }

    pub fn needs_depth(&self) -> bool {
        self.writes_depth || self.depth_test != compare::ALWAYS
    }
}
