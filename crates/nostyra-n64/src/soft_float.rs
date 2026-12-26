//! IEEE 754 arithmetic with whole numbers only, as the VR4300 does it: four roundings, no
//! denormal numbers, its own NaN.
//!
//! This is the reference for every bit. The CPU uses the arithmetic of the host only where
//! the standard leaves no choice (see `fpu.rs`).

/// What an operation has to report, as the bits of Cause and Flags in FCSR.
pub mod flag {
    pub const INEXACT: u32 = 1;
    pub const UNDERFLOW: u32 = 2;
    pub const OVERFLOW: u32 = 4;
    pub const DIVIDE_BY_ZERO: u32 = 8;
    pub const INVALID: u32 = 16;
    /// The hardware gives up and leaves the work to software. Cannot be switched off.
    pub const UNIMPLEMENTED: u32 = 32;
}
use flag::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rounding {
    Nearest,
    Zero,
    Up,
    Down,
}

impl Rounding {
    pub fn from_bits(bits: u32) -> Self {
        match bits & 3 {
            0 => Self::Nearest,
            1 => Self::Zero,
            2 => Self::Up,
            _ => Self::Down,
        }
    }

    /// Whether a magnitude goes up, given the bits that are cut off (`half` is their middle).
    fn goes_up(self, negative: bool, odd: bool, rest: u128, half: u128) -> bool {
        match self {
            Self::Nearest => rest > half || rest == half && odd,
            Self::Zero => false,
            Self::Up => !negative && rest != 0,
            Self::Down => negative && rest != 0,
        }
    }
}

/// How the numbers of one size are laid out.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Format {
    fraction: u32,
    exponent: u32,
    nan: u64,
}
pub const SINGLE: Format = Format {
    fraction: 23,
    exponent: 8,
    nan: 0x7FBF_FFFF,
};
pub const DOUBLE: Format = Format {
    fraction: 52,
    exponent: 11,
    nan: 0x7FF7_FFFF_FFFF_FFFF,
};

/// The result, or the flags of an operation the hardware does not finish.
pub type Outcome = Result<(u64, u32), u32>;

/// `significand / 2^TOP * 2^exponent`, the significand between 1 and 2.
#[derive(Clone, Copy)]
struct Number {
    negative: bool,
    exponent: i32,
    significand: u64,
}
const TOP: u32 = 62;

#[derive(Clone, Copy)]
enum Value {
    Zero(bool),
    Infinite(bool),
    Finite(Number),
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub rounding: Rounding,
    /// FCSR.FS: too small results become zero instead of a matter for software.
    pub flush: bool,
}

impl Format {
    fn bias(self) -> i32 {
        (1 << (self.exponent - 1)) - 1
    }
    fn infinity(self) -> u64 {
        ((1 << self.exponent) - 1) << self.fraction
    }
    fn sign(self, negative: bool) -> u64 {
        u64::from(negative) << (self.fraction + self.exponent)
    }
    pub fn is_nan(self, bits: u64) -> bool {
        bits & (self.sign(true) - 1) > self.infinity()
    }
    /// With MIPS the uppermost bit of the fraction marks the NaN that signals.
    fn signals(self, bits: u64) -> bool {
        self.is_nan(bits) && bits >> (self.fraction - 1) & 1 != 0
    }

    fn unpack(self, bits: u64) -> Result<Value, u32> {
        let negative = bits & self.sign(true) != 0;
        let magnitude = bits & (self.sign(true) - 1);
        if self.is_nan(bits) {
            return Err(if self.signals(bits) {
                INVALID
            } else {
                UNIMPLEMENTED
            });
        }
        if magnitude == 0 {
            return Ok(Value::Zero(negative));
        }
        if magnitude == self.infinity() {
            return Ok(Value::Infinite(negative));
        }
        let exponent = (magnitude >> self.fraction) as i32;
        if exponent == 0 {
            return Err(UNIMPLEMENTED);
        }
        let fraction = magnitude & ((1 << self.fraction) - 1) | 1 << self.fraction;
        Ok(Value::Finite(Number {
            negative,
            exponent: exponent - self.bias(),
            significand: fraction << (TOP - self.fraction),
        }))
    }

