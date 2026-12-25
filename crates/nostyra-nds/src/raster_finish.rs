//! What happens to the picture once all polygons are drawn: coloured edges, fog, and borders
//! that let through what lies behind them.

use crate::raster::{Registers, Scene};
use crate::raster_band::{Band, MARKS_EDGES, SMOOTHS_EDGES};
use crate::raster_span::{COVERAGE, EDGE, FOG};
use crate::textures::widen;
use crate::video::{SCREEN, WIDTH};

/// Bits of DISP3DCNT.
const FOG_ONLY_ALPHA: u32 = 1 << 6;
const HAS_FOG: u32 = 1 << 7;

/// A coloured edge covers about half of its pixel if borders are smooth.
const EDGE_COVERAGE: u32 = 16;

/// `share` of 32 parts of `a`, the others of `b`, for four channels.
fn mix(a: u32, b: u32, share: u32) -> u32 {
    let part = |at: u32| (((a >> at & 63) * share + (b >> at & 63) * (32 - share)) >> 5) << at;
    part(0) | part(8) | part(16) | part(24)
}

struct Fog {
    color: u32,
    only_alpha: bool,
    offset: u32,
    shift: u32,
    /// The density at each boundary, and before the first one.
    densities: [u32; 34],
}

/// Fraction bits between two boundaries.
const FINE: u32 = 19;

impl Fog {
    fn new(registers: &Registers) -> Self {
        let color = registers.at(0x358);
        let density = |i: usize| {
            let word = registers.at(0x360 + (i as u32 & !3));
            word >> (8 * (i & 3)) & 0x7F
        };
        Self {
            color: widen(color as u16) & 0xFF_FFFF | (color >> 16 & 31) << 24,
            only_alpha: registers.control & FOG_ONLY_ALPHA != 0,
            offset: (registers.at(0x35C) & 0x7FFF) << 9,
            shift: registers.control >> 8 & 15,
            densities: std::array::from_fn(|i| density(i.saturating_sub(1).min(31))),
        }
    }

    fn cover(&self, color: u32, depth: u32) -> u32 {
        // Boundaries are 0x400 >> shift apart, for depths of 15 bits.
        let into = u64::from(depth.saturating_sub(self.offset)) << self.shift;
        let step = ((into >> FINE) as usize).min(32);
        let fraction = if step == 32 {
            0
        } else {
            into as u32 & ((1 << FINE) - 1)
        };
        let [near, far] = [self.densities[step], self.densities[step + 1]];
        let density = (near * ((1 << FINE) - fraction) + far * fraction) >> FINE;
        let density = density + u32::from(density == 127);
        let part = |at: u32| {
            let [fog, old] = [self.color, color].map(|color| color >> at & 63);
            ((fog * density + old * (128 - density)) >> 7) << at
        };
        if self.only_alpha {
            color & 0xFF_FFFF | part(24)
        } else {
            part(0) | part(8) | part(16) | part(24)
        }
    }
}

impl Band {
    pub fn finish(&mut self, scene: &Scene) {
        let control = scene.registers.control;
        if control & MARKS_EDGES != 0 {
            self.color_edges(&scene.registers, control & SMOOTHS_EDGES != 0);
        }
        let smooths = control & SMOOTHS_EDGES != 0;
        let fog = (control & HAS_FOG != 0).then(|| Fog::new(&scene.registers));
        if fog.is_none() && !smooths {
            return;
        }
        let front = self.colors.iter_mut().zip(&self.depths).zip(&self.marks);
        for (((color, &depth), &mark), under) in front.zip(&self.under) {
            if mark & (FOG | COVERAGE) == 0 {
                continue;
            }
            if let Some(fog) = fog.as_ref().filter(|_| mark & FOG != 0) {
                *color = fog.cover(*color, depth);
            }
            if mark & COVERAGE == 0 {
                continue;
            }
            let share = ((mark & COVERAGE) >> COVERAGE.trailing_zeros()) + 1;
            let behind = match &fog {
                Some(fog) if under.mark & FOG != 0 => fog.cover(under.color, under.depth),
                _ => under.color,
            };
            *color = if behind >> 24 == 0 {
                *color & 0xFF_FFFF | (((*color >> 24) * share) >> 5) << 24
            } else {
                mix(*color, behind, share)
            };
        }
    }

    /// Borders of polygons in front of others with another number.
    fn color_edges(&mut self, registers: &Registers, is_smooth: bool) {
        let colors: [u32; 8] = std::array::from_fn(|i| {
            let pair = registers.at(0x330 + 2 * i as u32);
            widen((pair >> (16 * (i & 1))) as u16) & 0xFF_FFFF
        });
        let around = (registers.at(0x350) >> 24 & 63, registers.clear_depth());
        let first = (self.shown.start - self.lines.start) * WIDTH;
        for at in first..first + self.shown.len() * WIDTH {
            let mark = self.marks[at];
            if mark & EDGE == 0 {
                continue;
            }
            let (x, y) = (at % WIDTH, self.lines.start + at / WIDTH);
            let depth = self.depths[at];
            let is_outer = |is_inside: bool, other: usize| {
                let (number, behind) = if is_inside {
                    (self.marks[other] & 63, self.depths[other])
                } else {
                    around
                };
                number != mark & 63 && depth < behind
            };
            if is_outer(x > 0, at.wrapping_sub(1))
                || is_outer(x < WIDTH - 1, at + 1)
                || is_outer(y > 0, at.wrapping_sub(WIDTH))
                || is_outer(y < SCREEN - 1, at + WIDTH)
            {
                self.colors[at] = self.colors[at] & 0xFF00_0000 | colors[(mark >> 3 & 7) as usize];
                if is_smooth && mark & COVERAGE != 0 {
                    let half = EDGE_COVERAGE << COVERAGE.trailing_zeros();
                    self.marks[at] = mark & !COVERAGE | half;
                }
            }
        }
    }
}
