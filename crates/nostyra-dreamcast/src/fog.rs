//! Fog: colours fade into another one, by distance or as a corner says.

use crate::lanes::{Halves, Reals, Words};
use crate::paint::{times, Colors};
use crate::pvr::{reg, Registers};

const TABLE: usize = reg::FOG_TABLE as usize / 4;

/// What a triangle has of it, in the colour word: by the table, by the corners, none, or the
/// table's fog alone.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Kind {
    #[default]
    None,
    Distance,
    Corners,
    Alone,
}

#[derive(Clone, Copy, Default)]
pub struct Fog {
    pub kind: Kind,
    color: [u16; 3],
    density: f32,
    /// The least and the most of each channel, if there is a limit.
    limits: Option<[[u16; 4]; 2]>,
}

fn channels(color: u32) -> [u16; 4] {
    [24, 16, 8, 0].map(|at| (color >> at & 0xFF) as u16)
}

/// Whether the table has any fog at all.
pub fn is_in_table(registers: &Registers) -> bool {
    registers.0[TABLE..TABLE + 128]
        .iter()
        .any(|entry| entry & 0xFFFF != 0)
}

impl Fog {
    pub fn new(mode: u32, has_offset: bool, registers: &Registers, is_in_table: bool) -> Self {
        let kind = match mode >> 22 & 3 {
            0 if is_in_table => Kind::Distance,
            1 if has_offset => Kind::Corners,
            3 => Kind::Alone,
            _ => Kind::None,
        };
        let color = if kind == Kind::Corners {
            reg::FOG_COLOR_CORNERS
        } else {
            reg::FOG_COLOR_TABLE
        };
        let [_, red, green, blue] = channels(registers.get(color));
        // Eight bits before the point and seven behind it, and a power of two.
        let density = registers.get(reg::FOG_DENSITY);
        let power = i32::from(density as u8 as i8).clamp(-126, 127);
        let density = (density >> 8 & 0xFF) as f32 / 128.0;
        let limits = [reg::COLOR_LEAST, reg::COLOR_MOST].map(|limit| registers.get(limit));
        let has_limits = mode >> 21 & 1 != 0 && limits != [0, u32::MAX];
        Self {
            kind,
            color: [red, green, blue],
            density: density * f32::from_bits(((power + 127) as u32) << 23),
            limits: has_limits.then(|| limits.map(channels)),
        }
    }

    pub fn is_needed(&self) -> bool {
        self.kind != Kind::None || self.limits.is_some()
    }

    /// `depth` is one divided by the distance, `corners` the fog that the corners ask for.
    #[inline(never)]
    pub fn apply(&self, registers: &Registers, depth: Reals, corners: Halves, colors: &mut Colors) {
        if let Some([least, most]) = &self.limits {
            for (channel, colors) in colors.iter_mut().enumerate() {
                *colors = colors
                    .at_most(Halves::all(most[channel]))
                    .at_least(Halves::all(least[channel]));
            }
        }
        let part = match self.kind {
            Kind::None => return,
            Kind::Corners => corners,
            _ => self.by_distance(registers, depth),
        };
        if self.kind == Kind::Alone {
            colors[0] = part;
            for channel in 0..3 {
                colors[channel + 1] = Halves::all(self.color[channel]);
            }
            return;
        }
        let rest = Halves::all(255) - part;
        for channel in 0..3 {
            let color = &mut colors[channel + 1];
            *color = times(*color, rest) + times(Halves::all(self.color[channel]), part);
        }
    }

    /// The table has 16 entries for each power of two. An entry holds its own fog and that of
    /// the next, nearer one.
    #[inline(always)]
    fn by_distance(&self, registers: &Registers, depth: Reals) -> Halves {
        let (nearest, farthest) = (Reals::all(255.99), Reals::all(1.0));
        let nearness = depth * Reals::all(self.density);
        // Something that is no number counts as far away.
        let nearness = farthest.replaced(nearness, nearness.exceeds(farthest));
        let nearness = nearest.replaced(nearness, nearest.exceeds(nearness));
        let places = nearness.bits() - Words::all(1.0_f32.to_bits() as i32);
        let entries = (places.shifted_down(19) & Words::all(127)).array();
        let entries = Words::new(entries.map(|entry| registers.0[TABLE + (entry & 127) as usize]));
        let between = (places.shifted_down(11) & Words::all(255)).halves();
        let [this, next] = [8, 0].map(|at| (entries.shifted_down(at) & Words::all(255)).halves());
        let sum = this.wrapping_mul(Halves::all(256) - between) + next.wrapping_mul(between);
        sum.upper_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pvr::REGISTERS;

    fn registers() -> Registers {
        let mut registers = Registers([0; REGISTERS]);
        for i in 0..128 {
            let part = |i: u32| 255 - 2 * i.min(127);
            registers.0[TABLE + i as usize] = part(i) << 8 | part(i + 1);
        }
        registers.set(reg::FOG_COLOR_TABLE, 0x0000_FF00);
        // 0.5
        registers.set(reg::FOG_DENSITY, 0x80FF);
        registers.set(reg::COLOR_MOST, u32::MAX);
        registers
    }

    #[test]
    fn fog_follows_the_table() {
        let registers = registers();
        let fog = Fog::new(0, false, &registers, is_in_table(&registers));
        assert_eq!(fog.kind, Kind::Distance);
        // Behind the farthest, there, one entry on, half an entry, a power of two, and nearer
        // than all.
        let depth = Reals::new([0.5, 2.0, 2.125, 2.0625, 4.0, 1000.0, f32::NAN, 0.0]);
        let part = fog.by_distance(&registers, depth);
        assert_eq!(part.array(), [255, 255, 253, 254, 223, 1, 255, 255]);
        let mut colors = [Halves::all(200); 4];
        fog.apply(&registers, depth, Halves::all(0), &mut colors);
        assert_eq!(colors.map(|channel| channel.array()[1]), [200, 0, 255, 0]);
        assert_eq!(
            colors.map(|channel| channel.array()[5]),
            [200, 199, 200, 199]
        );
    }

    #[test]
    fn corners_and_limits_count() {
        let mut registers = registers();
        registers.set(reg::FOG_COLOR_CORNERS, 0x00FF_0000);
        registers.set(reg::COLOR_MOST, 0xFF80_FFFF);
        let fog = Fog::new(1 << 22 | 1 << 21, true, &registers, true);
        let mut colors = [Halves::all(200); 4];
        let corners = Halves::new([0, 255, 0, 0, 0, 0, 0, 0]);
        fog.apply(&registers, Reals::all(1.0), corners, &mut colors);
        assert_eq!(
            colors.map(|channel| channel.array()[0]),
            [200, 128, 200, 200]
        );
        assert_eq!(colors.map(|channel| channel.array()[1]), [200, 255, 0, 0]);
        assert!(!Fog::new(2 << 22, true, &registers, true).is_needed());
    }
}
