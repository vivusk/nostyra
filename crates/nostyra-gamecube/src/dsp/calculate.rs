//! Calculations with the accumulators and the product.

use super::core::{status, wrap40, Core};

impl Core {
    /// Adds, with flags.
    pub fn sum(&mut self, a: i64, b: i64) -> i64 {
        let c = wrap40(a + b);
        self.flags(c);
        self.carry = a as u64 > c as u64;
        self.overflow = (a ^ c) & (b ^ c) < 0;
        self.note_overflow();
        c
    }

    /// Subtracts, with flags.
    pub fn difference(&mut self, a: i64, b: i64) -> i64 {
        let c = wrap40(a - b);
        self.flags(c);
        self.carry = a as u64 >= c as u64;
        self.overflow = (a ^ b) & (a ^ c) < 0;
        self.note_overflow();
        c
    }

    fn note_overflow(&mut self) {
        if self.overflow {
            self.modes |= status::OVERFLOWED;
        }
    }

    pub fn set_middle(&mut self, d: usize, value: u16) {
        self.put_middle(d, value);
        self.flags_of_middle(d);
    }

    fn set(&mut self, d: usize, value: i64) {
        self.ac[d] = value;
        self.flags(value);
    }

    fn set_product(&mut self, value: i64) {
        self.product = wrap40(value);
        self.product_m2 = 0;
    }

    /// Shifts by a number of seven bits with a sign: to the left when it is positive.
    pub fn shift(&mut self, d: usize, by: u16, keeps_sign: bool) {
        let value = self.ac[d];
        let count = by & 63;
        let shifted = if by & 64 == 0 {
            wrap40(value << count)
        } else if count == 0 {
            value
        } else if keeps_sign {
            value >> (64 - count)
        } else {
            wrap40((value & 0xFF_FFFF_FFFF) >> (64 - count))
        };
        self.set(d, shifted);
    }

    /// A half of the first or the second auxiliary accumulator.
    fn ax_half(&self, n: usize, high: bool) -> i64 {
        i64::from(if high {
            self.ax_high[n]
        } else {
            self.ax_low[n]
        } as i16)
    }

    fn ax(&self, n: usize) -> i64 {
        self.ax_half(n, true) << 16 | i64::from(self.ax_low[n])
    }

    fn doubled(&self, product: i64) -> i64 {
        if self.modes & status::PLAIN == 0 {
            product << 1
        } else {
            product
        }
    }

    /// A half of each auxiliary accumulator. Lower halves may count without a sign: that
    /// makes numbers of 32 bits out of them.
    fn times_mixed(&self, first_high: bool, second_high: bool) -> i64 {
        let part = |n: usize, high: bool| {
            if !high && self.modes & status::UNSIGNED != 0 {
                i64::from(self.ax_low[n])
            } else {
                self.ax_half(n, high)
            }
        };
        self.doubled(part(0, first_high) * part(1, second_high))
    }

    fn times_own(&self, n: usize) -> i64 {
        self.doubled(self.ax_half(n, false) * self.ax_half(n, true))
    }

    fn times_middle(&self, s: usize, t: usize) -> i64 {
        self.doubled(i64::from(self.middle(s) as i16) * self.ax_half(t, true))
    }

    /// Codes that begin with 3.
    #[inline(always)]
    pub fn logic(&mut self, code: u16) {
        let (d, s) = ((code >> 8 & 1) as usize, (code >> 9 & 1) as usize);
        let (mine, other) = (self.middle(d), self.middle(1 - d));
        let high = self.ax_high[s];
        match (code >> 10 & 3, code & 0x80 != 0) {
            (0, false) => self.set_middle(d, mine ^ high),
            (1, false) => self.set_middle(d, mine & high),
            (2, false) => self.set_middle(d, mine | high),
            (3, false) if s == 0 => self.set_middle(d, mine & other),
            (3, false) => self.set_middle(d, mine | other),
            (0, true) if s == 0 => self.set_middle(d, mine ^ other),
            (0, true) => self.set_middle(d, !mine),
            (1, true) => self.shift(d, high, false),
            (2, true) => self.shift(d, high, true),
            (_, _) => self.shift(d, other, s != 0),
        }
    }

    /// The second number of additions, subtractions and moves.
    #[inline(always)]
    fn operand(&self, code: u16) -> i64 {
        let (d, s) = ((code >> 8 & 1) as usize, (code >> 9 & 1) as usize);
        match code >> 9 & 7 {
            0..=3 => self.ax_half(s, code & 0x0400 != 0) << 16,
            4 | 5 => self.ax(s),
            6 => self.ac[1 - d],
            _ => self.product,
        }
    }

