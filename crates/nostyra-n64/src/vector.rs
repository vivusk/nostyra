//! The vector unit of the RSP.
//!
//! Eight lanes of 16 bits, and an accumulator of 48 bits per lane. The accumulator is kept as
//! its upper 32 bits with sign and its lower 16 bits: so every multiplication needs 32-bit
//! numbers only, which the compiler can do four or eight at a time.

pub type Lanes = [u16; 8];
type Wide = [i32; 8];

#[derive(Clone, Copy)]
pub struct VectorUnit {
    pub v: [Lanes; 32],
    pub high: Wide,
    pub low: Lanes,
    /// Flags as masks, 0 or 0xFFFF per lane. VCO: carry and not-equal.
    pub carry: Lanes,
    pub unequal: Lanes,
    /// VCC: the results of comparisons.
    pub less: Lanes,
    pub greater: Lanes,
    /// VCE.
    pub minus_one: Lanes,
    /// Input and output of the divider, and whether half of a long input is there.
    pub divide_in: u16,
    pub divide_out: u16,
    pub divide_long: bool,
}

const NONE: Lanes = [0; 8];

#[inline(always)]
fn each(f: impl Fn(usize) -> u16) -> Lanes {
    std::array::from_fn(f)
}

#[inline(always)]
fn mask(condition: bool) -> u16 {
    if condition {
        0xFFFF
    } else {
        0
    }
}

#[inline(always)]
fn saturate(value: i32) -> u16 {
    value.clamp(-0x8000, 0x7FFF) as u16
}

#[inline(always)]
fn select(condition: u16, yes: u16, no: u16) -> u16 {
    yes & condition | no & !condition
}

/// The lanes of `vt` that an instruction works with, by its element field.
#[inline(always)]
pub fn spread(v: &Lanes, element: u8) -> Lanes {
    match element & 15 {
        0 | 1 => *v,
        2 => [v[0], v[0], v[2], v[2], v[4], v[4], v[6], v[6]],
        3 => [v[1], v[1], v[3], v[3], v[5], v[5], v[7], v[7]],
        4 => [v[0], v[0], v[0], v[0], v[4], v[4], v[4], v[4]],
        5 => [v[1], v[1], v[1], v[1], v[5], v[5], v[5], v[5]],
        6 => [v[2], v[2], v[2], v[2], v[6], v[6], v[6], v[6]],
        7 => [v[3], v[3], v[3], v[3], v[7], v[7], v[7], v[7]],
        lane => [v[usize::from(lane & 7)]; 8],
    }
}

/// How the factors of a multiplication are read: signed or not.
#[inline(always)]
fn product(a: &Lanes, b: &Lanes, signed_a: bool, signed_b: bool) -> Wide {
    std::array::from_fn(|i| {
        let x = if signed_a {
            i32::from(a[i] as i16)
        } else {
            i32::from(a[i])
        };
        let y = if signed_b {
            i32::from(b[i] as i16)
        } else {
            i32::from(b[i])
        };
        x.wrapping_mul(y)
    })
}

impl VectorUnit {
    pub fn new() -> Self {
        Self {
            v: [NONE; 32],
            high: [0; 8],
            low: NONE,
            carry: NONE,
            unequal: NONE,
            less: NONE,
            greater: NONE,
            minus_one: NONE,
            divide_in: 0,
            divide_out: 0,
            divide_long: false,
        }
    }

    /// The accumulator becomes, or grows by, `high * 2^16 + low`.
    #[inline(always)]
    fn accumulate(&mut self, add: bool, high: Wide, low: Wide) {
        if add {
            let sum: Wide = std::array::from_fn(|i| i32::from(self.low[i]) + low[i]);
            self.high = std::array::from_fn(|i| {
                self.high[i]
                    .wrapping_add(high[i])
                    .wrapping_add(sum[i] >> 16)
            });
            self.low = each(|i| sum[i] as u16);
        } else {
            self.high = std::array::from_fn(|i| high[i].wrapping_add(low[i] >> 16));
            self.low = each(|i| low[i] as u16);
        }
    }

    #[inline(always)]
    fn middle(&self) -> Lanes {
        each(|i| saturate(self.high[i]))
    }

    #[inline(always)]
    fn middle_unsigned(&self) -> Lanes {
        each(|i| {
            let value = self.high[i];
            if value < 0 {
                0
            } else if value > 0x7FFF {
                0xFFFF
            } else {
                value as u16
            }
        })
    }

