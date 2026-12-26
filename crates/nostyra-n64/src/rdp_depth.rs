//! The depth buffer. Depth has 18 bits here, and is stored as a small floating-point number
//! of 14 bits together with how steep the surface is.

use crate::memory::{Ram, RAM};
use crate::rdp_modes::Modes;
use crate::rdp_pixel::{each, Batch, BLOCKS};

const FARTHEST: i32 = 0x3FFFF;

/// From the stored 14 bits to 18.
fn unpack(raw: i32) -> i32 {
    let exponent = raw >> 11;
    let shift = (6 - exponent).max(0);
    (0x40000 - (0x40000 >> exponent)) + ((raw & 0x7FF) << shift)
}

fn pack(depth: i32) -> i32 {
    // The number of ones that it begins with.
    let ones = (!(depth << 14)).leading_zeros() as i32;
    let exponent = ones.min(7);
    let shift = (6 - exponent).max(0);
    exponent << 11 | depth >> shift & 0x7FF
}

/// How much depth changes from pixel to pixel, as the next power of two.
pub fn slope(across: i32, down: i32) -> u32 {
    let whole = |value: i32| ((value >> 16) ^ (value >> 31)) as u32 & 0x7FFF;
    match whole(across) + whole(down) {
        0 => 1,
        sum if sum & 0xC000 != 0 => 0x8000,
        sum => 2 << sum.ilog2(),
    }
}

/// What the blender has to know even if nothing is compared.
fn without(batch: &mut Batch, count: usize, slope: u32) {
    let steep = (slope & 0xFFFF).max(1).ilog2() as i32;
    for b in 0..count.div_ceil(8) {
        batch.farther[b] = [-1; 8];
        batch.slope[b] = [slope as i32; 8];
        batch.overflow[b] = overflow(batch, b);
        batch.shifts[0][b] = [0; 8];
        batch.shifts[1][b] = [(15 - steep).min(4); 8];
    }
}

fn overflow(batch: &Batch, b: usize) -> [i32; 8] {
    each(|i| -((batch.coverage[b][i] + batch.old_coverage[b][i]) >> 3 & 1))
}

/// Takes pixels out that are behind something. Says whether there are any left.
#[cfg_attr(target_arch = "wasm32", target_feature(enable = "simd128"))]
pub fn compare(
    batch: &mut Batch,
    count: usize,
    modes: &Modes,
    slope: u32,
    address: u32,
    ram: &Ram,
) -> bool {
    if !modes.compare_depth {
        without(batch, count, slope);
        return true;
    }
    let mut old = [[0; 8]; BLOCKS];
    let mut old_slope = [[0; 8]; BLOCKS];
    let mut exact = [[0; 8]; BLOCKS];
    let mut old_steep = [[0; 8]; BLOCKS];
    let slope = slope as i32;
    let places = batch.at.as_flattened()[..count].iter();
    let olds = old
        .as_flattened_mut()
        .iter_mut()
        .zip(old_slope.as_flattened_mut())
        .zip(exact.as_flattened_mut())
        .zip(old_steep.as_flattened_mut());
    for (at, (((old, old_slope), exact), old_steep)) in places.zip(olds) {
        let at = address.wrapping_add(*at as u32 * 2);
        let raw = i32::from(ram.read16(at));
        let hidden = i32::from(ram.hidden[(at as usize / 2) & (RAM / 2 - 1)]);
        *old = unpack(raw >> 2);
        let exponent = raw >> 13;
        *old_steep = (raw & 3) << 2 | hidden & 3;
        let mut steep = 1 << *old_steep;
        if exponent < 3 {
            // Near depths are stored less exactly.
            if steep == 0x8000 {
                *exact = -1;
            }
            steep = (steep << 1).max(16 >> exponent);
        }
        *old_slope = steep;
    }

    let steep = (slope & 0xFFFF).max(1).ilog2() as i32;
    let mut any = 0;
    for b in 0..count.div_ceil(8) {
        let (depth, old) = (&batch.depth[b], &old[b]);
        let steepest = each(|i| old_slope[b][i].max(slope));
        let reach = each(|i| (steepest[i] & 0xFFFF) << 3);
        let near = each(|i| -i32::from(depth[i] - reach[i] <= old[i]) | exact[b][i]);
        let far = each(|i| -i32::from(depth[i] + reach[i] >= old[i]) | exact[b][i]);
        let front = each(|i| -i32::from(depth[i] < old[i]));
        let empty = each(|i| -i32::from(old[i] == FARTHEST));
        let overflow = overflow(batch, b);
        batch.overflow[b] = overflow;
        batch.shifts[0][b] = each(|i| (steep - old_steep[b][i]).clamp(0, 4));
        batch.shifts[1][b] = each(|i| (old_steep[b][i] - steep).clamp(0, 4));
        let passes = match modes.depth_mode {
            0 => each(|i| empty[i] | overflow[i] & front[i] | !overflow[i] & near[i]),
            1 => {
                // Surfaces that cut through each other: coverage says how much is in front.
                let cuts = each(|i| front[i] & far[i] & overflow[i]);
                if cuts != [0; 8] {
                    let coverage = &mut batch.coverage[b];
                    *coverage = each(|i| {
                        if cuts[i] == 0 {
                            return coverage[i];
                        }
                        let shift = (steepest[i] & 0xFFFF).max(1).ilog2();
                        let part = ((old[i] >> shift) - (depth[i] >> shift)) & 15;
                        ((part * coverage[i]) >> 3 & 15).min(8)
                    });
                }
                each(|i| empty[i] | overflow[i] & front[i] | !overflow[i] & near[i])
            }
            2 => each(|i| front[i] | empty[i]),
            _ => each(|i| far[i] & near[i] & !empty[i]),
        };
        let mut alive = each(|i| batch.alive[b][i] & passes[i]);
        if modes.antialias {
            alive = each(|i| alive[i] & -i32::from(batch.coverage[b][i] != 0));
        }
        batch.alive[b] = alive;
        batch.farther[b] = far;
        batch.slope[b] = [slope; 8];
        any |= alive.iter().fold(0, |any, lane| any | lane);
    }
    any != 0
}

pub fn write(batch: &Batch, count: usize, address: u32, ram: &mut Ram) {
    let pixels = batch.depth.as_flattened()[..count]
        .iter()
        .zip(batch.at.as_flattened())
        .zip(batch.alive.as_flattened())
        .zip(batch.slope.as_flattened());
    for (((depth, at), alive), slope) in pixels {
        if *alive != 0 {
            let at = address.wrapping_add(*at as u32 * 2);
            let steep = (*slope as u32 & 0xFFFF).max(1).ilog2();
            ram.write16(at, (pack(*depth) << 2) as u16 | (steep >> 2) as u16);
            ram.hidden[(at as usize / 2) & (RAM / 2 - 1)] = (steep & 3) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_depth_is_exact_far_away() {
        for depth in 0..=FARTHEST {
            let back = unpack(pack(depth));
            assert!(back <= depth, "{depth:x} became {back:x}");
            assert!(depth - back < 64);
            assert_eq!(pack(back), pack(depth));
        }
        assert_eq!(unpack(pack(FARTHEST)), FARTHEST);
        assert_eq!(unpack(pack(0)), 0);
    }

    #[test]
    fn slopes_are_powers_of_two() {
        assert_eq!(slope(0, 0), 1);
        assert_eq!(slope(1 << 16, 0), 2);
        assert_eq!(slope(3 << 16, 2 << 16), 8);
        assert_eq!(slope(0x7FFF << 16, 0), 0x8000);
    }
}
