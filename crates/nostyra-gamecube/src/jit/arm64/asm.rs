//! Writes AArch64 instructions. Encodings from the Arm architecture manual.

use crate::jit::regs::Reg;

/// The zero register, or the stack pointer where an instruction takes that.
pub const ZR: Reg = 31;
pub const SP: Reg = 31;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Cond {
    Eq = 0,
    Ne = 1,
    Cs = 2,
    Lo = 3,
    Mi = 4,
    Pl = 5,
    Vs = 6,
    Vc = 7,
    Hi = 8,
    Ls = 9,
    Ge = 10,
    Lt = 11,
    Gt = 12,
    Le = 13,
}

impl Cond {
    pub fn not(self) -> Self {
        use Cond::*;
        [Ne, Eq, Lo, Cs, Pl, Mi, Vc, Vs, Ls, Hi, Lt, Ge, Le, Gt][self as usize]
    }
}

/// A branch whose goal is not known yet.
#[derive(Clone, Copy, Debug)]
pub struct Hole(pub usize);

#[derive(Default)]
pub struct Asm {
    pub code: Vec<u32>,
}

/// `value` as an immediate of the logical instructions: a turned run of ones.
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

/// One method per instruction with the plain form `base | m << 16 | n << 5 | d`.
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

impl Asm {
    pub fn put(&mut self, word: u32) {
        self.code.push(word);
    }

    pub fn here(&self) -> usize {
        self.code.len()
    }

    three! {
        add 0x0B00_0000 sub 0x4B00_0000 adds 0x2B00_0000 subs 0x6B00_0000
        add_x 0x8B00_0000
        adcs 0x3A00_0000 sbcs 0x7A00_0000
        and 0x0A00_0000 bic 0x0A20_0000 orr 0x2A00_0000 orn 0x2A20_0000
        eor 0x4A00_0000 eon 0x4A20_0000 orr_x 0xAA00_0000
        lsl_x 0x9AC0_2000 lsr_x 0x9AC0_2400 lsl 0x1AC0_2000 ror 0x1AC0_2C00
        mul 0x1B00_7C00 smull 0x9B20_7C00 umull 0x9BA0_7C00
        sdiv 0x1AC0_0C00 udiv 0x1AC0_0800
        ldr_at 0xB860_6800 ldr_x_at 0xF860_6800 ldrh_at 0x7860_6800 ldrb_at 0x3860_6800
        str_at 0xB820_6800 str_x_at 0xF820_6800 strh_at 0x7820_6800 strb_at 0x3820_6800
        ldr_words 0xB860_7800
        ldr_s_at 0xBC60_6800 ldr_d_at 0xFC60_6800 ldr_h_at 0x7C60_6800
        str_d_at 0xFC20_6800
        fadd 0x1E60_2800 fsub 0x1E60_3800 fmul 0x1E60_0800 fdiv 0x1E60_1800
        fadd2 0x4E60_D400 fsub2 0x4EE0_D400 fmul2 0x6E60_DC00 fdiv2 0x6E60_FC00
        fmla2 0x4E60_CC00 fmul2_first 0x4FC0_9000 fmul2_second 0x4FC0_9800
        fmla2_first 0x4FC0_1000 fmla2_second 0x4FC0_1800
        bsl 0x6E60_1C00 zip1 0x4EC0_3800 zip2 0x4EC0_7800
        fmul_2s 0x2E20_DC00
    }
    two! {
        clz 0x5AC0_1000 rev 0x5AC0_0800 rev16 0x5AC0_0400 rev_x 0xDAC0_0C00
        sxtb 0x1300_1C00 sxth 0x1300_3C00
        fneg 0x1E61_4000 fabs 0x1E60_C000 fsqrt 0x1E61_C000
        fcvt_s_d 0x1E62_4000 fcvt_d_s 0x1E22_C000 fcvtzs 0x1E78_0000
        fmov_x_d 0x9E66_0000 fmov_d_x 0x9E67_0000 fmov_w_s 0x1E26_0000 fmov_s_w 0x1E27_0000
        fneg2 0x6EE0_F800 fabs2 0x4EE0_F800 fsqrt2 0x6EE1_F800
        fcvtn 0x0E61_6800 fcvtl 0x0E61_7800
        dup_first 0x4E08_0400 dup_second 0x4E18_0400 dup_2s_w 0x0E04_0C00
        ins_first_first 0x6E08_0400
        ins_second_first 0x6E18_0400
        fcmge2_zero 0x6EE0_C800
        rev32_8b 0x2E20_0800 rev16_8b 0x0E20_1800 rev64_8b 0x0E20_0800
        ushll_4s 0x2F10_A400 sshll_4s 0x0F10_A400 ushll_8h 0x2F08_A400 sshll_8h 0x0F08_A400
        ucvtf_2s 0x2E21_D800 scvtf_2s 0x0E21_D800 fcvtzs_2s 0x0EA1_B800 fcvtzu_2s 0x2EA1_B800
        sqxtn_4h 0x0E61_4800 uqxtn_4h 0x2E61_4800 sqxtn_8b 0x0E21_4800 uqxtn_8b 0x2E21_4800
    }
    offset! {
        ldr 0xB940_0000 4 str 0xB900_0000 4 ldr_x 0xF940_0000 8 str_x 0xF900_0000 8
        ldrb 0x3940_0000 1 strb 0x3900_0000 1
        ldr_q 0x3DC0_0000 16 str_q 0x3D80_0000 16
    }
    pair! {
        stp_x 0xA900_0000 8 ldp_x 0xA940_0000 8 stp_q 0xAD00_0000 16 ldp_q 0xAD40_0000 16
        stp_d 0x6D00_0000 8 ldp_d 0x6D40_0000 8
    }