    /// The lower part, unless the accumulator is outside of 32 bits.
    #[inline(always)]
    fn lower(&self) -> Lanes {
        each(|i| {
            let value = self.high[i];
            if value < -0x8000 {
                0
            } else if value > 0x7FFF {
                0xFFFF
            } else {
                self.low[i]
            }
        })
    }

    /// VMULF, VMULU, VMACF, VMACU: fractions, so the product counts twice.
    #[inline(always)]
    pub fn multiply_fractions(&mut self, a: &Lanes, b: &Lanes, add: bool, unsigned: bool) -> Lanes {
        let p = product(a, b, true, true);
        let round = if add { 0 } else { 0x8000 };
        let high = std::array::from_fn(|i| p[i] >> 15);
        let low = std::array::from_fn(|i| (p[i] << 1 & 0xFFFF) + round);
        self.accumulate(add, high, low);
        if unsigned {
            self.middle_unsigned()
        } else {
            self.middle()
        }
    }

    /// VMUDL, VMADL
    #[inline(always)]
    pub fn multiply_low(&mut self, a: &Lanes, b: &Lanes, add: bool) -> Lanes {
        let low = std::array::from_fn(|i| ((u32::from(a[i]) * u32::from(b[i])) >> 16) as i32);
        self.accumulate(add, [0; 8], low);
        self.lower()
    }

    /// VMUDM, VMADM
    #[inline(always)]
    pub fn multiply_mid(&mut self, a: &Lanes, b: &Lanes, add: bool) -> Lanes {
        let p = product(a, b, true, false);
        self.accumulate(add, p.map(|p| p >> 16), p.map(|p| p & 0xFFFF));
        self.middle()
    }

    /// VMUDN, VMADN
    #[inline(always)]
    pub fn multiply_mid_low(&mut self, a: &Lanes, b: &Lanes, add: bool) -> Lanes {
        let p = product(a, b, false, true);
        self.accumulate(add, p.map(|p| p >> 16), p.map(|p| p & 0xFFFF));
        self.lower()
    }

    /// VMUDH, VMADH
    #[inline(always)]
    pub fn multiply_high(&mut self, a: &Lanes, b: &Lanes, add: bool) -> Lanes {
        let p = product(a, b, true, true);
        if add {
            self.high = std::array::from_fn(|i| self.high[i].wrapping_add(p[i]));
        } else {
            self.high = p;
            self.low = NONE;
        }
        self.middle()
    }

    /// VRNDN, VRNDP: adds if the accumulator has the right sign.
    pub fn round(&mut self, b: &Lanes, shift: bool, positive: bool) -> Lanes {
        for (i, b) in b.iter().enumerate() {
            if (self.high[i] >= 0) == positive {
                let value = i64::from(*b as i16) << if shift { 16 } else { 0 };
                let sum = (i64::from(self.high[i]) << 16 | i64::from(self.low[i])) + value;
                self.high[i] = (sum >> 16) as i32;
                self.low[i] = sum as u16;
            }
        }
        self.middle()
    }

    /// VMULQ
    pub fn multiply_quantised(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        let p = product(a, b, true, true).map(|p| if p < 0 { p + 31 } else { p });
        self.high = p;
        self.low = NONE;
        p.map(|p| saturate(p >> 1) & !15)
    }

    /// VMACQ
    pub fn go_on_quantised(&mut self) -> Lanes {
        for high in &mut self.high {
            if *high & 32 == 0 {
                *high += match *high {
                    ..=-33 => 32,
                    32.. => -32,
                    _ => 0,
                };
            }
        }
        self.high.map(|high| saturate(high >> 1) & !15)
    }

    #[inline(always)]
    pub fn add(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        // The carry mask is -1 where there is one.
        let sum: Wide = std::array::from_fn(|i| {
            i32::from(a[i] as i16) + i32::from(b[i] as i16) - i32::from(self.carry[i] as i16)
        });
        self.low = each(|i| sum[i] as u16);
        self.carry = NONE;
        self.unequal = NONE;
        each(|i| saturate(sum[i]))
    }

    #[inline(always)]
    pub fn subtract(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        let sum: Wide = std::array::from_fn(|i| {
            i32::from(a[i] as i16) - i32::from(b[i] as i16) + i32::from(self.carry[i] as i16)
        });
        self.low = each(|i| sum[i] as u16);
        self.carry = NONE;
        self.unequal = NONE;
        each(|i| saturate(sum[i]))
    }

