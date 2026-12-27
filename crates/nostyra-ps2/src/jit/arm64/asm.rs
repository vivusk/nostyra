//! Writes AArch64 instructions. Encodings from the Arm architecture manual. Grown out of
//! the one of the GameCube core.

use super::stubs::WEIGHTS_AT;
use super::unit_stubs::CLIP_WEIGHTS_AT;
use crate::jit::translate::names::{Cond, Hole, Lanes, Reg, RAM, SP, ZR};

#[derive(Default)]
pub struct Asm {
    pub code: Vec<u32>,
    /// Where the code will lie, from the start of the code memory.
    pub base: usize,
}

/// `value` as an immediate of the logical instructions on 32 bits: a turned run of ones.
pub fn logical(value: u32) -> Option<u32> {
    let ones = value.count_ones();
    if ones == 0 || ones == 32 {
        return None;
    }
    let run = (1u32 << ones) - 1;
    (0..32)
        .find(|&turn| run.rotate_right(turn) == value)
        .map(|turn| turn << 16 | (ones - 1) << 10)
}

/// The same on 64 bits.
fn logical_x(value: u64) -> Option<u32> {
    let ones = value.count_ones();
    if ones == 0 || ones == 64 {
        return None;
    }
    let run = u64::MAX >> (64 - ones);
    (0..64)
        .find(|&turn| run.rotate_right(turn) == value)
        .map(|turn| 1 << 22 | turn << 16 | (ones - 1) << 10)
}

macro_rules! three {
    ($($name:ident $base:literal)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, m: Reg) {
            self.put($base | m << 16 | n << 5 | d);
        })*
    };
}
macro_rules! two {
    ($($name:ident $base:literal)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg) {
            self.put($base | n << 5 | d);
        })*
    };
}
/// The same with the size of the parts.
macro_rules! lanes_three {
    ($($name:ident $base:literal)*) => {
        $(pub fn $name(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
            self.put($base | (lanes as u32) << 22 | m << 16 | n << 5 | d);
        })*
    };
}
/// Loads and stores at a register plus a constant number of `$size`-byte units.
macro_rules! offset {
    ($($name:ident $base:literal $size:literal)*) => {
        $(pub fn $name(&mut self, t: Reg, n: Reg, at: usize) {
            debug_assert!(at.is_multiple_of($size) && at / $size < 4096);
            self.put($base | (at as u32 / $size) << 10 | n << 5 | t);
        })*
    };
}
macro_rules! pair {
    ($($name:ident $base:literal $size:literal)*) => {
        $(pub fn $name(&mut self, t: Reg, u: Reg, n: Reg, at: i32) {
            self.put($base | ((at / $size) as u32 & 0x7F) << 15 | u << 10 | n << 5 | t);
        })*
    };
}

#[allow(dead_code)]
impl Asm {
    pub fn new(base: usize) -> Self {
        Self {
            code: Vec::new(),
            base,
        }
    }

    pub fn put(&mut self, word: u32) {
        self.code.push(word);
    }

    pub fn here(&self) -> usize {
        self.code.len()
    }

    pub fn fcmp(&mut self, n: Reg, m: Reg) {
        self.fcmp_s(0, n, m);
    }

