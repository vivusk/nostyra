//! Puts a line of pixels into the picture and the collision buffer, 16 at a time.

use crate::bus::Ram;
use crate::sprite_source::Row;
use crate::sprite_timing::RowWork;

/// The lowest bit of every pixel.
const ONES: u64 = 0x1111_1111_1111_1111;
/// A pixel's four bits, for `ONES` that mark pixels.
const WHOLE: u64 = 15;
const GROUP: usize = 16;

/// The meaning of pens 0, 14 and 15 for the eight types of sprites.
#[derive(Clone, Copy)]
pub struct Kind {
    zero_is_solid: bool,
    fifteen_is_clear: bool,
    fourteen_passes: bool,
    combines: bool,
    pub collides: bool,
    pub detects: bool,
}

impl Kind {
    pub fn of(number: u8) -> Self {
        Self {
            zero_is_solid: number < 2,
            fifteen_is_clear: matches!(number, 2 | 3),
            fourteen_passes: matches!(number, 0 | 2 | 6 | 7),
            combines: number == 6,
            collides: !matches!(number, 1 | 5),
            detects: !matches!(number, 0 | 1 | 5),
        }
    }
}

pub struct Target {
    pub video: u16,
    pub collision: Option<u16>,
    /// What the sprite leaves in the collision buffer.
    pub number: u8,
}

fn load(ram: &Ram, at: u16) -> u64 {
    match ram[usize::from(at)..].first_chunk() {
        Some(bytes) => u64::from_be_bytes(*bytes),
        None => u64::from_be_bytes(std::array::from_fn(|i| {
            ram[usize::from(at.wrapping_add(i as u16))]
        })),
    }
}

fn store(ram: &mut Ram, at: u16, value: u64) {
    match ram[usize::from(at)..].first_chunk_mut() {
        Some(bytes) => *bytes = value.to_be_bytes(),
        None => {
            for (i, byte) in value.to_be_bytes().into_iter().enumerate() {
                ram[usize::from(at.wrapping_add(i as u16))] = byte;
            }
        }
    }
}

/// The lowest bit of every byte.
const BYTES: u64 = 0x0101_0101_0101_0101;

/// How many bytes have only one of their two pixels in `pixels`, a mask of whole pixels.
fn halves(pixels: u64) -> usize {
    set_bytes(pixels ^ pixels >> 4)
}

fn touched(pixels: u64) -> usize {
    set_bytes(pixels | pixels >> 4)
}

/// The number of bytes with bit 0 set.
fn set_bytes(value: u64) -> usize {
    ((value & BYTES).wrapping_mul(BYTES) >> 56) as usize
}

/// Eight pens, one per byte, as four bits each.
fn pack(pens: [u8; GROUP / 2]) -> u64 {
    let pens = u64::from_be_bytes(pens);
    let pens = (pens | pens >> 4) & 0x00FF_00FF_00FF_00FF;
    let pens = (pens | pens >> 8) & 0x0000_FFFF_0000_FFFF;
    (pens | pens >> 16) & 0xFFFF_FFFF
}

/// Paints the row and returns the highest number it hit in the collision buffer.
pub fn paint(ram: &mut Ram, row: &Row, kind: Kind, target: &Target, work: &mut RowWork) -> u8 {
    let numbers = u64::from(target.number) * ONES;
    let mut highest = 0;
    let (pens, _) = row.pens.as_chunks::<GROUP>();
    for (group, pens) in pens
        .iter()
        .enumerate()
        .take(row.to.div_ceil(GROUP))
        .skip(row.from / GROUP)
    {
        let start = group * GROUP;
        let first = row.from.saturating_sub(start);
        let last = (row.to - start).min(GROUP);
        let inside = u64::MAX >> (4 * first) & u64::MAX << (4 * (GROUP - last));
        let pens = match pens.as_chunks().0 {
            [left, right] => pack(*left) << 32 | pack(*right),
            _ => 0,
        };

        let zero = !(pens | pens >> 1 | pens >> 2 | pens >> 3) & ONES;
        let high = pens >> 3 & pens >> 2 & pens >> 1 & ONES;
        let (fourteen, fifteen) = (high & !pens, high & pens);
        let mut solid = inside;
        let mut collides = inside;
        if !kind.zero_is_solid {
            solid &= !(zero * WHOLE);
            collides &= !(zero * WHOLE);
        }
        if kind.fifteen_is_clear {
            solid &= !(fifteen * WHOLE);
        }
        if kind.fourteen_passes {
            collides &= !(fourteen * WHOLE);
        }

        let offset = (start / 2) as u16;
        if solid != 0 {
            let at = target.video.wrapping_add(offset);
            let old = load(ram, at);
            let new = if kind.combines {
                work.combined += touched(solid);
                old ^ pens & solid
            } else {
                work.merged += halves(solid);
                old & !solid | pens & solid
            };
            store(ram, at, new);
        }
        let Some(collision) = target.collision else {
            continue;
        };
        for half in [0xFFFF_FFFF << 32, 0xFFFF_FFFF] {
            work.groups += usize::from(inside & half != 0);
            work.changed_groups += usize::from(kind.detects && collides & half != 0);
        }
        if collides != 0 {
            let at = collision.wrapping_add(offset);
            let old = load(ram, at);
            if kind.detects {
                let mut hit = old & collides;
                while hit != 0 {
                    highest = highest.max((hit & 15) as u8);
                    hit >>= 4;
                }
            }
            store(ram, at, old & !collides | numbers & collides);
        }
    }
    highest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_wrap_around_at_the_end_of_the_memory() {
        for at in 0xFFF0..=0xFFFF {
            let mut ram: Box<Ram> = Box::new([0; crate::bus::RAM_SIZE]);
            store(&mut ram, at, 0x0123_4567_89AB_CDEF);
            let bytes: [u8; 8] =
                std::array::from_fn(|i| ram[usize::from(at.wrapping_add(i as u16))]);
            assert_eq!(bytes, [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]);
            assert_eq!(load(&ram, at), 0x0123_4567_89AB_CDEF);
        }
    }
}