    /// Codes that begin with 4 to 15.
    #[inline(always)]
    pub fn calculate(&mut self, code: u16) {
        let d = (code >> 8 & 1) as usize;
        match code >> 12 {
            4 => self.ac[d] = self.sum(self.ac[d], self.operand(code)),
            5 => self.ac[d] = self.difference(self.ac[d], self.operand(code)),
            6 => self.set(d, self.operand(code)),
            7 => {
                let value = self.ac[d];
                self.ac[d] = match code >> 9 & 7 {
                    s @ (0 | 1) => self.sum(value, i64::from(self.ax_low[s as usize])),
                    2 => self.sum(value, 1 << 16),
                    3 => self.sum(value, 1),
                    4 => self.difference(value, 1 << 16),
                    5 => self.difference(value, 1),
                    6 => self.difference(0, value),
                    _ => {
                        let value = wrap40(-self.product);
                        self.flags(value);
                        value
                    }
                };
            }
            8 => self.modes_and_tests(code),
            15 => self.sums_of_products(code, d),
            14 => {
                let (s, t) = ((code >> 9 & 1) as usize, d);
                let by = if code & 0x0800 != 0 {
                    self.times_middle(s, t)
                } else {
                    self.times_mixed(s != 0, t != 0)
                };
                self.set_product(if code & 0x0400 != 0 {
                    self.product - by
                } else {
                    self.product + by
                });
            }
            _ => self.products(code, d),
        }
    }

    /// Codes that begin with 9 to 13: a new product, and what becomes of the old one.
    #[inline(always)]
    fn products(&mut self, code: u16, d: usize) {
        let (s, t) = ((code >> 12 & 1) as usize, (code >> 11 & 1) as usize);
        let kind = code >> 8 & 7;
        if kind == 1 {
            match code >> 13 {
                4 => self.set(t, self.ac[t] >> 16),
                5 if s == 0 => self.set(t, wrap40(self.ac[t].abs())),
                5 => self.flags(self.ac[t]),
                _ => {
                    self.difference(self.ac[t], self.ax_half(s, true) << 16);
                }
            }
            return;
        }
        let product = match code >> 13 {
            4 => self.times_own(t),
            5 => self.times_mixed(s != 0, t != 0),
            _ => self.times_middle(s, t),
        };
        match kind {
            0 => {}
            2 | 3 => self.set(d, self.product & !0xFFFF),
            4 | 5 => self.ac[d] = self.sum(self.ac[d], self.product),
            _ => self.set(d, self.product),
        }
        self.set_product(product);
    }

    #[inline(always)]
    fn modes_and_tests(&mut self, code: u16) {
        match code >> 8 & 15 {
            1 => self.set(0, 0),
            9 => self.set(1, 0),
            2 => {
                self.difference(self.ac[0], self.ac[1]);
            }
            3 => {
                let high = self.ax_half(0, true);
                self.set_product(self.doubled(high * high));
            }
            4 => {
                self.product = 0;
                self.product_m2 = 0x10;
            }
            5 => self.flags(self.product),
            n @ (6 | 7) => self.flags(self.ax_half(n as usize & 1, true) << 16),
            10 => self.modes &= !status::PLAIN,
            11 => self.modes |= status::PLAIN,
            12 => self.modes &= !status::UNSIGNED,
            13 => self.modes |= status::UNSIGNED,
            14 => self.modes &= !status::WIDE,
            15 => self.modes |= status::WIDE,
            _ => {}
        }
    }

    /// Codes that begin with 15.
    #[inline(always)]
    fn sums_of_products(&mut self, code: u16, d: usize) {
        let value = self.ac[d];
        match code >> 9 & 7 {
            0 => self.set(d, wrap40(value << 16)),
            1 => self.set_product(self.product + self.times_own(d)),
            2 => self.set(d, (value & 0xFF_FFFF_FFFF) >> 16),
            3 => self.set_product(self.product - self.times_own(d)),
            s @ (4 | 5) => {
                let high = self.ax_half(s as usize & 1, true) << 16;
                let sum = self.sum(self.product & !0xFFFF, high);
                self.ac[d] = sum;
            }
            // To the nearest whole middle, in doubt to the even one.
            6 => {
                let half = 0x7FFF + (value >> 16 & 1);
                self.set(d, wrap40(value + half) & !0xFFFF);
            }
            _ => self.set(d, self.product & !0xFFFF),
        }
    }
}
