//! Numbers of the floating-point unit.

/// To single precision and back, as every single-precision operation ends.
pub fn single(value: f64) -> f64 {
    f64::from(value as f32)
}

/// The bits of a register as `stfs` writes them: a number that has no normal single form
/// becomes a denormal by shifting, without rounding.
pub fn store_single(value: f64) -> u32 {
    let bits = value.to_bits();
    let exponent = (bits >> 52 & 0x7FF) as u32;
    let sign = (bits >> 32) as u32 & 0x8000_0000;
    if exponent > 896 || bits & 0x7FFF_FFFF_FFFF_FFFF == 0 {
        return (bits >> 32) as u32 & 0xC000_0000 | (bits >> 29) as u32 & 0x3FFF_FFFF;
    }
    if exponent < 874 {
        return sign;
    }
    let fraction = (0x80_0000 | (bits >> 29) as u32 & 0x7F_FFFF) >> (897 - exponent);
    sign | fraction
}

/// `fctiw` and `fctiwz`: the rounded integer, held to the range.
pub fn to_integer(value: f64, rounding: u32) -> u32 {
    if value.is_nan() {
        return 0x8000_0000;
    }
    let rounded = match rounding & 3 {
        0 => value.round_ties_even(),
        1 => value.trunc(),
        2 => value.ceil(),
        _ => value.floor(),
    };
    rounded as i32 as u32
}

/// `fmadd` and its kin: one rounding.
pub fn multiply_add(a: f64, c: f64, b: f64) -> f64 {
    a.mul_add(c, b)
}

/// `fnmadd` and its kin: the sign turns after rounding. Kept apart for the compiler, which
/// otherwise makes one instruction of both that gives +0 where the console gives -0.
pub fn negative_multiply_add(a: f64, c: f64, b: f64) -> f64 {
    -std::hint::black_box(a.mul_add(c, b))
}
