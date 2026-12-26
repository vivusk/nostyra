//! Shows that the FPU gives the same bits everywhere: a long row of operations, boiled down
//! to one number. The tests know that number, and ask WebAssembly for it, too.

use crate::fpu::Fpu;

/// Operations per run.
const COUNT: u32 = 400_000;
/// What comes out.
pub const EXPECTED: u64 = 0x168D_D784_71A1_09A4;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, limit: u64) -> u64 {
        (self.next() >> 32) % limit
    }

    /// A number with `fraction` and `exponent` bits; the awkward ones come often.
    fn number(&mut self, fraction: u32, exponent: u32) -> u64 {
        let any = self.next();
        let sign = (any >> 63) << (fraction + exponent);
        let all = (1 << exponent) - 1;
        let middle = all / 2;
        let digits = match self.below(4) {
            0 => 0,
            1 => (1 << fraction) - 1 - self.below(3),
            _ => any & ((1 << fraction) - 1),
        };
        let power = match self.below(10) {
            0 => 0,
            1 => 1 + self.below(3),
            2 => all,
            3 => all - 1 - self.below(3),
            4 => self.below(all),
            _ => middle - 12 + self.below(24),
        };
        sign | power << fraction | digits
    }
}

/// Runs all operations in all roundings, with ordinary and strange operands.
///
/// Panics if the quick way and the exact one do not agree.
pub fn digest() -> u64 {
    let mut random = Random(0x4E36_3400);
    let mut sum: u64 = 0xCBF2_9CE4_8422_2325;
    let mut add = |value: u64| sum = (sum ^ value).wrapping_mul(0x0100_0000_01B3).rotate_left(23);
    for n in 0..COUNT {
        let format = [16, 17, 16, 17, 20, 21][random.below(6) as usize];
        let funct = match random.below(4) {
            0 => random.below(64),
            _ => random.below(4),
        } as u32;
        let (a, b) = match format {
            16 => (random.number(23, 8), random.number(23, 8)),
            17 => (random.number(52, 11), random.number(52, 11)),
            _ => (random.next() >> random.below(64), 0),
        };
        // Half of the time like in a game: usual rounding, and Flags.I is set.
        let control = match random.below(2) {
            0 => 0x0100_0004,
            _ => random.next() as u32 & 0x0100_007F,
        };
        // From registers 2 and 4 to register 6.
        let opcode = 0x11 << 26 | format << 21 | 4 << 16 | 2 << 11 | 6 << 6 | funct;
        let run = |quick: bool| {
            let mut fpu = Fpu::new();
            fpu.write64(4, a);
            fpu.write64(8, b);
            let _ = fpu.set_control(control);
            if !quick {
                fpu.always_exact();
            }
            let trapped = fpu.execute(opcode).is_err();
            (fpu.read64(12), fpu.control(), trapped)
        };
        let result = run(true);
        assert!(
            result == run(false),
            "operation {n}: {opcode:08x} of {a:x} and {b:x}, control {control:x}"
        );
        add(result.0);
        add(u64::from(result.1) << 1 | u64::from(result.2));
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::soft_float::{flag, Rounding, Settings, DOUBLE, SINGLE};

    #[test]
    fn all_operations_give_the_known_bits() {
        assert_eq!(digest(), EXPECTED, "{:#x}", digest());
    }

    /// The product of two small numbers fits into a large one without rounding, so the host
    /// can tell which small number is right.
    #[test]
    fn roundings_go_in_the_right_direction() {
        let mut random = Random(3);
        for _ in 0..200_000 {
            let mut operand =
                || (random.next() as u32 & 0x807F_FFFF) | (64 + random.below(127) as u32) << 23;
            let (a, b) = (operand(), operand());
            let exact = f64::from(f32::from_bits(a)) * f64::from(f32::from_bits(b));
            let nearest = exact as f32;
            let (down, up) = if f64::from(nearest) > exact {
                (nearest.next_down(), nearest)
            } else if f64::from(nearest) < exact {
                (nearest, nearest.next_up())
            } else {
                (nearest, nearest)
            };
            let zero = if exact < 0.0 { up } else { down };
            for (rounding, wanted) in [
                (Rounding::Nearest, nearest),
                (Rounding::Zero, zero),
                (Rounding::Up, up),
                (Rounding::Down, down),
            ] {
                let settings = Settings {
                    rounding,
                    flush: false,
                };
                let flags = if down == up { 0 } else { flag::INEXACT };
                let result = SINGLE.multiply(a.into(), b.into(), settings);
                assert_eq!(
                    result,
                    Ok((wanted.to_bits().into(), flags)),
                    "{a:x} * {b:x} {rounding:?}"
                );
            }
        }
    }

    #[test]
    fn strange_numbers_are_treated_like_on_the_console() {
        let usual = Settings {
            rounding: Rounding::Nearest,
            flush: false,
        };
        let flush = Settings {
            flush: true,
            ..usual
        };
        let one = u64::from(1f32.to_bits());
        // Not numbers: the ones that MIPS calls quiet are left to software.
        assert_eq!(
            SINGLE.add(0x7F80_0001, one, usual),
            Err(flag::UNIMPLEMENTED)
        );
        assert_eq!(SINGLE.divide(0, 0, usual), Ok((0x7FBF_FFFF, flag::INVALID)));
        assert_eq!(
            DOUBLE.divide(0, 0, usual),
            Ok((0x7FF7_FFFF_FFFF_FFFF, flag::INVALID))
        );
        assert_eq!(
            SINGLE.divide(one, 0, usual),
            Ok((0x7F80_0000, flag::DIVIDE_BY_ZERO))
        );
        // Denormal numbers: never as an operand, and as a result only as zero.
        assert_eq!(SINGLE.add(1, one, flush), Err(flag::UNIMPLEMENTED));
        let small = 0x0080_0000;
        let half = u64::from(0.5f32.to_bits());
        assert_eq!(
            SINGLE.multiply(small, half, usual),
            Err(flag::UNIMPLEMENTED)
        );
        assert_eq!(
            SINGLE.multiply(small, half, flush),
            Ok((0, flag::UNDERFLOW | flag::INEXACT))
        );
    }
}