    three! {
        add 0x0B00_0000 sub 0x4B00_0000 subs 0x6B00_0000 and 0x0A00_0000 orr 0x2A00_0000
        eor 0x4A00_0000 orn 0x2A20_0000
        add_x 0x8B00_0000 sub_x 0xCB00_0000 subs_x 0xEB00_0000 and_x 0x8A00_0000
        orr_x 0xAA00_0000 orn_x 0xAA20_0000 eor_x 0xCA00_0000 bic_x 0x8A20_0000
        lsl 0x1AC0_2000 lsr 0x1AC0_2400 asr 0x1AC0_2800
        lsl_x 0x9AC0_2000 lsr_x 0x9AC0_2400 asr_x 0x9AC0_2800
        smull 0x9B20_7C00 umull 0x9BA0_7C00 sdiv 0x1AC0_0C00 udiv 0x1AC0_0800
        ldrb_at 0x3860_6800 ldrsb_at 0x38A0_6800 ldrh_at 0x7860_6800 ldrsh_at 0x78A0_6800
        ldr_at 0xB860_6800 ldrsw_at 0xB8A0_6800 ldr_x_at 0xF860_6800 ldr_q_at 0x3CE0_6800
        ldr_s_at 0xBC60_6800
        strb_at 0x3820_6800 strh_at 0x7820_6800 str_at 0xB820_6800 str_x_at 0xF820_6800
        str_d_at 0xFC20_6800 str_q_at 0x3CA0_6800 str_s_at 0xBC20_6800
        ldr_words 0xB860_7800
        and_q 0x4E20_1C00 orr_q 0x4EA0_1C00 eor_q 0x6E20_1C00 bic_q 0x4E60_1C00
        bsl 0x6E60_1C00 bit 0x6EA0_1C00 bif 0x6EE0_1C00
        fadd 0x4E20_D400 fsub 0x4EA0_D400 fmul 0x6E20_DC00
        fadd_s 0x1E20_2800 fsub_s 0x1E20_3800 fmul_s 0x1E20_0800 fdiv_s 0x1E20_1800
        tbl 0x4E00_0000 tbl_two 0x4E00_2000
        fmax 0x4E20_F400 fmin 0x4EA0_F400 fmax_s 0x1E20_4800 fmin_s 0x1E20_5800
        fcmp_s 0x1E20_2000 fcmgt 0x6EA0_E400 facgt 0x6EA0_EC00
        smull_h 0x0E60_C000 smull2_h 0x4E60_C000 smull_s 0x0EA0_C000
    }
    two! {
        clz 0x5AC0_1000 cls 0x5AC0_1400 sxtw 0x9340_7C00 sxth 0x9340_3C00 sxtb 0x9340_1C00
        uxth 0x5300_3C00
        fmov_w_s 0x1E26_0000 fmov_s_w 0x1E27_0000 fmov_x_d 0x9E66_0000 fmov_d_x 0x9E67_0000
        fmov_s 0x1E20_4000 fsqrt_s 0x1E21_C000
        not_q 0x6E20_5800 dup_w 0x4E04_0C00 addv 0x4EB1_B800
        fcvtzs 0x4EA1_B800 scvtf 0x4E21_D800 fcmeq_zero 0x4EA0_D800 rev64 0x4EA0_0800
        fabs_s 0x1E20_C000 fneg_s 0x1E21_4000 fabs 0x4EA0_F800
        fcvtzs_s 0x5EA1_B800 scvtf_s 0x5E21_D800 cmeq_zero 0x4EA0_9800
        umov_x_low 0x4E08_3C00 umov_x_high 0x4E18_3C00
    }
    lanes_three! {
        vadd 0x4E20_8400 vsub 0x6E20_8400 cmgt 0x4E20_3400 cmeq 0x6E20_8C00
        smax 0x4E20_6400 smin 0x4E20_6C00 umin 0x6E20_6C00
        sqadd 0x4E20_0C00 sqsub 0x4E20_2C00 uqadd 0x6E20_0C00 uqsub 0x6E20_2C00
        zip1 0x4E00_3800 zip2 0x4E00_7800 uzp1 0x4E00_1800 uzp2 0x4E00_5800
        trn1 0x4E00_2800 trn2 0x4E00_6800
    }
    offset! {
        ldr 0xB940_0000 4 str 0xB900_0000 4 ldr_x 0xF940_0000 8 str_x 0xF900_0000 8
        ldrb 0x3940_0000 1 strb 0x3900_0000 1 ldrh 0x7940_0000 2 strh 0x7900_0000 2
        ldrsw 0xB980_0000 4
        ldr_q 0x3DC0_0000 16 str_q 0x3D80_0000 16 ldr_s 0xBD40_0000 4 str_s 0xBD00_0000 4
    }
    pair! {
        stp_x 0xA900_0000 8 ldp_x 0xA940_0000 8 stp_q 0xAD00_0000 16 ldp_q 0xAD40_0000 16
        stp_d 0x6D00_0000 8 ldp_d 0x6D40_0000 8 stp 0x2900_0000 4 ldp 0x2940_0000 4
    }