    /// Rounds `significand / 2^TOP * 2^exponent`. Its lowest bit stands for all lower ones.
    fn pack(self, number: Number, settings: Settings) -> Outcome {
        let Number {
            negative,
            mut exponent,
            significand,
        } = number;
        let cut = TOP - self.fraction;
        let rest = significand & ((1 << cut) - 1);
        let mut kept = significand >> cut;
        let half = 1u128 << (cut - 1);
        if settings
            .rounding
            .goes_up(negative, kept & 1 != 0, rest.into(), half)
        {
            kept += 1;
            if kept >> (self.fraction + 1) != 0 {
                kept >>= 1;
                exponent += 1;
            }
        }
        let sign = self.sign(negative);
        if exponent > self.bias() {
            let to_infinity = match settings.rounding {
                Rounding::Nearest => true,
                Rounding::Zero => false,
                Rounding::Up => !negative,
                Rounding::Down => negative,
            };
            let magnitude = self.infinity() - u64::from(!to_infinity);
            return Ok((sign | magnitude, OVERFLOW | INEXACT));
        }
        if exponent < 1 - self.bias() {
            if !settings.flush {
                return Err(UNIMPLEMENTED);
            }
            let away = match settings.rounding {
                Rounding::Up => !negative,
                Rounding::Down => negative,
                _ => false,
            };
            let magnitude = u64::from(away) << self.fraction;
            return Ok((sign | magnitude, UNDERFLOW | INEXACT));
        }
        let biased = (exponent + self.bias()) as u64;
        let fraction = kept & ((1 << self.fraction) - 1);
        let flags = if rest != 0 { INEXACT } else { 0 };
        Ok((sign | biased << self.fraction | fraction, flags))
    }

    /// Like [`pack`](Self::pack) for any whole number, `wide / 2^point * 2^exponent`.
    fn pack_wide(
        self,
        negative: bool,
        wide: u128,
        point: u32,
        exponent: i32,
        s: Settings,
    ) -> Outcome {
        let top = 127 - wide.leading_zeros();
        let significand = if top > TOP {
            let cut = top - TOP;
            (wide >> cut) as u64 | u64::from(wide & ((1 << cut) - 1) != 0)
        } else {
            (wide as u64) << (TOP - top)
        };
        let number = Number {
            negative,
            exponent: exponent + top as i32 - point as i32,
            significand,
        };
        self.pack(number, s)
    }

    /// The outcome of an operation that is not allowed.
    fn reject(self, flags: u32) -> Outcome {
        if flags & UNIMPLEMENTED != 0 {
            Err(flags)
        } else {
            Ok((self.nan, flags))
        }
    }

    fn two(self, a: u64, b: u64) -> Result<(Value, Value), u32> {
        match (self.unpack(a), self.unpack(b)) {
            (Ok(a), Ok(b)) => Ok((a, b)),
            // What signals wins, unless the hardware gives up anyway.
            (Err(a), Err(b)) if (a | b) & UNIMPLEMENTED != 0 => Err(UNIMPLEMENTED),
            (Err(flags), _) | (_, Err(flags)) => Err(flags),
        }
    }

