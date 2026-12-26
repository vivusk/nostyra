//! What is known of a macroblock, and how it is read from the stream (7.3.5, 9.3.2, 9.3.3).

use super::headers::Filter;

/// How a macroblock is predicted.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Way {
    /// It was not in the stream, or could not be read.
    #[default]
    Missing,
    /// Each block of 4x4 samples from those around it.
    Blocks,
    /// All of it from the samples around it, in this way.
    Whole(u8),
    /// Not at all.
    Plain,
    /// From other pictures.
    Motion,
    /// The same, with motion that follows from its neighbours.
    Direct,
    /// The same, and with nothing else in the stream.
    Skipped,
}

impl Way {
    pub fn is_intra(self) -> bool {
        matches!(self, Self::Blocks | Self::Whole(_) | Self::Plain)
    }
}

/// Blocks of 4x4 samples are numbered in rows of four, and quarters in rows of two. In
/// `coded`, the blocks of the two other planes come after those, and then the first
/// coefficients of the three planes.
#[derive(Clone, Copy, Default)]
pub struct Macroblock {
    pub way: Way,
    pub slice: u16,
    pub quantizer: u8,
    /// Which quarters have coefficients: a bit each, and from bit 4 on how many of the other
    /// planes.
    pub pattern: u8,
    /// Which blocks have coefficients.
    pub coded: u32,
    pub chroma_way: u8,
    pub ways: [u8; 16],
    /// Of both lists, by quarters: the number in the list, and the picture. Below 0: none.
    pub references: [[i8; 4]; 2],
    pub pictures: [[i8; 4]; 2],
    pub motion: [[[i16; 2]; 16]; 2],
    /// Quarters whose number in the list was in the stream and not 0.
    pub other_references: [u8; 2],
    /// How much of the motion was in the stream, up to 255.
    pub differences: [[[u8; 2]; 16]; 2],
    /// One prediction for all of it, and no coefficients.
    pub is_even: bool,
    pub filter: Filter,
}

/// The first coefficients of a plane, in `coded`.
pub const FIRST: usize = 24;
/// Of a macroblock that stands in the stream as it is.
pub const ALL_CODED: u32 = 0x7FF_FFFF;
pub const ALL_PATTERN: u8 = 0x2F;

/// How macroblocks and quarters are divided: size in blocks.
pub type Shape = [usize; 2];

/// Which lists a part uses.
pub type Lists = [bool; 2];

const L0: Lists = [true, false];
const L1: Lists = [false, true];
const BOTH: Lists = [true, true];

/// Macroblocks of B slices with one or two parts, from number 1 on.
pub const B_PARTS: [(Shape, [Lists; 2]); 21] = [
    ([4, 4], [L0, L0]),
    ([4, 4], [L1, L1]),
    ([4, 4], [BOTH, BOTH]),
    ([4, 2], [L0, L0]),
    ([2, 4], [L0, L0]),
    ([4, 2], [L1, L1]),
    ([2, 4], [L1, L1]),
    ([4, 2], [L0, L1]),
    ([2, 4], [L0, L1]),
    ([4, 2], [L1, L0]),
    ([2, 4], [L1, L0]),
    ([4, 2], [L0, BOTH]),
    ([2, 4], [L0, BOTH]),
    ([4, 2], [L1, BOTH]),
    ([2, 4], [L1, BOTH]),
    ([4, 2], [BOTH, L0]),
    ([2, 4], [BOTH, L0]),
    ([4, 2], [BOTH, L1]),
    ([2, 4], [BOTH, L1]),
    ([4, 2], [BOTH, BOTH]),
    ([2, 4], [BOTH, BOTH]),
];

/// The same of P slices.
pub const P_PARTS: [Shape; 3] = [[4, 4], [4, 2], [2, 4]];

/// How a quarter is divided.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Quarter {
    pub shape: Shape,
    pub lists: Lists,
    pub is_direct: bool,
}

const fn quarter(shape: Shape, lists: Lists) -> Quarter {
    Quarter {
        shape,
        lists,
        is_direct: false,
    }
}

pub const P_QUARTERS: [Quarter; 4] = [
    quarter([2, 2], L0),
    quarter([2, 1], L0),
    quarter([1, 2], L0),
    quarter([1, 1], L0),
];

pub const B_QUARTERS: [Quarter; 13] = [
    Quarter {
        shape: [2, 2],
        lists: [false, false],
        is_direct: true,
    },
    quarter([2, 2], L0),
    quarter([2, 2], L1),
    quarter([2, 2], BOTH),
    quarter([2, 1], L0),
    quarter([1, 2], L0),
    quarter([2, 1], L1),
    quarter([1, 2], L1),
    quarter([2, 1], BOTH),
    quarter([1, 2], BOTH),
    quarter([1, 1], L0),
    quarter([1, 1], L1),
    quarter([1, 1], BOTH),
];