    pub fn mov(&mut self, d: Reg, n: Reg) {
        self.orr(d, ZR, n);
    }

    pub fn mov_x(&mut self, d: Reg, n: Reg) {
        if d != n {
            self.orr_x(d, ZR, n);
        }
    }

    pub fn mov_q(&mut self, d: Reg, n: Reg) {
        if d != n {
            self.orr_q(d, n, n);
        }
    }

    pub fn zero_q(&mut self, d: Reg) {
        self.put(0x6F00_E400 | d);
    }

    /// A constant into a register of 32 bits; the upper half becomes zero.
    pub fn set(&mut self, d: Reg, value: u32) {
        let (low, high) = (value & 0xFFFF, value >> 16);
        if high == 0 {
            self.put(0x5280_0000 | low << 5 | d);
        } else if low == 0 {
            self.put(0x52A0_0000 | high << 5 | d);
        } else if high == 0xFFFF {
            self.put(0x1280_0000 | (!low & 0xFFFF) << 5 | d);
        } else {
            self.put(0x5280_0000 | low << 5 | d);
            self.put(0x72A0_0000 | high << 5 | d);
        }
    }

    pub fn set_x(&mut self, d: Reg, value: u64) {
        if value >> 32 == 0 {
            return self.set(d, value as u32);
        }
        // Begin with whichever of zeros and ones there is more of.
        let part = |half: u32| (value >> (16 * half)) as u32 & 0xFFFF;
        let ones = (0..4).filter(|half| part(*half) == 0xFFFF).count();
        let zeros = (0..4).filter(|half| part(*half) == 0).count();
        let (base, usual) = if ones > zeros {
            (0x9280_0000, 0xFFFF)
        } else {
            (0xD280_0000, 0)
        };
        let mut begun = false;
        for half in 0..4 {
            if part(half) == usual {
                continue;
            }
            if begun {
                self.put(0xF280_0000 | half << 21 | part(half) << 5 | d);
            } else {
                self.put(base | half << 21 | (part(half) ^ usual) << 5 | d);
                begun = true;
            }
        }
        if !begun {
            self.put(base | d);
        }
    }

    fn immediate(&mut self, base: u32, d: Reg, n: Reg, value: u32) {
        debug_assert!(value < 4096);
        self.put(base | value << 10 | n << 5 | d);
    }

    /// `d = n + value` on 32 bits; `spare` holds a large constant for a moment.
    pub fn add_const(&mut self, d: Reg, n: Reg, value: u32, spare: Reg) {
        let less = value.wrapping_neg();
        match (value, less) {
            (0, _) => self.mov(d, n),
            _ if n == ZR => self.set(d, value),
            (v, _) if v < 4096 => self.immediate(0x1100_0000, d, n, v),
            (_, v) if v < 4096 => self.immediate(0x5100_0000, d, n, v),
            _ => {
                self.set(spare, value);
                self.add(d, n, spare);
            }
        }
    }

    /// The same on 64 bits with a signed constant.
    pub fn add_x_const(&mut self, d: Reg, n: Reg, value: i64, spare: Reg) {
        match value {
            0 => self.mov_x(d, n),
            _ if n == ZR => self.set_x(d, value as u64),
            1..4096 => self.immediate(0x9100_0000, d, n, value as u32),
            -4095..=-1 => self.immediate(0xD100_0000, d, n, -value as u32),
            _ => {
                self.set_x(spare, value as u64);
                self.add_x(d, n, spare);
            }
        }
    }

    pub fn add_sp(&mut self, value: i32) {
        if value >= 0 {
            self.immediate(0x9100_0000, SP, SP, value as u32);
        } else {
            self.immediate(0xD100_0000, SP, SP, -value as u32);
        }
    }

