//! Which function does an instruction.

use super::access::{Access, Quantized};
use super::flow::{full, one, two, Run};
use super::works::{AddTo, Copy, CountDown, Jump, JumpIf, Leave, LeaveIf, Plain, Reaching};
use crate::blocks::ends_block;
use crate::interp::Op;

const GROUP: u32 = 0xFC00_0000;
/// The kind of an instruction in its lower bits, with the one that wants the result compared.
const KIND: u32 = GROUP | 0x7FF;
/// The same where a third register stands in between.
const SHORT_KIND: u32 = GROUP | 0x3F;
/// The register's number in `mfspr` and `mtspr`.
const SPR: u32 = KIND | 0x3FF << 11;

/// Names instructions that are frequent enough to be joined with others.
macro_rules! frequent {
    ($($name:ident = $work:ty;)*) => {
        /// A frequent instruction.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum Frequent { $($name,)* }
        /// What each of them does.
        mod work {
            use super::*;
            $(pub type $name = $work;)*
        }
        impl Frequent {
            fn run(self) -> Run {
                match self { $(Self::$name => one::<work::$name>,)* }
            }
        }
    };
}

frequent! {
    Lwz = Access<32, false>;
    Lbz = Access<34, false>;
    Stw = Access<36, false>;
    Stwu = Access<37, false>;
    Stb = Access<38, false>;
    Lhz = Access<40, false>;
    Sth = Access<44, false>;
    Lfs = Access<48, false>;
    Lfd = Access<50, false>;
    Stfs = Access<52, false>;
    Stfd = Access<54, false>;
    PsqL = Quantized<false>;
    PsqSt = Quantized<true>;
    Addi = AddTo<0>;
    Addis = AddTo<16>;
    Li = Plain<{ GROUP | 31 << 16 }, { 14 << 26 }>;
    Lis = Plain<{ GROUP | 31 << 16 }, { 15 << 26 }>;
    Mr = Copy;
    Or = Plain<KIND, 0x7C00_0378>;
    Add = Plain<KIND, 0x7C00_0214>;
    Subf = Plain<KIND, 0x7C00_0050>;
    Rlwinm = Plain<{ GROUP | 1 }, { 21 << 26 }>;
    RlwinmRc = Plain<{ GROUP | 1 }, { 21 << 26 | 1 }>;
    Rlwimi = Plain<{ GROUP | 1 }, { 20 << 26 }>;
    Cmpwi = Plain<GROUP, { 11 << 26 }>;
    Cmplwi = Plain<GROUP, { 10 << 26 }>;
    Cmpw = Plain<KIND, 0x7C00_0000>;
    Cmplw = Plain<KIND, 0x7C00_0040>;
    Fcmpo = Plain<KIND, 0xFC00_0040>;
    Fmuls = Plain<SHORT_KIND, 0xEC00_0032>;
    Fadds = Plain<SHORT_KIND, 0xEC00_002A>;
    Fsubs = Plain<SHORT_KIND, 0xEC00_0028>;
    // LR and CTR stand with their halves changed.
    Mflr = Plain<SPR, 0x7C08_02A6>;
    Mtlr = Plain<SPR, 0x7C08_03A6>;
    Mtctr = Plain<SPR, 0x7C09_03A6>;
    B = Jump<false>;
    Bl = Jump<true>;
    BcTrue = JumpIf<true>;
    BcFalse = JumpIf<false>;
    Bdnz = CountDown;
    Blr = Leave<false, false>;
    Bctrl = Leave<true, true>;
}