    #[inline(always)]
    pub fn add_with_carry(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        self.low = each(|i| a[i].wrapping_add(b[i]));
        self.carry = each(|i| mask(self.low[i] < a[i]));
        self.unequal = NONE;
        self.low
    }

    #[inline(always)]
    pub fn subtract_with_carry(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        self.low = each(|i| a[i].wrapping_sub(b[i]));
        self.carry = each(|i| mask(a[i] < b[i]));
        self.unequal = each(|i| mask(a[i] != b[i]));
        self.low
    }

    pub fn absolute(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        let mut result = NONE;
        for i in 0..8 {
            let value = b[i];
            (self.low[i], result[i]) = match (a[i] as i16).signum() {
                -1 if value == 0x8000 => (0x8000, 0x7FFF),
                -1 => (value.wrapping_neg(), value.wrapping_neg()),
                0 => (0, 0),
                _ => (value, value),
            };
        }
        result
    }

    /// VAND, VNAND, VOR, VNOR, VXOR, VNXOR
    #[inline(always)]
    pub fn logic(&mut self, a: &Lanes, b: &Lanes, f: impl Fn(u16, u16) -> u16) -> Lanes {
        self.low = each(|i| f(a[i], b[i]));
        self.low
    }

    pub fn accumulator_part(&self, element: u8) -> Lanes {
        match element {
            8 => each(|i| (self.high[i] >> 16) as u16),
            9 => each(|i| self.high[i] as u16),
            10 => self.low,
            _ => NONE,
        }
    }

    /// Ends a comparison: the lanes of `a` where the condition holds.
    #[inline(always)]
    fn choose(&mut self, condition: Lanes, a: &Lanes, b: &Lanes) -> Lanes {
        self.less = condition;
        self.greater = NONE;
        self.carry = NONE;
        self.unequal = NONE;
        self.low = each(|i| select(condition[i], a[i], b[i]));
        self.low
    }

    #[inline(always)]
    pub fn less_than(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        let condition = each(|i| {
            mask((a[i] as i16) < b[i] as i16) | mask(a[i] == b[i]) & self.unequal[i] & self.carry[i]
        });
        self.choose(condition, a, b)
    }

    #[inline(always)]
    pub fn equal(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        let condition = each(|i| mask(a[i] == b[i]) & !self.unequal[i]);
        self.choose(condition, a, b)
    }

    #[inline(always)]
    pub fn not_equal(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        let condition = each(|i| mask(a[i] != b[i]) | self.unequal[i]);
        self.choose(condition, a, b)
    }

    #[inline(always)]
    pub fn greater_or_equal(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        let condition = each(|i| {
            mask(a[i] as i16 > b[i] as i16)
                | mask(a[i] == b[i]) & !(self.unequal[i] & self.carry[i])
        });
        self.choose(condition, a, b)
    }

    #[inline(always)]
    pub fn merge(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        self.low = each(|i| select(self.less[i], a[i], b[i]));
        self.carry = NONE;
        self.unequal = NONE;
        self.low
    }

    /// VCH: compares with a bound and its negative, the upper halves.
    #[inline(always)]
    pub fn clip_high(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        for i in 0..8 {
            let (x, y) = (a[i] as i16, b[i] as i16);
            let differs = mask(x ^ y < 0);
            let sum = x.wrapping_add(y);
            let difference = i32::from(x) - i32::from(y);
            let negative_bound = mask(y < 0);
            let below = mask(i32::from(x) + i32::from(y) <= 0);
            let above = mask(difference >= 0);
            self.less[i] = select(differs, below, negative_bound);
            self.greater[i] = select(differs, negative_bound, above);
            self.minus_one[i] = differs & mask(sum == -1);
            let equal = select(differs, mask(sum == 0), mask(x == y));
            self.unequal[i] = !equal & mask(x != !y);
            self.carry[i] = differs;
            let bound = select(differs, b[i].wrapping_neg(), b[i]);
            let clip = select(differs, self.less[i], self.greater[i]);
            self.low[i] = select(clip, bound, a[i]);
        }
        self.low
    }