    pub fn subs_const(&mut self, d: Reg, n: Reg, value: u32) {
        self.immediate(0x7100_0000, d, n, value);
    }

    pub fn cmp(&mut self, n: Reg, m: Reg) {
        self.subs(ZR, n, m);
    }

    pub fn cmp_x(&mut self, n: Reg, m: Reg) {
        self.subs_x(ZR, n, m);
    }

    /// Compares 64 bits with zero; any register, also the one that is always zero.
    pub fn cmp_x_zero(&mut self, n: Reg) {
        self.subs_x(ZR, n, ZR);
    }

    pub fn cmp_const(&mut self, n: Reg, value: u32, spare: Reg) {
        if value < 4096 {
            self.immediate(0x7100_0000, ZR, n, value);
        } else if value & 0xFFF == 0 && value >> 24 == 0 {
            self.immediate(0x7140_0000, ZR, n, value >> 12);
        } else {
            self.set(spare, value);
            self.cmp(n, spare);
        }
    }

    pub fn cmp_x_const(&mut self, n: Reg, value: i64, spare: Reg) {
        match value {
            0..4096 => self.immediate(0xF100_0000, ZR, n, value as u32),
            -4095..=-1 => self.immediate(0xB100_0000, ZR, n, -value as u32),
            _ => {
                self.set_x(spare, value as u64);
                self.cmp_x(n, spare);
            }
        }
    }

    pub fn and_const(&mut self, d: Reg, n: Reg, value: u32, spare: Reg) {
        match (value, logical(value)) {
            (0, _) => self.set(d, 0),
            (u32::MAX, _) => self.mov(d, n),
            (_, Some(field)) => self.put(0x1200_0000 | field | n << 5 | d),
            _ => {
                self.set(spare, value);
                self.and(d, n, spare);
            }
        }
    }

    pub fn orr_x_const(&mut self, d: Reg, n: Reg, value: u64, spare: Reg) {
        match (value, logical_x(value)) {
            (0, _) => self.mov_x(d, n),
            (_, Some(field)) => self.put(0xB200_0000 | field | n << 5 | d),
            _ => {
                self.set_x(spare, value);
                self.orr_x(d, n, spare);
            }
        }
    }

    pub fn eor_x_const(&mut self, d: Reg, n: Reg, value: u64, spare: Reg) {
        match (value, logical_x(value)) {
            (0, _) => self.mov_x(d, n),
            (_, Some(field)) => self.put(0xD200_0000 | field | n << 5 | d),
            _ => {
                self.set_x(spare, value);
                self.eor_x(d, n, spare);
            }
        }
    }

    /// `n & value` into the flags only; `value` must be a turned run of ones.
    pub fn test_run(&mut self, n: Reg, value: u32) {
        let field = logical(value).unwrap_or(0);
        self.put(0x7200_0000 | field | n << 5 | ZR);
    }

    /// Bits `from..from + width` of `n`, moved down.
    pub fn ubfx(&mut self, d: Reg, n: Reg, from: u32, width: u32) {
        self.put(0x5300_0000 | from << 16 | (from + width - 1) << 10 | n << 5 | d);
    }

    /// Bits `0..width` of `n`, moved up to `to`; everything else is zero.
    pub fn ubfiz(&mut self, d: Reg, n: Reg, to: u32, width: u32) {
        self.put(0x5300_0000 | ((32 - to) & 31) << 16 | (width - 1) << 10 | n << 5 | d);
    }

