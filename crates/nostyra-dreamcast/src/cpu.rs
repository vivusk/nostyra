//! Registers of the SH-4, its exceptions, and what changes whole groups of registers.

use nostyra_core_kit::state_fields;

use crate::decode::control;

/// Bits of SR. T is kept apart, in [`Cpu::t`].
pub mod sr {
    pub const T: u32 = 1;
    pub const S: u32 = 1 << 1;
    pub const MASK_AT: u32 = 4;
    pub const Q: u32 = 1 << 8;
    pub const M: u32 = 1 << 9;
    pub const BLOCK: u32 = 1 << 28;
    pub const BANK: u32 = 1 << 29;
    pub const PRIVILEGED: u32 = 1 << 30;
    pub const ALL: u32 = 0x7000_83F3;
}

/// Bits of FPSCR.
pub mod fpscr {
    /// Rounds towards zero.
    pub const TO_ZERO: u32 = 1;
    pub const DOUBLE: u32 = 1 << 19;
    pub const PAIRS: u32 = 1 << 20;
    pub const BANK: u32 = 1 << 21;
    pub const ALL: u32 = 0x003F_FFFF;
    pub const AT_START: u32 = 0x0004_0001;
}

/// Codes of exceptions in EXPEVT.
pub mod exception {
    pub const BAD_LOAD: u32 = 0x0E0;
    pub const BAD_STORE: u32 = 0x100;
    pub const TRAP: u32 = 0x160;
    pub const ILLEGAL: u32 = 0x180;
    pub const ILLEGAL_SLOT: u32 = 0x1A0;
}

#[derive(Clone)]
pub struct Cpu {
    pub r: [u32; 16],
    /// R0 to R7 of the bank that is not in use.
    pub other_bank: [u32; 8],
    /// Floating-point registers as they are: the bank in use, then the other one.
    pub f: [u32; 32],
    /// 0 or 1.
    pub t: u32,
    pub sr: u32,
    pub ssr: u32,
    pub spc: u32,
    pub sgr: u32,
    pub gbr: u32,
    pub vbr: u32,
    pub dbr: u32,
    pub mach: u32,
    pub macl: u32,
    pub pr: u32,
    pub fpul: u32,
    pub fpscr: u32,
    pub pc: u32,
    pub sleeps: bool,
    pub expevt: u32,
    pub intevt: u32,
    pub tra: u32,
    /// The two store queues.
    pub queues: [u32; 16],
    /// An exception that the instruction which has just run asks for; 0 for none.
    pub fault: u32,
    /// For translated code, see `jit`: what is left of the time until it has to come back, how
    /// the computer rounds meanwhile, and where a jump goes behind its slot.
    pub slice: i32,
    pub rounding: u32,
    pub goal: u32,
}

state_fields!(Cpu: r, other_bank, f, t, sr, ssr, spc, sgr, gbr, vbr, dbr, mach, macl, pr,
    fpul, fpscr, pc, sleeps, expevt, intevt, tra, queues);

impl Cpu {
    pub fn new() -> Self {
        Self {
            r: [0; 16],
            other_bank: [0; 8],
            f: [0; 32],
            t: 0,
            sr: sr::PRIVILEGED | 15 << sr::MASK_AT,
            ssr: 0,
            spc: 0,
            sgr: 0,
            gbr: 0,
            vbr: 0,
            dbr: 0,
            mach: 0,
            macl: 0,
            pr: 0,
            fpul: 0,
            fpscr: fpscr::AT_START,
            pc: 0xA000_0000,
            sleeps: false,
            expevt: 0,
            intevt: 0,
            tra: 0,
            queues: [0; 16],
            fault: 0,
            slice: 0,
            rounding: 0,
            goal: 0,
        }
    }

    pub fn status(&self) -> u32 {
        self.sr | self.t & 1
    }

    pub fn set_status(&mut self, value: u32) {
        if (value ^ self.sr) & sr::BANK != 0 {
            self.r[..8].swap_with_slice(&mut self.other_bank);
        }
        self.sr = value & sr::ALL & !sr::T;
        self.t = value & sr::T;
    }

    pub fn set_fpscr(&mut self, value: u32) {
        if (value ^ self.fpscr) & fpscr::BANK != 0 {
            self.swap_float_banks();
        }
        self.fpscr = value & fpscr::ALL;
    }

    pub fn swap_float_banks(&mut self) {
        let (front, back) = self.f.split_at_mut(16);
        front.swap_with_slice(back);
    }

