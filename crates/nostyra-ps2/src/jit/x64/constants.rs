//! Constants beside the shared code, and which vector registers the names mean.

use super::writer::{Hard, Place, Writer};
use crate::float;
use crate::jit::translate::names::Reg;
use crate::jit::translate::vectors::{HIGHEST, LOWEST, QUOTIENTS};

/// Constants in the code memory, behind place 0, which means "no block".
const CONSTANTS: usize = 16;
pub const ABSOLUTE: Place = Place::Code(CONSTANTS + 32);
pub const SIGNS: Place = Place::Code(CONSTANTS + 48);
/// 2 to the power of 31.
pub const TOO_LARGE: Place = Place::Code(CONSTANTS + 64);
/// Towards zero, denormals are zero, nothing interrupts.
pub const ROUNDING: Place = Place::Code(CONSTANTS + 80);
pub const LOWER_HALVES: Place = Place::Code(CONSTANTS + 96);
pub const LOWER_BYTES: Place = Place::Code(CONSTANTS + 112);
/// 2 to the power of 4, 12 and 15, and 1 divided by these.
const POWERS: usize = CONSTANTS + 128;
/// 16 bytes that select nothing, the places 0 to 15, and nothing again.
pub const PLACES: Place = Place::Code(CONSTANTS + 224);

/// Place 0 and the constants; code may follow.
pub fn constants(out: &mut Writer) {
    let words = |out: &mut Writer, value: u32| {
        for _ in 0..4 {
            out.bytes(&value.to_le_bytes());
        }
    };
    out.code.resize(CONSTANTS, 0xCC);
    for value in [
        float::LARGEST,
        float::LARGEST | 1 << 31,
        !(1 << 31),
        1 << 31,
        0x4F00_0000,
        0xFFC0,
        0xFFFF,
        0x00FF_00FF,
    ] {
        words(out, value);
    }
    for by in [4, 12, 15, -4, -12, -15] {
        words(out, 2f32.powi(by).to_bits());
    }
    out.bytes(&[0x80; 16]);
    out.bytes(&std::array::from_fn::<u8, 16, _>(|i| i as u8));
    out.bytes(&[0x80; 16]);
}

/// The place of a vector: the bounds of numbers are always in memory.
pub fn at(reg: Reg) -> Place {
    match reg {
        HIGHEST => Place::Code(CONSTANTS),
        LOWEST => Place::Code(CONSTANTS + 16),
        _ => x(reg).into(),
    }
}

/// The register behind a name.
pub fn x(reg: Reg) -> Hard {
    debug_assert!(reg != HIGHEST && reg != LOWEST);
    match reg {
        0..=3 => reg,
        QUOTIENTS => 13,
        _ => reg - 3,
    }
}

/// Two to the power of `by`, or 1 divided by it.
pub fn power(by: u32, divided: bool) -> Place {
    let i = match by {
        4 => 0,
        12 => 1,
        _ => 2,
    };
    Place::Code(POWERS + (i + usize::from(divided) * 3) * 16)
}