    pub fn lsl_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x5300_0000 | ((32 - by) & 31) << 16 | (31 - by) << 10 | n << 5 | d);
    }

    pub fn lsr_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x5300_7C00 | by << 16 | n << 5 | d);
    }

    pub fn asr_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x1300_7C00 | by << 16 | n << 5 | d);
    }

    pub fn lsl_x_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0xD340_0000 | ((64 - by) & 63) << 16 | (63 - by) << 10 | n << 5 | d);
    }

    pub fn lsr_x_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0xD340_FC00 | by << 16 | n << 5 | d);
    }

    pub fn asr_x_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x9340_FC00 | by << 16 | n << 5 | d);
    }

    /// The lowest `width` bits of `n` go into `d` at bit `to`.
    pub fn bfi(&mut self, d: Reg, n: Reg, to: u32, width: u32) {
        self.put(0x3300_0000 | ((32 - to) & 31) << 16 | (width - 1) << 10 | n << 5 | d);
    }

    /// `d = a - n * m` on 32 bits.
    pub fn msub(&mut self, d: Reg, n: Reg, m: Reg, a: Reg) {
        self.put(0x1B00_8000 | m << 16 | a << 10 | n << 5 | d);
    }

    pub fn csel(&mut self, d: Reg, n: Reg, m: Reg, cond: Cond) {
        self.put(0x1A80_0000 | m << 16 | (cond as u32) << 12 | n << 5 | d);
    }

    pub fn csel_x(&mut self, d: Reg, n: Reg, m: Reg, cond: Cond) {
        self.put(0x9A80_0000 | m << 16 | (cond as u32) << 12 | n << 5 | d);
    }

    pub fn cset(&mut self, d: Reg, cond: Cond) {
        self.put(0x1A9F_07E0 | (cond.not() as u32) << 12 | d);
    }

    /// One word from memory into all four.
    pub fn neg_words(&mut self, d: Reg, n: Reg) {
        self.put(0x6EA0_F800 | n << 5 | d);
    }

    pub fn fcmp_zero(&mut self, n: Reg) {
        self.put(0x1E20_2008 | n << 5);
    }

    /// `d = n | m << by` on 64 bits.
    pub fn orr_x_shifted(&mut self, d: Reg, n: Reg, m: Reg, by: u32) {
        self.put(0xAA00_0000 | m << 16 | by << 10 | n << 5 | d);
    }

    /// One bit of a register of 32 bits is set.
    pub fn orr_run(&mut self, d: Reg, n: Reg, value: u32) {
        self.put(0x3200_0000 | logical(value).unwrap_or(0) | n << 5 | d);
    }

    // Moves of `1 << size` bytes of main memory, `at` from its start.

    pub fn load(&mut self, size: usize, to: Reg, at: Reg) {
        match size {
            0 => self.ldrb_at(to, RAM, at),
            1 => self.ldrh_at(to, RAM, at),
            2 => self.ldr_at(to, RAM, at),
            3 => self.ldr_x_at(to, RAM, at),
            _ => self.ldr_q_at(to, RAM, at),
        }
    }

    pub fn store(&mut self, size: usize, from: Reg, at: Reg) {
        match size {
            0 => self.strb_at(from, RAM, at),
            1 => self.strh_at(from, RAM, at),
            2 => self.str_at(from, RAM, at),
            3 => self.str_x_at(from, RAM, at),
            _ => self.str_q_at(from, RAM, at),
        }
    }

    // Vectors.

    /// Shifts by a constant: to the left, to the right with zeros or with the sign.
    pub fn shl(&mut self, lanes: Lanes, d: Reg, n: Reg, by: u32) {
        let size = 8 << lanes as u32;
        self.put(0x4F00_5400 | (size + by) << 16 | n << 5 | d);
    }

    pub fn ushr(&mut self, lanes: Lanes, d: Reg, n: Reg, by: u32) {
        let size = 8 << lanes as u32;
        self.put(0x6F00_0400 | (size * 2 - by) << 16 | n << 5 | d);
    }

    pub fn sshr(&mut self, lanes: Lanes, d: Reg, n: Reg, by: u32) {
        let size = 8 << lanes as u32;
        self.put(0x4F00_0400 | (size * 2 - by) << 16 | n << 5 | d);
    }

    pub fn sqabs(&mut self, lanes: Lanes, d: Reg, n: Reg) {
        self.put(0x4E20_7800 | (lanes as u32) << 22 | n << 5 | d);
    }

    /// Integers to numbers, divided by two to the power of `by`; and back.
    pub fn scvtf_by(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x4F00_E400 | (64 - by) << 16 | n << 5 | d);
    }

    pub fn fcvtzs_by(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x4F00_FC00 | (64 - by) << 16 | n << 5 | d);
    }

    /// Word `i` of `n` into all words.
    pub fn dup(&mut self, d: Reg, n: Reg, i: u32) {
        self.put(0x4E04_0400 | i << 19 | n << 5 | d);
    }

    /// Word `j` of `n` into word `i` of `d`.
    pub fn ins(&mut self, d: Reg, i: u32, n: Reg, j: u32) {
        self.put(0x6E04_0400 | i << 19 | j << 13 | n << 5 | d);
    }

    pub fn ins_w(&mut self, d: Reg, i: u32, n: Reg) {
        self.put(0x4E04_1C00 | i << 19 | n << 5 | d);
    }

    pub fn umov(&mut self, d: Reg, n: Reg, i: u32) {
        self.put(0x0E04_3C00 | i << 19 | n << 5 | d);
    }

    pub fn ins_x(&mut self, d: Reg, i: u32, n: Reg) {
        self.put(0x4E08_1C00 | i << 20 | n << 5 | d);
    }

    /// Half `j` of `n` into half `i` of `d`.
    pub fn ins_d(&mut self, d: Reg, i: u32, n: Reg, j: u32) {
        self.put(0x6E08_0400 | i << 20 | j << 14 | n << 5 | d);
    }

    /// Sixteen bytes from byte `from` of `n` on, continued by `m`.
    pub fn ext(&mut self, d: Reg, n: Reg, m: Reg, from: u32) {
        self.put(0x6E00_0000 | m << 16 | from << 11 | n << 5 | d);
    }

    /// The four halves of each part turned around.
    pub fn rev_halves(&mut self, d: Reg, n: Reg) {
        self.put(0x4E60_0800 | n << 5 | d);
    }

    /// The words of both, held to 16 bits with a sign.
    pub fn narrow_words(&mut self, d: Reg, low: Reg, high: Reg) {
        self.put(0x0E61_4800 | low << 5 | d);
        self.put(0x4E61_4800 | high << 5 | d);
    }

    /// Sixteen bytes from byte `by` on of `low` and `high` side by side. Vector registers 0
    /// to 3 and register 0 are used.
    pub fn funnel(&mut self, d: Reg, low: Reg, high: Reg, by: Reg) {
        // The places 0 to 15, moved on by that number.
        self.set_x(0, 0x0706_0504_0302_0100);
        self.ins_x(3, 0, 0);
        self.set_x(0, 0x0F0E_0D0C_0B0A_0908);
        self.ins_x(3, 1, 0);
        self.put(0x4E01_0C00 | by << 5);
        self.vadd(Lanes::Bytes, 3, 3, 0);
        self.mov_q(1, low);
        self.mov_q(2, high);
        self.tbl_two(d, 1, 3);
    }

    /// Four bits, x highest, from the words of `from` that are all ones; vector register 2
    /// is used.
    pub fn four_bits(&mut self, to: Reg, from: Reg) {
        self.ldr_q(2, SP, WEIGHTS_AT);
        self.and_q(2, 2, from);
        self.addv(2, 2);
        self.fmov_w_s(to, 2);
    }

    /// The same from the words with a sign, and from those that are zero; `spare` is used
    /// as well.
    pub fn signs(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.sshr(Lanes::Words, spare, from, 31);
        self.four_bits(to, spare);
    }

    pub fn zeros(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.fcmeq_zero(spare, from);
        self.four_bits(to, spare);
    }

    /// Whether any word has a sign.
    pub fn any_sign(&mut self, to: Reg, from: Reg, spare: Reg) {
        self.sshr(Lanes::Words, spare, from, 31);
        self.addv(spare, spare);
        self.fmov_w_s(to, spare);
        self.cmp_const(to, 0, ZR);
        self.cset(to, Cond::Ne);
    }

    /// Two bits for each of x, y and z: larger than the last word of `limit` without its
    /// sign, and smaller than that word's negative. Vector registers 1 to 3 are used;
    /// `limit` may be the first of them.
    pub fn outside(&mut self, to: Reg, s: Reg, limit: Reg) {
        self.dup(1, limit, 3);
        self.fabs(1, 1);
        self.fcmgt(2, s, 1);
        self.neg_words(1, 1);
        self.fcmgt(3, 1, s);
        self.ldr_q(1, SP, CLIP_WEIGHTS_AT);
        self.and_q(2, 2, 1);
        self.and_q(3, 3, 1);
        self.shl(Lanes::Words, 3, 3, 1);
        self.orr_q(2, 2, 3);
        self.addv(2, 2);
        self.fmov_w_s(to, 2);
    }

    /// All words of `n` times word `i` of `m`.
    pub fn fmul_one(&mut self, d: Reg, n: Reg, m: Reg, i: u32) {
        self.put(0x4F80_9000 | (i & 1) << 21 | (i >> 1) << 11 | m << 16 | n << 5 | d);
    }

    /// The rounding of the machine, from and to a register.
    pub fn read_rounding(&mut self, d: Reg) {
        self.put(0xD53B_4400 | d);
    }

    pub fn write_rounding(&mut self, n: Reg) {
        self.put(0xD51B_4400 | n);
    }

    // Branches. Goals are counted in instructions from the start of `code`.

    /// Goes to a place in the code memory.
    pub fn jump(&mut self, goal: usize) {
        self.b_by(goal as i64 - (self.base + self.here()) as i64, false);
    }

    /// The same with a way back.
    pub fn call(&mut self, goal: usize) {
        self.b_by(goal as i64 - (self.base + self.here()) as i64, true);
    }

    /// A branch that gets its goal later, see `link`: until then it goes on behind itself.
    /// Gives its place in the code memory.
    pub fn jump_later(&mut self, known: Option<usize>) -> usize {
        let place = self.base + self.here();
        self.b_by(known.map_or(1, |goal| goal as i64 - place as i64), false);
        place
    }

    /// A branch over a known distance, with or without a way back.
    pub fn b_by(&mut self, distance: i64, link: bool) {
        assert!((-(1 << 25)..1 << 25).contains(&distance));
        self.put(0x1400_0000 | u32::from(link) << 31 | distance as u32 & 0x03FF_FFFF);
    }

    pub fn b(&mut self) -> Hole {
        self.put(0x1400_0000);
        Hole(self.here() - 1)
    }

    pub fn b_if(&mut self, cond: Cond) -> Hole {
        self.put(0x5400_0000 | cond as u32);
        Hole(self.here() - 1)
    }

    pub fn cbz(&mut self, n: Reg) -> Hole {
        self.put(0x3400_0000 | n);
        Hole(self.here() - 1)
    }

    pub fn cbnz(&mut self, n: Reg) -> Hole {
        self.put(0x3500_0000 | n);
        Hole(self.here() - 1)
    }

    pub fn br(&mut self, n: Reg) {
        self.put(0xD61F_0000 | n << 5);
    }

    pub fn blr(&mut self, n: Reg) {
        self.put(0xD63F_0000 | n << 5);
    }

    pub fn ret(&mut self) {
        self.put(0xD65F_03C0);
    }

    pub fn fill(&mut self, hole: Hole, goal: usize) {
        let distance = goal as i64 - hole.0 as i64;
        let word = &mut self.code[hole.0];
        let (bits, shift) = match *word >> 24 {
            0x14 | 0x94 => (26, 0),
            _ => (19, 5),
        };
        assert!(
            distance >= -(1 << (bits - 1)) && distance < 1 << (bits - 1),
            "a branch in translated code reaches too far"
        );
        *word |= (distance as u32 & ((1 << bits) - 1)) << shift;
    }

    pub fn fill_here(&mut self, hole: Hole) {
        self.fill(hole, self.here());
    }
}