    /// Every register has 32 bits, so the numbers are masked for `other_bank`.
    pub fn control(&self, register: u32) -> u32 {
        match register {
            control::SR => self.status(),
            control::GBR => self.gbr,
            control::VBR => self.vbr,
            control::SSR => self.ssr,
            control::SPC => self.spc,
            control::SGR => self.sgr,
            control::DBR => self.dbr,
            bank => self.other_bank[bank as usize & 7],
        }
    }

    pub fn set_control(&mut self, register: u32, value: u32) {
        match register {
            control::SR => self.set_status(value),
            control::GBR => self.gbr = value,
            control::VBR => self.vbr = value,
            control::SSR => self.ssr = value & sr::ALL,
            control::SPC => self.spc = value,
            control::SGR => self.sgr = value,
            control::DBR => self.dbr = value,
            bank => self.other_bank[bank as usize & 7] = value,
        }
    }

    fn enter(&mut self, offset: u32, back: u32) {
        self.spc = back;
        self.ssr = self.status();
        self.sgr = self.r[15];
        self.set_status(self.status() | sr::PRIVILEGED | sr::BANK | sr::BLOCK);
        self.pc = self.vbr.wrapping_add(offset);
        self.sleeps = false;
    }

    /// An exception; the program goes on at `back` afterwards.
    pub fn raise(&mut self, code: u32, back: u32) {
        self.expevt = code;
        self.enter(0x100, back);
    }

    pub fn interrupt(&mut self, code: u32) {
        self.intevt = code;
        self.enter(0x600, self.pc);
    }

    pub fn accepts(&self, level: u32) -> bool {
        self.sr & sr::BLOCK == 0 && level > (self.sr >> sr::MASK_AT & 15)
    }

    /// One step of a division. Gives the new T.
    pub fn divide_step(&mut self, n: usize, m: usize, t: u32) -> u32 {
        let is_negative = self.sr & sr::M != 0;
        let q = self.sr & sr::Q != 0;
        let (value, q) = divide_step(self.r[n], self.r[m], t, q, is_negative);
        self.r[n] = value;
        self.sr = self.sr & !sr::Q | if q { sr::Q } else { 0 };
        u32::from(q == is_negative)
    }

    /// `count` times ROTCL of the register `low` and a step with `n` and `m`, which are three
    /// different ones. Gives the new T.
    #[inline(never)]
    pub fn divide(&mut self, n: usize, m: usize, low: usize, count: u32, mut t: u32) -> u32 {
        let is_negative = self.sr & sr::M != 0;
        let mut q = self.sr & sr::Q != 0;
        let (mut value, mut digits, divisor) = (self.r[n], self.r[low], self.r[m]);
        for _ in 0..count {
            let next = digits >> 31;
            digits = digits << 1 | t;
            (value, q) = divide_step(value, divisor, next, q, is_negative);
            t = u32::from(q == is_negative);
        }
        (self.r[n], self.r[low]) = (value, digits);
        self.sr = self.sr & !sr::Q | if q { sr::Q } else { 0 };
        t
    }

    pub fn multiply_add_long(&mut self, a: u32, b: u32) {
        let product = i64::from(a as i32) * i64::from(b as i32);
        let sum = (u64::from(self.mach) << 32 | u64::from(self.macl)) as i64;
        let sum = if self.sr & sr::S != 0 {
            // The sum has 48 bits.
            let sum = sum << 16 >> 16;
            sum.saturating_add(product)
                .clamp(-0x8000_0000_0000, 0x7FFF_FFFF_FFFF)
        } else {
            sum.wrapping_add(product)
        };
        (self.mach, self.macl) = ((sum as u64 >> 32) as u32, sum as u32);
    }

    pub fn multiply_add_word(&mut self, a: u16, b: u16) {
        let product = i32::from(a as i16) * i32::from(b as i16);
        if self.sr & sr::S != 0 {
            let (sum, has_overflowed) = (self.macl as i32).overflowing_add(product);
            self.macl = if has_overflowed {
                self.mach |= 1;
                if product < 0 {
                    1 << 31
                } else {
                    (1 << 31) - 1
                }
            } else {
                sum as u32
            };
        } else {
            let sum = u64::from(self.mach) << 32 | u64::from(self.macl);
            let sum = sum.wrapping_add(i64::from(product) as u64);
            (self.mach, self.macl) = ((sum >> 32) as u32, sum as u32);
        }
    }
}

/// What DIV1 does with a number: the new one, and the new Q.
#[inline(always)]
fn divide_step(value: u32, divisor: u32, t: u32, q: bool, is_negative: bool) -> (u32, bool) {
    let shifted_out = value >> 31 != 0;
    let value = value << 1 | t;
    let (value, carry) = if q == is_negative {
        value.overflowing_sub(divisor)
    } else {
        value.overflowing_add(divisor)
    };
    (value, shifted_out ^ carry ^ is_negative)
}