    pub fn add(self, a: u64, b: u64, settings: Settings) -> Outcome {
        let (a, b) = match self.two(a, b) {
            Ok(values) => values,
            Err(flags) => return self.reject(flags),
        };
        let zero = |negative| Ok((self.sign(negative), 0));
        match (a, b) {
            (Value::Infinite(a), Value::Infinite(b)) if a != b => self.reject(INVALID),
            (Value::Infinite(n), _) | (_, Value::Infinite(n)) => {
                Ok((self.sign(n) | self.infinity(), 0))
            }
            (Value::Zero(a), Value::Zero(b)) => zero(if a == b {
                a
            } else {
                settings.rounding == Rounding::Down
            }),
            (Value::Zero(_), Value::Finite(n)) | (Value::Finite(n), Value::Zero(_)) => {
                self.pack(n, settings)
            }
            (Value::Finite(a), Value::Finite(b)) => {
                let (big, small) = if (a.exponent, a.significand) >= (b.exponent, b.significand) {
                    (a, b)
                } else {
                    (b, a)
                };
                let distance = (big.exponent - small.exponent) as u32;
                let whole = u128::from(big.significand) << 63;
                let part = u128::from(small.significand) << 63;
                let moved = if distance > 120 {
                    1
                } else {
                    part >> distance | u128::from(part & ((1 << distance) - 1) != 0)
                };
                let sum = if big.negative == small.negative {
                    whole + moved
                } else {
                    whole - moved
                };
                if sum == 0 {
                    return zero(settings.rounding == Rounding::Down);
                }
                self.pack_wide(big.negative, sum, TOP + 63, big.exponent, settings)
            }
        }
    }

    pub fn subtract(self, a: u64, b: u64, settings: Settings) -> Outcome {
        let b = if self.is_nan(b) {
            b
        } else {
            b ^ self.sign(true)
        };
        self.add(a, b, settings)
    }

    pub fn multiply(self, a: u64, b: u64, settings: Settings) -> Outcome {
        let (a, b) = match self.two(a, b) {
            Ok(values) => values,
            Err(flags) => return self.reject(flags),
        };
        match (a, b) {
            (Value::Infinite(_), Value::Zero(_)) | (Value::Zero(_), Value::Infinite(_)) => {
                self.reject(INVALID)
            }
            (Value::Finite(a), Value::Finite(b)) => {
                let product = u128::from(a.significand) * u128::from(b.significand);
                let exponent = a.exponent + b.exponent;
                self.pack_wide(
                    a.negative != b.negative,
                    product,
                    2 * TOP,
                    exponent,
                    settings,
                )
            }
            (a, b) => {
                let negative = a.is_negative() != b.is_negative();
                let is_infinite =
                    matches!(a, Value::Infinite(_)) || matches!(b, Value::Infinite(_));
                let magnitude = if is_infinite { self.infinity() } else { 0 };
                Ok((self.sign(negative) | magnitude, 0))
            }
        }
    }

    pub fn divide(self, a: u64, b: u64, settings: Settings) -> Outcome {
        let (a, b) = match self.two(a, b) {
            Ok(values) => values,
            Err(flags) => return self.reject(flags),
        };
        let negative = a.is_negative() != b.is_negative();
        match (a, b) {
            (Value::Infinite(_), Value::Infinite(_)) | (Value::Zero(_), Value::Zero(_)) => {
                self.reject(INVALID)
            }
            (Value::Infinite(_), _) => Ok((self.sign(negative) | self.infinity(), 0)),
            (_, Value::Zero(_)) => Ok((self.sign(negative) | self.infinity(), DIVIDE_BY_ZERO)),
            (Value::Zero(_), _) | (_, Value::Infinite(_)) => Ok((self.sign(negative), 0)),
            (Value::Finite(a), Value::Finite(b)) => {
                let dividend = u128::from(a.significand) << 64;
                let divisor = u128::from(b.significand);
                let rest = u128::from(dividend % divisor != 0);
                // One more bit below for the rest.
                let quotient = (dividend / divisor) << 1 | rest;
                self.pack_wide(negative, quotient, 65, a.exponent - b.exponent, settings)
            }
        }
    }