    /// VCL: goes on with the lower halves.
    #[inline(always)]
    pub fn clip_low(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        for i in 0..8 {
            let differs = self.carry[i];
            let sum = u32::from(a[i]) + u32::from(b[i]);
            let is_zero = mask(sum as u16 == 0);
            let no_carry = mask(sum <= 0xFFFF);
            let below = select(self.minus_one[i], is_zero | no_carry, is_zero & no_carry);
            let above = mask(a[i] >= b[i]);
            let open = !self.unequal[i];
            self.less[i] = select(differs & open, below, self.less[i]);
            self.greater[i] = select(!differs & open, above, self.greater[i]);
            let bound = select(differs, b[i].wrapping_neg(), b[i]);
            let clip = select(differs, self.less[i], self.greater[i]);
            self.low[i] = select(clip, bound, a[i]);
        }
        self.carry = NONE;
        self.unequal = NONE;
        self.minus_one = NONE;
        self.low
    }

    /// VCR: the same against a power of two less one.
    pub fn clip_ones(&mut self, a: &Lanes, b: &Lanes) -> Lanes {
        for i in 0..8 {
            let (x, y) = (a[i] as i16, b[i] as i16);
            let differs = mask(x ^ y < 0);
            let negative_bound = mask(y < 0);
            let below = mask(i32::from(x) + i32::from(y) < 0);
            self.less[i] = select(differs, below, negative_bound);
            self.greater[i] = select(differs, negative_bound, mask(x >= y));
            let bound = b[i] ^ differs;
            let clip = select(differs, self.less[i], self.greater[i]);
            self.low[i] = select(clip, bound, a[i]);
        }
        self.carry = NONE;
        self.unequal = NONE;
        self.minus_one = NONE;
        self.low
    }

    /// VCO, VCC or VCE as the scalar unit sees them.
    pub fn control(&self, register: u8) -> u16 {
        let bits = |lanes: &Lanes| (0..8).fold(0, |bits, lane| bits | (lanes[lane] & 1) << lane);
        match register & 3 {
            0 => bits(&self.carry) | bits(&self.unequal) << 8,
            1 => bits(&self.less) | bits(&self.greater) << 8,
            _ => bits(&self.minus_one),
        }
    }

    pub fn set_control(&mut self, register: u8, value: u16) {
        let lanes = |bits: u16| each(|lane| mask(bits >> lane & 1 != 0));
        match register & 3 {
            0 => (self.carry, self.unequal) = (lanes(value), lanes(value >> 8)),
            1 => (self.less, self.greater) = (lanes(value), lanes(value >> 8)),
            _ => self.minus_one = lanes(value),
        }
    }
}

nostyra_core_kit::state_fields!(VectorUnit: v, high, low, carry, unequal, less, greater, minus_one,
    divide_in, divide_out, divide_long);

/// The tables of the divider, calculated.
pub struct DivideTables {
    reciprocal: [u16; 512],
    root: [u16; 512],
}

impl DivideTables {
    pub fn new() -> Self {
        let reciprocal = std::array::from_fn(|i| {
            if i == 0 {
                0xFFFF
            } else {
                ((((1u64 << 34) / (i as u64 | 512)) + 1) >> 8) as u16
            }
        });
        let root = std::array::from_fn(|i| {
            // Even and odd exponents take turns.
            let input = (i as u64 | 512) >> (i & 1);
            // The largest b with input * b^2 < 2^44.
            let mut b = ((1u64 << 44) / input).isqrt();
            while input * b * b >= 1 << 44 {
                b -= 1;
            }
            (b >> 1) as u16
        });
        Self { reciprocal, root }
    }

    /// The reciprocal, or that of the square root, of a number with 32 bits.
    pub fn divide(&self, input: i32, root: bool) -> i32 {
        if input == 0 {
            return 0x7FFF_FFFF;
        }
        if input == -0x8000 {
            return -0x1_0000;
        }
        let sign = input >> 31;
        let mut magnitude = (input ^ sign) as u32;
        if input > -0x8000 {
            magnitude = magnitude.wrapping_sub(sign as u32);
        }
        let shift = magnitude.leading_zeros();
        let index = ((u64::from(magnitude) << shift & 0x7FC0_0000) >> 22) as usize;
        let result = if root {
            let entry = self.root[index & 0x1FE | shift as usize & 1];
            (0x1_0000 | u32::from(entry)) << 14 >> ((31 - shift) >> 1)
        } else {
            (0x1_0000 | u32::from(self.reciprocal[index])) << 14 >> (31 - shift)
        };
        result as i32 ^ sign
    }
}
