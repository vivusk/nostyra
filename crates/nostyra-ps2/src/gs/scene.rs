//! What is to be drawn, without the graphics card: the processor's side fills it, another
//! thread may draw it.

use super::memory::Pages;

/// A corner as the shader gets it.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
#[repr(C)]
pub struct Corner {
    /// From the corner of the picture, in sixteenths of a pixel.
    pub x: i32,
    pub y: i32,
    pub z: u32,
    pub rgba: u32,
    /// Texture coordinates: s, t, q; or u and v in sixteenths and 1.
    pub s: f32,
    pub t: f32,
    pub q: f32,
    pub fog: f32,
}

kept!(Corner {
    x,
    y,
    z,
    rgba,
    s,
    t,
    q,
    fog
});

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Triangle,
    Sprite,
    Line,
    Point,
}

/// How a run of shapes is drawn, as the shader reads it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
#[repr(C)]
pub struct Look {
    /// The primitive's attributes in the bits of PRIM; more from bit 16 on, see `look`.
    pub flags: u32,
    pub test: u32,
    pub alpha: u32,
    pub fix: u32,
    /// Bits of the frame buffer that stay.
    pub mask: u32,
    /// Base in blocks, width, format.
    pub texture: u32,
    pub format: u32,
    /// Powers of two of the size, and the function.
    pub size: u32,
    pub clamp: [u32; 2],
    pub texa: u32,
    pub fogcol: u32,
    /// Where its colours begin among the palettes.
    pub palette: u32,
    pub filter: u32,
    pub lod: u32,
    pub mips: [u32; 6],
    pub dimx: [u32; 2],
    pub spare: u32,
}

pub const LOOK_WORDS: usize = 24;

/// The buffers that a run of shapes goes to.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Target {
    /// In pages.
    pub frame: u32,
    pub width: u32,
    pub format: u32,
    pub depth: u32,
    pub depth_format: u32,
    /// The depth buffer is written, or at least compared with.
    pub depth_written: bool,
    pub depth_used: bool,
}

/// Shapes that may be drawn all at once: none reads what another one writes.
#[derive(Clone, Debug, Default)]
pub struct Pass {
    pub target: Target,
    /// Runs of shapes: shape, look, first corner, number of shapes, cut to a rectangle.
    pub runs: Vec<Run>,
    /// Pages that its only shape reads, if it writes some of them too. It reads what was
    /// there before.
    pub own: Pages,
}

#[derive(Clone, Copy, Debug)]
pub struct Run {
    pub shape: Shape,
    pub look: u32,
    pub first: u32,
    pub count: u32,
    /// Left, top, right, bottom, all included.
    pub scissor: [i32; 4],
}

/// Words that a program sent into the graphics memory.
#[derive(Clone, Debug, Default)]
pub struct Upload {
    /// Whole blocks: their numbers, and 64 words for each.
    pub blocks: Vec<u32>,
    pub words: Vec<u32>,
    /// Single words: place, the bits that change, the new bits.
    pub parts: Vec<[u32; 3]>,
}

/// A copy inside the graphics memory.
#[derive(Clone, Copy, Debug)]
pub struct Move {
    pub from: [u32; 5],
    pub to: [u32; 5],
    pub size: [u32; 2],
    pub order: u32,
}

/// What the television shows of the memory.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Show {
    pub pmode: u32,
    pub background: u32,
    pub circuits: [Circuit; 2],
    pub width: u32,
    pub height: u32,
    pub lines: Lines,
    /// Width by height on the television.
    pub shape: f32,
}

/// Which lines of the picture a field has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Lines {
    /// All: the picture in memory has as many lines as two fields together, or there is
    /// but one field.
    #[default]
    All,
    /// Every other one, and the picture in memory is only of these.
    Upper,
    Lower,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Circuit {
    pub base: u32,
    pub width: u32,
    pub format: u32,
    /// Where it begins in the buffer, and on the screen.
    pub from: [u32; 2],
    pub at: [i32; 2],
    pub size: [u32; 2],
    /// Pixels of the screen for one of the buffer.
    pub zoom: [u32; 2],
}

#[derive(Clone, Debug)]
pub enum Work {
    Pass(Pass),
    Upload(Upload),
    Move(Move),
    Show(Show),
}

/// Everything since the last picture.
#[derive(Default, Debug)]
pub struct Scene {
    pub corners: Vec<Corner>,
    pub looks: Vec<Look>,
    pub palettes: Vec<u32>,
    pub work: Vec<Work>,
}

/// What a pass in the making reads and writes.
#[derive(Clone, Copy, Default, Debug)]
pub struct Touched {
    pub read: Pages,
    pub written: Pages,
    /// The rectangle drawn to so far: left, top, right, bottom, the last two not in it.
    pub area: [i32; 4],
    /// The only shape so far reads what it writes; the next one has to wait for it.
    pub feedback: bool,
}

/// Counts of a scene's work, for measuring.
#[derive(Default, Clone, Copy, Debug)]
pub struct Counts {
    pub passes: u64,
    pub triangles: u64,
    pub sprites: u64,
    pub others: u64,
    /// About as many as the shapes have before any test.
    pub pixels: u64,
    pub uploads: u64,
    pub upload_words: u64,
    pub palettes: u64,
}
