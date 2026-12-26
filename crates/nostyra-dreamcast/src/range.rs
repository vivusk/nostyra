//! What is known about a number in a loop, round after round.

/// How a register or a word in memory behaves in all rounds that are looked at. Numbers are
/// unsigned and wrap around, like those of the processor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    /// The first round is known, and each one adds this to it. Mostly 0.
    Step(u32),
    /// Anything from the first number to the second one, and nothing more is known.
    Range(u32, u32),
    /// The same in all rounds, but for these bits.
    Bits(u32),
}

pub const FIXED: What = What::Step(0);
pub const ANY: What = What::Range(0, u32::MAX);

/// The smallest and the largest number that something can be.
pub type Range = (u32, u32);

impl What {
    pub fn bits(unknown: u32) -> Self {
        if unknown == 0 {
            FIXED
        } else {
            Self::Bits(unknown)
        }
    }

    /// The bits that are not known, if at least it is known which.
    pub fn unknown_bits(self) -> Option<u32> {
        match self {
            FIXED => Some(0),
            Self::Bits(unknown) => Some(unknown),
            _ => None,
        }
    }

    /// `first` is what it is in the first round.
    pub fn range(self, first: u32, rounds: u64) -> Range {
        match self {
            Self::Step(0) => (first, first),
            Self::Step(step) => {
                let last = i128::from(first) + i128::from(step as i32) * i128::from(rounds);
                match u32::try_from(last) {
                    Ok(last) => (first.min(last), first.max(last)),
                    Err(_) => (0, u32::MAX),
                }
            }
            Self::Range(low, high) => (low, high),
            Self::Bits(unknown) => (first & !unknown, first | unknown),
        }
    }
}

fn of(low: i64, high: i64) -> What {
    // Both may have wrapped around, but only as often as each other.
    if low <= high && low >> 32 == high >> 32 {
        What::Range(low as u32, high as u32)
    } else {
        ANY
    }
}

pub fn add(a: Range, b: Range) -> What {
    of(
        i64::from(a.0) + i64::from(b.0),
        i64::from(a.1) + i64::from(b.1),
    )
}

pub fn subtract(a: Range, b: Range) -> What {
    of(
        i64::from(a.0) - i64::from(b.1),
        i64::from(a.1) - i64::from(b.0),
    )
}

/// The upper and the lower half of the product.
pub fn multiply(a: Range, b: Range) -> (What, What) {
    let low = u64::from(a.0) * u64::from(b.0);
    let high = u64::from(a.1) * u64::from(b.1);
    let upper = What::Range((low >> 32) as u32, (high >> 32) as u32);
    let lower = if low >> 32 == high >> 32 {
        What::Range(low as u32, high as u32)
    } else {
        ANY
    };
    (upper, lower)
}

pub fn shift_left(a: Range, by: u32) -> What {
    if u64::from(a.1) << by <= u64::from(u32::MAX) {
        What::Range(a.0 << by, a.1 << by)
    } else {
        ANY
    }
}

pub fn shift_right(a: Range, by: u32) -> What {
    What::Range(a.0 >> by, a.1 >> by)
}

/// So that comparing without a sign gives what comparing with a sign would.
pub fn signed(a: Range) -> Range {
    const SIGN: u32 = 1 << 31;
    if a.0 & SIGN == a.1 & SIGN {
        (a.0 ^ SIGN, a.1 ^ SIGN)
    } else {
        (0, u32::MAX)
    }
}

/// Whether all numbers are the same, or none is, or neither can be said.
pub fn equal(a: Range, b: Range) -> Option<bool> {
    if a.1 < b.0 || b.1 < a.0 {
        Some(false)
    } else if a.0 == a.1 && a == b {
        Some(true)
    } else {
        None
    }
}

pub fn at_least(a: Range, b: Range) -> Option<bool> {
    if a.0 >= b.1 {
        Some(true)
    } else if a.1 < b.0 {
        Some(false)
    } else {
        None
    }
}

/// Everything that either of them can be.
pub fn either(a: Range, b: Range) -> What {
    What::Range(a.0.min(b.0), a.1.max(b.1))
}