    pub fn mov(&mut self, d: Reg, n: Reg) {
        if d != n {
            self.orr(d, ZR, n);
        }
    }

    pub fn mov_x(&mut self, d: Reg, n: Reg) {
        self.orr_x(d, ZR, n);
    }

    pub fn mov_q(&mut self, d: Reg, n: Reg) {
        if d != n {
            self.put(0x4EA0_1C00 | n << 16 | n << 5 | d);
        }
    }

    /// A constant into a 32-bit register.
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
        self.put(0xD280_0000 | (value as u32 & 0xFFFF) << 5 | d);
        for half in 1..4 {
            let part = (value >> (16 * half)) as u32 & 0xFFFF;
            if part != 0 {
                self.put(0xF280_0000 | half << 21 | part << 5 | d);
            }
        }
    }

    fn immediate(&mut self, base: u32, d: Reg, n: Reg, value: u32) {
        self.put(base | value << 10 | n << 5 | d);
    }

    /// `d = n + value`; `spare` holds a large constant for a moment.
    /// A constant that no instruction holds goes through a register of its own.
    fn spare(&mut self, spare: Reg, value: u32) {
        debug_assert!(spare != ZR, "{value:#X} needs a register");
        self.set(spare, value);
    }

    pub fn add_const(&mut self, d: Reg, n: Reg, value: u32, spare: Reg) {
        let less = value.wrapping_neg();
        match (value, less) {
            (0, _) => self.mov(d, n),
            (v, _) if v < 4096 => self.immediate(0x1100_0000, d, n, v),
            (_, v) if v < 4096 => self.immediate(0x5100_0000, d, n, v),
            (v, _) if v & 0xFFF == 0 && v >> 24 == 0 => self.immediate(0x1140_0000, d, n, v >> 12),
            (_, v) if v & 0xFFF == 0 && v >> 24 == 0 => self.immediate(0x5140_0000, d, n, v >> 12),
            _ => {
                self.spare(spare, value);
                self.add(d, n, spare);
            }
        }
    }

    pub fn sub_const(&mut self, d: Reg, n: Reg, value: u32) {
        debug_assert!(value < 4096);
        self.immediate(0x5100_0000, d, n, value);
    }

    pub fn subs_const(&mut self, d: Reg, n: Reg, value: u32) {
        debug_assert!(value < 4096);
        self.immediate(0x7100_0000, d, n, value);
    }

    pub fn add_x_const(&mut self, d: Reg, n: Reg, value: u32) {
        self.immediate(0x9100_0000, d, n, value);
    }

    pub fn sub_x_const(&mut self, d: Reg, n: Reg, value: u32) {
        self.immediate(0xD100_0000, d, n, value);
    }

    pub fn cmp(&mut self, n: Reg, m: Reg) {
        self.subs(ZR, n, m);
    }

    pub fn cmp_const(&mut self, n: Reg, value: u32, spare: Reg) {
        if value < 4096 {
            self.immediate(0x7100_0000, ZR, n, value);
        } else if value.wrapping_neg() < 4096 {
            self.immediate(0x3100_0000, ZR, n, value.wrapping_neg());
        } else {
            self.spare(spare, value);
            self.cmp(n, spare);
        }
    }

    pub fn and_const(&mut self, d: Reg, n: Reg, value: u32, spare: Reg) {
        match (value, logical(value)) {
            (0, _) => self.set(d, 0),
            (u32::MAX, _) => self.mov(d, n),
            (_, Some(field)) => self.put(0x1200_0000 | field | n << 5 | d),
            _ => {
                self.spare(spare, value);
                self.and(d, n, spare);
            }
        }
    }

    pub fn orr_const(&mut self, d: Reg, n: Reg, value: u32, spare: Reg) {
        match (value, logical(value)) {
            (0, _) => self.mov(d, n),
            (_, Some(field)) => self.put(0x3200_0000 | field | n << 5 | d),
            _ => {
                self.spare(spare, value);
                self.orr(d, n, spare);
            }
        }
    }

    pub fn eor_const(&mut self, d: Reg, n: Reg, value: u32, spare: Reg) {
        match (value, logical(value)) {
            (0, _) => self.mov(d, n),
            (_, Some(field)) => self.put(0x5200_0000 | field | n << 5 | d),
            _ => {
                self.spare(spare, value);
                self.eor(d, n, spare);
            }
        }
    }

    /// `n & value` into the flags only; `value` must be a turned run of ones.
    pub fn test_run(&mut self, n: Reg, value: u32) {
        let field = logical(value).unwrap_or(0);
        self.put(0x7200_0000 | field | n << 5 | ZR);
    }

    pub fn ror_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x1380_0000 | n << 16 | by << 10 | n << 5 | d);
    }

    /// Bits `from..from + width` of `n`, moved down.
    pub fn ubfx(&mut self, d: Reg, n: Reg, from: u32, width: u32) {
        self.put(0x5300_0000 | from << 16 | (from + width - 1) << 10 | n << 5 | d);
    }

    pub fn lsl_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x5300_0000 | ((32 - by) & 31) << 16 | (31 - by) << 10 | n << 5 | d);
    }

    pub fn asr_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0x1300_7C00 | by << 16 | n << 5 | d);
    }

    /// The lowest `width` bits of `n` go into `d` at bit `to`.
    pub fn bfi(&mut self, d: Reg, n: Reg, to: u32, width: u32) {
        self.put(0x3300_0000 | ((32 - to) & 31) << 16 | (width - 1) << 10 | n << 5 | d);
    }

    pub fn lsr_x_const(&mut self, d: Reg, n: Reg, by: u32) {
        self.put(0xD340_FC00 | by << 16 | n << 5 | d);
    }

    /// `n op (m << by)` or `>>`, for the instructions with a shifted operand.
    pub fn and_shifted_right(&mut self, d: Reg, n: Reg, m: Reg, by: u32) {
        self.put(0x0A40_0000 | m << 16 | by << 10 | n << 5 | d);
    }

    pub fn orr_shifted_left(&mut self, d: Reg, n: Reg, m: Reg, by: u32) {
        self.put(0x2A00_0000 | m << 16 | by << 10 | n << 5 | d);
    }

    pub fn csel(&mut self, d: Reg, n: Reg, m: Reg, cond: Cond) {
        self.put(0x1A80_0000 | m << 16 | (cond as u32) << 12 | n << 5 | d);
    }

    pub fn cset(&mut self, d: Reg, cond: Cond) {
        self.put(0x1A9F_07E0 | (cond.not() as u32) << 12 | d);
    }

    pub fn cinc(&mut self, d: Reg, n: Reg, cond: Cond) {
        self.put(0x1A80_0400 | n << 16 | (cond.not() as u32) << 12 | n << 5 | d);
    }

    pub fn fcmp(&mut self, n: Reg, m: Reg) {
        self.put(0x1E60_2000 | m << 16 | n << 5);
    }

    pub fn fcmp_zero(&mut self, n: Reg) {
        self.put(0x1E60_2008 | n << 5);
    }

    pub fn fcsel(&mut self, d: Reg, n: Reg, m: Reg, cond: Cond) {
        self.put(0x1E60_0C00 | m << 16 | (cond as u32) << 12 | n << 5 | d);
    }

    pub fn fmov_one(&mut self, d: Reg) {
        self.put(0x1E6E_1000 | d);
    }

    /// `d = n * m + a`.
    pub fn fmadd(&mut self, d: Reg, n: Reg, m: Reg, a: Reg) {
        self.put(0x1F40_0000 | m << 16 | a << 10 | n << 5 | d);
    }

    /// `d = n * m - a`.
    pub fn fnmsub(&mut self, d: Reg, n: Reg, m: Reg, a: Reg) {
        self.put(0x1F60_8000 | m << 16 | a << 10 | n << 5 | d);
    }

    pub fn zero_q(&mut self, d: Reg) {
        self.put(0x6F00_E400 | d);
    }

    // Branches. Goals are counted in instructions from the start of `code`.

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

    /// Branches if bit `bit` of `n` is `value`.
    pub fn b_bit(&mut self, n: Reg, bit: u32, value: bool) -> Hole {
        self.put(0x3600_0000 | u32::from(value) << 24 | bit << 19 | n);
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
            0x54 | 0x34 | 0x35 => (19, 5),
            _ => (14, 5),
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
