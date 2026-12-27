//! The programs for the graphics card.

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
        }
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
        .replace("IS_DEPTH_24", &kind.depth_24.to_string());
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