impl Frequent {
    fn of(code: u32) -> Option<Self> {
        let op = Op(code);
        let on_register = op.a() != 0;
        Some(match code >> 26 {
            32 if on_register => Self::Lwz,
            34 if on_register => Self::Lbz,
            36 if on_register => Self::Stw,
            37 if on_register => Self::Stwu,
            38 if on_register => Self::Stb,
            40 if on_register => Self::Lhz,
            44 if on_register => Self::Sth,
            48 if on_register => Self::Lfs,
            50 if on_register => Self::Lfd,
            52 if on_register => Self::Stfs,
            54 if on_register => Self::Stfd,
            56 if on_register => Self::PsqL,
            60 if on_register => Self::PsqSt,
            14 if on_register => Self::Addi,
            15 if on_register => Self::Addis,
            14 => Self::Li,
            15 => Self::Lis,
            20 if !op.rc() => Self::Rlwimi,
            21 if !op.rc() => Self::Rlwinm,
            21 => Self::RlwinmRc,
            11 => Self::Cmpwi,
            10 => Self::Cmplwi,
            16 | 18 => Self::branch(code)?,
            _ if code == 0x4E80_0020 => Self::Blr,
            _ if code == 0x4E80_0421 => Self::Bctrl,
            31 if code & 0x7FF == 0x378 && op.d() == op.b() => Self::Mr,
            _ if code & SPR == 0x7C08_02A6 => Self::Mflr,
            _ if code & SPR == 0x7C08_03A6 => Self::Mtlr,
            _ if code & SPR == 0x7C09_03A6 => Self::Mtctr,
            _ => match (code & KIND, code & SHORT_KIND) {
                (0x7C00_0378, _) => Self::Or,
                (0x7C00_0214, _) => Self::Add,
                (0x7C00_0050, _) => Self::Subf,
                (0x7C00_0000, _) => Self::Cmpw,
                (0x7C00_0040, _) => Self::Cmplw,
                (0xFC00_0040, _) => Self::Fcmpo,
                (_, 0xEC00_0032) => Self::Fmuls,
                (_, 0xEC00_002A) => Self::Fadds,
                (_, 0xEC00_0028) => Self::Fsubs,
                _ => return None,
            },
        })
    }

    /// Branches to an address relative to their own. One to the next instruction does not
    /// leave the block, and is left to the interpreter.
    fn branch(code: u32) -> Option<Self> {
        if offset(code) == 4 {
            return None;
        }
        Some(match (code >> 26, code >> 21 & 31, code & 3) {
            (18, _, 0) => Self::B,
            (18, _, 1) => Self::Bl,
            (16, 12, 0) => Self::BcTrue,
            (16, 4, 0) => Self::BcFalse,
            (16, 16, 0) => Self::Bdnz,
            _ => return None,
        })
    }
}

/// How far a branch leads.
fn offset(code: u32) -> u32 {
    if code >> 26 == 16 {
        (code & 0xFFFC) as i16 as i32 as u32
    } else {
        (((code & 0x03FF_FFFC) << 6) as i32 >> 6) as u32
    }
}

/// The function for two instructions that stand behind each other.
pub fn pair_of(first: u32, second: u32) -> Option<Run> {
    // In a page there is translated code, and every function has to be loaded.
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let (first, second) = (Frequent::of(first)?, Frequent::of(second)?);
    macro_rules! with {
        ($first:ident, [$($second:ident)*]) => {
            match second {
                $(Frequent::$second => Some(two::<work::$first, work::$second> as Run),)*
            }
        };
    }
    macro_rules! table {
        ([$($first:ident)*], $all:tt) => {
            match first {
                $(Frequent::$first => with!($first, $all),)*
                // Nothing of the block comes behind these.
                Frequent::B | Frequent::Bl | Frequent::Blr | Frequent::Bctrl => None,
            }
        };
    }
    table!(
        [Lwz Lbz Stw Stwu Stb Lhz Sth Lfs Lfd Stfs Stfd PsqL PsqSt Addi Addis Li Lis Mr Or Add
            Subf Rlwinm RlwinmRc Rlwimi Cmpwi Cmplwi Cmpw Cmplw Fcmpo Fmuls Fadds Fsubs Mflr
            Mtlr Mtctr BcTrue BcFalse Bdnz],
        [Lwz Lbz Stw Stwu Stb Lhz Sth Lfs Lfd Stfs Stfd PsqL PsqSt Addi Addis Li Lis Mr Or Add
            Subf Rlwinm RlwinmRc Rlwimi Cmpwi Cmplwi Cmpw Cmplw Fcmpo Fmuls Fadds Fsubs Mflr
            Mtlr Mtctr BcTrue BcFalse Bdnz B Bl Blr Bctrl]
    )
}

