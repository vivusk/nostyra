//! The programs for the graphics card.

use super::scene::{Look, Pass, Shape};

const MEMORY: &str = include_str!("wgsl/memory.wgsl");

/// What a drawing program is made for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Kind {
    pub frame_16: bool,
    pub frame_24: bool,
    pub depth_16: bool,
    pub depth_24: bool,
    /// The texture is read from a copy, as the shape itself writes there.
    pub own: bool,
    /// What the shapes may need, bits of `need`.
    pub needs: u32,
    /// The format of all textures, if they have the same.
    pub texture: Option<u32>,
}

/// What shapes may need of the drawing program. A program without the rest does the same
/// in less time.
mod need {
    pub const NAMES: [&str; 12] = [
        "TRIANGLES",
        "SPRITES",
        "THIN",
        "TEXTURE",
        "SMOOTH",
        "DISTANCE",
        "REGIONS",
        "SHADED",
        "FOG",
        "BLEND",
        "ALPHA_TEST",
        "FRAME_TEST",
    ];
    pub const TRIANGLES: u32 = 1;
    pub const SPRITES: u32 = 1 << 1;
    /// Lines and points.
    pub const THIN: u32 = 1 << 2;
    pub const TEXTURE: u32 = 1 << 3;
    pub const SMOOTH: u32 = 1 << 4;
    /// How far away a texel is decides something.
    pub const DISTANCE: u32 = 1 << 5;
    /// Textures that are cut to a part or repeat one.
    pub const REGIONS: u32 = 1 << 6;
    pub const SHADED: u32 = 1 << 7;
    pub const FOG: u32 = 1 << 8;
    pub const BLEND: u32 = 1 << 9;
    pub const ALPHA_TEST: u32 = 1 << 10;
    pub const FRAME_TEST: u32 = 1 << 11;
    pub const ALL: u32 = (1 << NAMES.len()) - 1;
}

/// The needs of one look.
fn needs(look: &Look) -> u32 {
    let mut needs = 0;
    let mut add = |on: bool, need: u32| needs |= if on { need } else { 0 };
    add(look.flags & 1 << 3 != 0, need::SHADED);
    add(look.flags & 1 << 5 != 0, need::FOG);
    add(look.flags & 1 << 6 != 0, need::BLEND);
    add(look.test & 1 != 0, need::ALPHA_TEST);
    add(look.test >> 14 & 1 != 0, need::FRAME_TEST);
    if look.flags & 1 << 4 != 0 {
        let (near, shrinks) = (look.filter >> 5 & 1 != 0, look.filter >> 6 & 7);
        let far = shrinks == 1 || shrinks >= 4;
        let levels = shrinks >= 2 && look.filter >> 2 & 7 > 0;
        add(true, need::TEXTURE);
        add(near || far, need::SMOOTH);
        add(near != far || levels, need::DISTANCE);
        add(look.clamp[0] & 0b1010 != 0, need::REGIONS);
    }
    needs
}

impl Kind {
    pub fn of(format: u32, depth_format: u32, own: bool) -> Self {
        let is_16 = |format: u32| matches!(format & 15, 2 | 10);
        Self {
            frame_16: is_16(format),
            frame_24: format & 15 == 1,
            depth_16: is_16(depth_format),
            depth_24: depth_format & 15 == 1,
            own,
            needs: need::ALL,
            texture: None,
        }
    }

    /// The kind that can do everything with the same buffers.
    pub fn for_everything(self) -> Self {
        Self {
            needs: need::ALL,
            texture: None,
            ..self
        }
    }

    /// The same without what the shapes of a pass do not need.
    pub fn only_for(self, pass: &Pass, looks: &[Look]) -> Self {
        let mut all = Self { needs: 0, ..self };
        let mut formats = pass.runs.iter().filter_map(|run| {
            let look = looks.get(run.look as usize)?;
            all.needs |= needs(look)
                | match run.shape {
                    Shape::Triangle => need::TRIANGLES,
                    Shape::Sprite => need::SPRITES,
                    Shape::Line | Shape::Point => need::THIN,
                };
            (look.flags & 1 << 4 != 0).then_some(look.format)
        });
        let first = formats.next();
        // Goes through all of them, as the needs are put together on the way.
        let same = formats.fold(true, |same, format| same & (Some(format) == first));
        all.texture = first.filter(|_| same);
        all
    }
}

/// Pixels of 16 bits share their words: writing them takes operations that cannot be
/// interrupted, and then the whole memory has to be of that kind.
pub fn draw(kind: Kind) -> String {
    let shared = kind.frame_16 || kind.depth_16;
    let functions = if shared {
        "fn LOAD(at: u32) -> u32 { return atomicLoad(&memory[at]); }
fn STORE(at: u32, value: u32) { atomicStore(&memory[at], value); }
fn STORE_PART(at: u32, mask: u32, value: u32) {
    atomicAnd(&memory[at], ~mask);
    atomicOr(&memory[at], value);
}
"
    } else {
        "fn LOAD(at: u32) -> u32 { return memory[at]; }
fn STORE(at: u32, value: u32) { memory[at] = value; }
fn STORE_PART(at: u32, mask: u32, value: u32) { memory[at] = (memory[at] & ~mask) | value; }
"
    };
    let texels = if kind.own {
        "fn LOAD_TEXEL(at: u32) -> u32 { return copied[at]; }\n"
    } else {
        "fn LOAD_TEXEL(at: u32) -> u32 { return LOAD(at); }\n"
    };
    let body = include_str!("wgsl/draw.wgsl")
        .replace("MEMORY_WORD", if shared { "atomic<u32>" } else { "u32" })
        .replace("IS_FRAME_16", &kind.frame_16.to_string())
        .replace("IS_FRAME_24", &kind.frame_24.to_string())
        .replace("IS_DEPTH_16", &kind.depth_16.to_string())
        .replace("IS_DEPTH_24", &kind.depth_24.to_string())
        .replace(
            "TEXTURE_FORMAT",
            &kind
                .texture
                .map_or("(*look).format".into(), |format| format!("{format}u")),
        );
    let body = need::NAMES
        .iter()
        .enumerate()
        .fold(body, |body, (bit, name)| {
            body.replace(
                &format!("NEEDS_{name};"),
                &format!("{};", kind.needs >> bit & 1 != 0),
            )
        });
    [MEMORY, functions, texels, &body].concat()
}

pub fn upload() -> &'static str {
    include_str!("wgsl/upload.wgsl")
}

pub fn copy() -> String {
    [MEMORY, include_str!("wgsl/move.wgsl")].concat()
}

pub fn show() -> String {
    [MEMORY, include_str!("wgsl/show.wgsl")].concat()
}