    pub fn square_root(self, a: u64, settings: Settings) -> Outcome {
        let number = match self.unpack(a) {
            Err(flags) => return self.reject(flags),
            Ok(Value::Zero(_) | Value::Infinite(false)) => return Ok((a, 0)),
            Ok(Value::Infinite(true)) => return self.reject(INVALID),
            Ok(Value::Finite(number)) => number,
        };
        if number.negative {
            return self.reject(INVALID);
        }
        // An even exponent, so that it can be halved.
        let odd = number.exponent & 1;
        let square = u128::from(number.significand) << (62 + odd);
        let root = square.isqrt();
        let rest = u128::from(root * root != square);
        let wide = root << 1 | rest;
        self.pack_wide(false, wide, TOP + 1, (number.exponent - odd) / 2, settings)
    }

    /// Takes the sign away or turns it round. Not even that works with every number.
    pub fn with_sign(self, a: u64, absolute: bool) -> Outcome {
        match self.unpack(a) {
            Err(flags) => self.reject(flags),
            Ok(_) if absolute => Ok((a & !self.sign(true), 0)),
            Ok(_) => Ok((a ^ self.sign(true), 0)),
        }
    }

    pub fn convert(self, a: u64, to: Format, settings: Settings) -> Outcome {
        match self.unpack(a) {
            Err(flags) => to.reject(flags),
            Ok(Value::Zero(negative)) => Ok((to.sign(negative), 0)),
            Ok(Value::Infinite(negative)) => Ok((to.sign(negative) | to.infinity(), 0)),
            Ok(Value::Finite(number)) => to.pack(number, settings),
        }
    }

    pub fn from_whole(self, value: i64, settings: Settings) -> Outcome {
        if value == 0 {
            return Ok((0, 0));
        }
        self.pack_wide(value < 0, value.unsigned_abs().into(), 0, 0, settings)
    }

    /// Converts to a signed whole number of `bits` bits.
    pub fn to_whole(self, a: u64, bits: u32, rounding: Rounding) -> Outcome {
        let number = match self.unpack(a) {
            Ok(Value::Finite(number)) => number,
            Ok(Value::Zero(_)) => return Ok((0, 0)),
            _ => return Err(UNIMPLEMENTED),
        };
        // The hardware leaves large 64-bit results to software.
        let largest = if bits == 64 { 53 } else { 32 };
        if number.exponent >= largest {
            return Err(UNIMPLEMENTED);
        }
        let wide = u128::from(number.significand) << 64;
        let cut = (TOP + 64) as i32 - number.exponent;
        let (whole, rest, half) = if cut > 127 {
            (0, 1, 2)
        } else {
            (wide >> cut, wide & ((1 << cut) - 1), 1 << (cut - 1))
        };
        let up = rounding.goes_up(number.negative, whole & 1 != 0, rest, half);
        let magnitude = (whole + u128::from(up)) as i64;
        let value = if number.negative {
            -magnitude
        } else {
            magnitude
        };
        if bits == 32 && i32::try_from(value).is_err() {
            return Err(UNIMPLEMENTED);
        }
        let flags = if rest != 0 { INEXACT } else { 0 };
        Ok((value as u64, flags))
    }

    /// C.cond: bit 0 of the condition is "not comparable", bit 1 "equal", bit 2 "less", and
    /// bit 3 makes numbers that cannot be compared invalid.
    pub fn compare(self, a: u64, b: u64, condition: u32) -> (bool, u32) {
        if self.is_nan(a) || self.is_nan(b) {
            let invalid = condition & 8 != 0 || self.signals(a) || self.signals(b);
            return (condition & 1 != 0, if invalid { INVALID } else { 0 });
        }
        // As whole numbers in the same order.
        let order = |bits: u64| {
            let magnitude = (bits & (self.sign(true) - 1)) as i64;
            if bits & self.sign(true) != 0 {
                -magnitude
            } else {
                magnitude
            }
        };
        let (a, b) = (order(a), order(b));
        (
            condition & 2 != 0 && a == b || condition & 4 != 0 && a < b,
            0,
        )
    }
}

impl Value {
    fn is_negative(self) -> bool {
        match self {
            Self::Zero(negative) | Self::Infinite(negative) => negative,
            Self::Finite(number) => number.negative,
        }
    }
}