/// The function for an instruction. For a branch that is known here, how far it leads, too.
pub fn run_of(code: u32) -> (Run, Option<u32>) {
    match Frequent::of(code) {
        Some(frequent) => {
            let leads = matches!(code >> 26, 16 | 18);
            (frequent.run(), leads.then(|| offset(code)))
        }
        None => (rare(code), None),
    }
}

/// Gives the function for `$code` if it has these bits.
macro_rules! look {
    ($work:ident, $code:ident, $mask:expr, $shift:expr, $group:expr; $($kind:literal)*) => {
        match $code & $mask {
            $(bits if bits == $group << 26 | $kind << $shift => {
                return one::<$work<{ $mask }, { $group << 26 | $kind << $shift }>>;
            })*
            _ => {}
        }
    };
}

fn rare(code: u32) -> Run {
    match code {
        0x4E80_0021 => return one::<Leave<false, true>>,
        0x4E80_0420 => return one::<Leave<true, false>>,
        _ if ends_block(code) => return full,
        _ => {}
    }
    match code & (KIND | 31 << 21) {
        0x4D80_0020 => return one::<LeaveIf<true>>,
        0x4C80_0020 => return one::<LeaveIf<false>>,
        _ => {}
    }
    look!(Plain, code, GROUP | 1, 0, 20; 1);
    look!(Plain, code, GROUP | 1, 0, 23; 0 1);
    look!(Plain, code, GROUP, 26, 0; 7 8 12 13 24 25 26 27 28 29);
    if let Some(run) = access(code) {
        return run;
    }
    look!(Reaching, code, GROUP, 26, 0; 46 47 56 57 60 61);
    look!(Plain, code, KIND, 1, 19; 0 33 129 150 193 225 257 289 417 449);
    look!(Plain, code, KIND, 1, 31;
        8 10 104 136 138 200 202 234 235 459 491 11 75 19 24 536 792 824
        26 28 60 124 284 316 412 476 922 954 144 54 86 246 278 470 598);
    look!(Plain, code, KIND, 0, 31; 57 81 209 533 889 1073 1845 1909);
    look!(Plain, code, SPR, 0, 31; 0x0009_02A6);
    look!(Reaching, code, KIND, 1, 31; 983);
    look!(Plain, code, SHORT_KIND, 1, 59; 18 24 28 29 30 31);
    look!(Plain, code, SHORT_KIND, 1, 63; 18 20 21 23 25 26 28 29 30 31);
    look!(Plain, code, KIND, 1, 63; 0 12 14 15 40 72 136 264 583 711);
    look!(Plain, code, SHORT_KIND, 1, 4; 10 11 12 13 14 15 18 20 21 23 24 25 26 28 29 30 31);
    look!(Plain, code, KIND, 1, 4; 0 32 64 96 40 72 136 264 528 560 592 624);
    look!(Reaching, code, SHORT_KIND, 1, 4; 6 7);
    full
}

/// A load or store of one register that is not frequent.
fn access(code: u32) -> Option<Run> {
    let kind = code >> 1 & 0x3FF;
    let (opcode, indexed) = match code >> 26 {
        31 if kind & 31 == 23 && kind >> 5 < 24 && code & 1 == 0 => (32 + (kind >> 5), true),
        opcode => (opcode, false),
    };
    macro_rules! opcodes {
        ($($opcode:literal)*) => {
            match opcode {
                // Without a register for the address: whatever it is, the interpreter knows.
                32..=45 | 48..=55 if Op(code).a() == 0 => Some(one::<Reaching<0, 0>>),
                $($opcode if indexed => Some(one::<Access<$opcode, true>>),
                $opcode => Some(one::<Access<$opcode, false>>),)*
                _ => None,
            }
        };
    }
    opcodes!(32 33 34 35 36 37 38 39 40 41 42 43 44 45 48 49 50 51 52 53 54 55)
}
