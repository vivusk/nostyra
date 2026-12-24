//! The sine and power tables that Yamaha's FM chips share, worked out from what is known about
//! their read-only memories.

use std::f64::consts::PI;
use std::sync::LazyLock;

/// Attenuations are logarithms with this many steps per halving.
const PER_HALF: f64 = 256.0;
/// No sum of a wave's and an envelope's attenuation is higher.
const LEVELS: usize = 0x2000;

pub struct Waves {
    /// Attenuation of the sine for its first half: 256 steps up and 256 down.
    sine: [u16; 0x200],
    /// The level of an attenuation, 14 bits with the sign that comes later.
    level: [i16; LEVELS],
}

pub static WAVES: LazyLock<Box<Waves>> = LazyLock::new(|| {
    let mut waves = Box::new(Waves {
        sine: [0; 0x200],
        level: [0; LEVELS],
    });
    for step in 0..0x100 {
        let angle = (2 * step + 1) as f64 / 0x400 as f64 * PI;
        let loss = (-angle.sin().log2() * PER_HALF).round() as u16;
        waves.sine[step] = loss;
        waves.sine[0x1FF - step] = loss;
    }
    for (loss, level) in waves.level.iter_mut().enumerate() {
        let part = 2_f64.powf((255 - loss % 256) as f64 / PER_HALF) - 1.0;
        let mantissa = ((part * 1024.0).round() as i16 | 0x400) << 2;
        *level = mantissa.checked_shr(loss as u32 / 256).unwrap_or(0);
    }
    waves
});

impl Waves {
    /// `phase` has ten bits that count, `loss` ten bits.
    #[inline]
    pub fn wave(&self, phase: i32, loss: u32) -> i32 {
        let loss = u32::from(self.sine[(phase & 0x1FF) as usize]) + loss * 4;
        let level = i32::from(self.level[loss as usize % LEVELS]);
        if phase & 0x200 != 0 {
            -level
        } else {
            level
        }
    }
}
