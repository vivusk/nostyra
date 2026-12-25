//! The ARM9's unit for divisions and square roots. Results are worked out when they are
//! read.

use nostyra_core_kit::state_fields;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct MathUnit {
    div_control: u32,
    root_control: u32,
    numerator: u64,
    denominator: u64,
    radicand: u64,
    /// When the results are ready.
    div_ready: u64,
    root_ready: u64,
}

state_fields!(MathUnit: div_control, root_control, numerator, denominator, radicand, div_ready,
    root_ready);

fn half(value: u64, address: u32) -> u32 {
    (value >> (8 * (address & 4))) as u32
}

fn set_half(target: &mut u64, address: u32, value: u32, mask: u32) {
    let shift = 8 * (address & 4);
    *target = *target & !(u64::from(mask) << shift) | u64::from(value & mask) << shift;
}

impl MathUnit {
    fn divide(&self) -> (u64, u64) {
        if self.div_control & 3 == 0 {
            let (a, b) = (self.numerator as i32, self.denominator as i32);
            let (quotient, rest) = match (a, b) {
                // The upper half comes out inverted.
                (_, 0) => {
                    let one: i64 = if a < 0 { 1 } else { -1 };
                    let quotient = one as u64 ^ 0xFFFF_FFFF_0000_0000;
                    return (quotient, i64::from(a) as u64);
                }
                (i32::MIN, -1) => return (0x8000_0000, 0),
                _ => (a / b, a % b),
            };
            return (i64::from(quotient) as u64, i64::from(rest) as u64);
        }
        let a = self.numerator as i64;
        let b = if self.div_control & 3 == 2 {
            self.denominator as i64
        } else {
            i64::from(self.denominator as i32)
        };
        match b {
            0 => ((if a < 0 { 1i64 } else { -1 }) as u64, a as u64),
            _ => (a.wrapping_div(b) as u64, a.wrapping_rem(b) as u64),
        }
    }

    fn root(&self) -> u32 {
        if self.root_control & 1 != 0 {
            self.radicand.isqrt() as u32
        } else {
            (self.radicand as u32).isqrt()
        }
    }

    pub fn read(&self, address: u32, now: u64) -> u32 {
        match address & 0xFC {
            0x80 => {
                let by_zero = u32::from(self.denominator == 0) << 14;
                self.div_control | by_zero | u32::from(now < self.div_ready) << 15
            }
            0x90 | 0x94 => half(self.numerator, address),
            0x98 | 0x9C => half(self.denominator, address),
            0xA0 | 0xA4 => half(self.divide().0, address),
            0xA8 | 0xAC => half(self.divide().1, address),
            0xB0 => self.root_control | u32::from(now < self.root_ready) << 15,
            0xB4 => self.root(),
            0xB8 | 0xBC => half(self.radicand, address),
            _ => 0,
        }
    }

    pub fn write(&mut self, address: u32, value: u32, mask: u32, now: u64) {
        match address & 0xFC {
            0x80 => self.div_control = (self.div_control & !mask | value & mask) & 3,
            0x90 | 0x94 => set_half(&mut self.numerator, address, value, mask),
            0x98 | 0x9C => set_half(&mut self.denominator, address, value, mask),
            0xB0 => self.root_control = (self.root_control & !mask | value & mask) & 1,
            0xB8 | 0xBC => set_half(&mut self.radicand, address, value, mask),
            _ => return,
        }
        if address & 0xFC < 0xB0 {
            let time = if self.div_control & 3 == 0 { 18 } else { 34 };
            self.div_ready = now + 2 * time;
        } else {
            self.root_ready = now + 2 * 13;
        }
    }
}
