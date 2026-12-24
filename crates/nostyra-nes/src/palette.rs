//! The 64 colours of the PPU, calculated the way a television would see them.
//!
//! The PPU does not make red, green and blue but a composite signal: a square wave between
//! two voltages whose phase is the hue. This decodes one period of that wave to YIQ and on
//! to RGB. Voltages and phases: nesdev.org, "NTSC video".

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::ppu::GREY;

/// The voltages of the wave's low and high part for each brightness, relative to sync.
const LOW: [f64; 4] = [0.350, 0.518, 0.962, 1.550];
const HIGH: [f64; 4] = [1.094, 1.506, 1.962, 1.962];
const BLACK: f64 = 0.518;
const WHITE: f64 = 1.962;
/// How far an emphasis bit pulls down the phases it does not emphasise.
const ATTENUATION: f64 = 0.746;
/// Where the decoder expects the wave of a hue, in twelfths of a period.
const HUE: f64 = 4.0;
const SATURATION: f64 = 0.8;

/// XRGB8888 for each colour (bits 0 to 5) and emphasis (bits 6 to 8).
fn all_colors() -> &'static [u32; 512] {
    static COLORS: OnceLock<[u32; 512]> = OnceLock::new();
    COLORS.get_or_init(|| std::array::from_fn(decode))
}

fn decode(number: usize) -> u32 {
    let (hue, emphasis) = (number & 0xF, number >> 6);
    // 14 and 15 are black whatever the brightness bits say.
    let brightness = if hue > 13 { 1 } else { number >> 4 & 3 };
    let (low, high) = match hue {
        0 => (HIGH[brightness], HIGH[brightness]),
        13.. => (LOW[brightness], LOW[brightness]),
        _ => (LOW[brightness], HIGH[brightness]),
    };
    let in_phase = |hue: usize, phase: usize| (hue + phase) % 12 < 6;
    let (mut y, mut i, mut q) = (0.0, 0.0, 0.0);
    for phase in 0..12 {
        let mut level = if in_phase(hue, phase) { high } else { low };
        let pulled_down = (emphasis & 1 != 0 && in_phase(0, phase))
            || (emphasis & 2 != 0 && in_phase(4, phase))
            || (emphasis & 4 != 0 && in_phase(8, phase));
        if pulled_down && hue < 14 {
            level *= ATTENUATION;
        }
        let value = (level - BLACK) / (WHITE - BLACK) / 12.0;
        let angle = PI * (phase as f64 + HUE) / 6.0;
        y += value;
        i += value * angle.cos() * 2.0;
        q += value * angle.sin() * 2.0;
    }
    let (i, q) = (i * SATURATION, q * SATURATION);
    let channel = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    let red = channel(y + 0.946_882 * i + 0.623_557 * q);
    let green = channel(y - 0.274_788 * i - 0.635_691 * q);
    let blue = channel(y - 1.108_545 * i + 1.709_007 * q);
    red << 16 | green << 8 | blue
}

/// What palette memory looks like on the screen.
#[derive(Default)]
pub struct Palette {
    /// Background 0 to 15, sprites 16 to 31.
    pub colors: [u32; 32],
    /// The PPUs with PAL video have the emphasis bits for red and green the other way round.
    pub pal: bool,
}

impl Palette {
    /// Returns which background palettes changed (bits 0 to 3) and whether the backdrop did
    /// (bit 4).
    pub fn update(&mut self, memory: &[u8; 32], mask: u8) -> usize {
        let all = all_colors();
        let grey = if mask & GREY != 0 { 0x30 } else { 0x3F };
        let emphasis = match mask >> 5 {
            bits if self.pal => bits & 4 | bits >> 1 & 1 | bits << 1 & 2,
            bits => bits,
        };
        let emphasis = usize::from(emphasis) << 6;
        let mut changed = 0;
        for (entry, (color, &number)) in self.colors.iter_mut().zip(memory).enumerate() {
            let new = all[emphasis | usize::from(number & grey)];
            if *color != new {
                *color = new;
                changed |= match entry {
                    0 => 0x10,
                    // The first colour of the other palettes never shows.
                    1..16 if entry % 4 != 0 => 1 << (entry / 4),
                    _ => 0,
                };
            }
        }
        changed
    }
}
