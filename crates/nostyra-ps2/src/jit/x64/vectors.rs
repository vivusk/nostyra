//! The instructions with vectors that the translators ask for: moves, bits and integers.
//! See `asm`, and `numbers` for the rest.

use super::asm::Asm;
use super::constants::{at, x, ABSOLUTE, LOWER_BYTES, LOWER_HALVES, PLACES};
use super::registers::{SPARE, X_OTHER, X_SPARE};
use super::writer::{Hard, Place, Writer};
use crate::jit::translate::names::{Lanes, Reg, ZR};
use crate::jit::translate::vectors::{HIGHEST, LOWEST, V1};

macro_rules! same {
    ($($name:ident $as:ident)*) => {
        $(pub fn $name(&mut self, d: Reg, n: Reg, m: Reg) {
            self.out.$as(x(d), x(n), at(m));
        })*
    };
}
/// By the size of the parts: bytes, halves, words.
macro_rules! parts {
    ($($name:ident $bytes:ident $halves:ident $words:ident)*) => {
        $(pub fn $name(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
            let (d, n, m) = (x(d), x(n), at(m));
            match lanes {
                Lanes::Bytes => self.out.$bytes(d, n, m),
                Lanes::Halves => self.out.$halves(d, n, m),
                _ => self.out.$words(d, n, m),
            }
        })*
    };
}
macro_rules! all_parts {
    ($($name:ident $bytes:ident $halves:ident $words:ident $doubles:ident)*) => {
        $(pub fn $name(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
            let (d, n, m) = (x(d), x(n), at(m));
            match lanes {
                Lanes::Bytes => self.out.$bytes(d, n, m),
                Lanes::Halves => self.out.$halves(d, n, m),
                Lanes::Words => self.out.$words(d, n, m),
                Lanes::Doubles => self.out.$doubles(d, n, m),
            }
        })*
    };
}
macro_rules! shifts {
    ($($name:ident $how:literal)*) => {
        $(pub fn $name(&mut self, lanes: Lanes, d: Reg, n: Reg, by: u32) {
            self.out.shift_parts(lanes as u32, $how, x(d), x(n), by);
        })*
    };
}

impl Asm {
    // ---- moves ----

    pub fn ldr_q(&mut self, t: Reg, n: Reg, by: usize) {
        let from = self.near(n, by);
        self.out.movups(x(t), from);
    }

    pub fn str_q(&mut self, t: Reg, n: Reg, by: usize) {
        let to = self.near(n, by);
        self.out.movups_store(to, x(t));
    }

    pub fn ldr_s(&mut self, t: Reg, n: Reg, by: usize) {
        let from = self.near(n, by);
        self.out.movss_load(x(t), from);
    }

    pub fn str_s(&mut self, t: Reg, n: Reg, by: usize) {
        let to = self.near(n, by);
        self.out.movss_store(to, x(t));
    }

    pub fn ldr_q_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let from = self.sum(n, m);
        self.out.movups(x(t), from);
    }

    pub fn str_q_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let to = self.sum(n, m);
        self.out.movups_store(to, x(t));
    }

    pub fn ldr_s_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let from = self.sum(n, m);
        self.out.movss_load(x(t), from);
    }

    pub fn str_s_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let to = self.sum(n, m);
        self.out.movss_store(to, x(t));
    }

    pub fn str_d_at(&mut self, t: Reg, n: Reg, m: Reg) {
        let to = self.sum(n, m);
        self.out.movlps_store(to, x(t));
    }

    pub fn mov_q(&mut self, d: Reg, n: Reg) {
        if d != n {
            self.out.movaps(x(d), at(n));
        }
    }

    pub fn fmov_w_s(&mut self, d: Reg, n: Reg) {
        let to = self.goal(d);
        self.out.lowest(false, to, x(n));
        self.finish(d, to);
    }

    pub fn fmov_s_w(&mut self, d: Reg, n: Reg) {
        let from = self.hard(n);
        self.out.movd(x(d), from);
    }

    pub fn umov(&mut self, d: Reg, n: Reg, i: u32) {
        if i == 0 {
            return self.fmov_w_s(d, n);
        }
        let to = self.goal(d);
        self.out.extract(false, to, x(n), i);
        self.finish(d, to);
    }

    pub fn umov_x_low(&mut self, d: Reg, n: Reg) {
        let to = self.goal(d);
        self.out.lowest(true, to, x(n));
        self.finish(d, to);
    }

    pub fn umov_x_high(&mut self, d: Reg, n: Reg) {
        let to = self.goal(d);
        self.out.extract(true, to, x(n), 1);
        self.finish(d, to);
    }

    pub fn ins_x(&mut self, d: Reg, i: u32, n: Reg) {
        let from = self.hard(n);
        self.out.insert(true, x(d), x(d), from, i);
    }

    pub fn ins_w(&mut self, d: Reg, i: u32, n: Reg) {
        let d = x(d);
        if n == ZR {
            // The word onto itself, and then zero.
            return self.out.insertps(d, d, d, i << 6 | i << 4 | 1 << i);
        }
        let from = self.hard(n);
        self.out.insert(false, d, d, from, i);
    }

    /// Word `j` of `n` into word `i` of `d`.
    pub fn ins(&mut self, d: Reg, i: u32, n: Reg, j: u32) {
        let d = x(d);
        if i == j {
            self.out.blendps(d, d, at(n), 1 << i);
        } else {
            self.out.insertps(d, d, x(n), j << 6 | i << 4);
        }
    }

    pub fn ins_d(&mut self, d: Reg, i: u32, n: Reg, j: u32) {
        let d = x(d);
        match (i, j) {
            (0, 0) => self.out.blendps(d, d, at(n), 3),
            (1, 1) => self.out.blendps(d, d, at(n), 12),
            (0, _) => self.out.movhlps(d, d, x(n)),
            _ => self.out.movlhps(d, d, x(n)),
        }
    }

    pub fn dup(&mut self, d: Reg, n: Reg, i: u32) {
        self.out.permilps(x(d), at(n), i * 0x55);
    }

    pub fn dup_w(&mut self, d: Reg, n: Reg) {
        if n == ZR {
            return self.out.xorps(x(d), x(d), x(d));
        }
        let from = self.hard(n);
        self.out.movd(x(d), from);
        self.out.pbroadcastd(x(d), x(d));
    }

    // ---- bits and integers ----

    same! { and_q andps orr_q orps eor_q xorps }

    pub fn not_q(&mut self, d: Reg, n: Reg) {
        self.out.pcmpeqd(X_SPARE, X_SPARE, X_SPARE);
        self.out.pxor(x(d), X_SPARE, at(n));
    }

    /// The words of `n` where those of `d` are all ones, else those of `m`.
    pub fn bsl(&mut self, d: Reg, n: Reg, m: Reg) {
        self.out.choose(x(d), x(m), at(n), x(d));
    }

    all_parts! {
        vadd paddb paddw paddd paddq vsub psubb psubw psubd psubq
        zip1 punpcklbw punpcklwd punpckldq punpcklqdq
        zip2 punpckhbw punpckhwd punpckhdq punpckhqdq
    }
    parts! {
        cmgt pcmpgtb pcmpgtw pcmpgtd cmeq pcmpeqb pcmpeqw pcmpeqd
        smax pmaxsb pmaxsw pmaxsd smin pminsb pminsw pminsd umin pminub pminuw pminud
        sqadd paddsb paddsw add_held sqsub psubsb psubsw subtract_held
        uqadd paddusb paddusw add_below uqsub psubusb psubusw subtract_above
    }
    shifts! { ushr 2 sshr 4 shl 6 }

    /// The larger value without a sign; the lowest number stays held.
    pub fn sqabs(&mut self, lanes: Lanes, d: Reg, n: Reg) {
        // All ones but for the highest bit.
        self.out.pcmpeqd(X_SPARE, X_SPARE, X_SPARE);
        self.out.shift_parts(lanes as u32, 2, X_SPARE, X_SPARE, 1);
        if lanes == Lanes::Halves {
            self.out.pabsw(x(d), at(n));
            self.out.pminuw(x(d), x(d), X_SPARE);
        } else {
            self.out.pabsd(x(d), at(n));
            self.out.pminud(x(d), x(d), X_SPARE);
        }
    }

    /// The even parts of `n`, then those of `m`.
    pub fn uzp1(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        let out = &mut self.out;
        match lanes {
            Lanes::Bytes => {
                out.pand(X_SPARE, x(n), LOWER_BYTES);
                out.pand(X_OTHER, x(m), LOWER_BYTES);
                out.packuswb(x(d), X_SPARE, X_OTHER);
            }
            Lanes::Halves => {
                out.pand(X_SPARE, x(n), LOWER_HALVES);
                out.pand(X_OTHER, x(m), LOWER_HALVES);
                out.packusdw(x(d), X_SPARE, X_OTHER);
            }
            _ => out.shufps(x(d), x(n), x(m), 0x88),
        }
    }

    /// The odd halves of `n`, then those of `m`.
    pub fn uzp2(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        debug_assert!(lanes == Lanes::Halves);
        self.out.shift_parts(2, 2, X_SPARE, x(n), 16);
        self.out.shift_parts(2, 2, X_OTHER, x(m), 16);
        self.out.packusdw(x(d), X_SPARE, X_OTHER);
    }

    /// The even parts of both, by turns.
    pub fn trn1(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        if lanes == Lanes::Halves {
            self.out.shift_parts(2, 6, X_SPARE, x(m), 16);
            self.out.pblendw(x(d), x(n), X_SPARE, 0xAA);
        } else {
            self.out.movsldup(X_SPARE, x(m));
            self.out.blendps(x(d), x(n), X_SPARE, 0xA);
        }
    }

    /// The odd words of both, by turns.
    pub fn trn2(&mut self, lanes: Lanes, d: Reg, n: Reg, m: Reg) {
        debug_assert!(lanes == Lanes::Words);
        self.out.movshdup(X_SPARE, x(n));
        self.out.blendps(x(d), X_SPARE, x(m), 0xA);
    }

    /// Sixteen bytes from byte `from` of `n` on, continued by `m`.
    pub fn ext(&mut self, d: Reg, n: Reg, m: Reg, from: u32) {
        self.out.palignr(x(d), x(m), at(n), from);
    }

    /// Products of the lower four halves, or the upper ones.
    fn long_halves(&mut self, d: Reg, n: Reg, m: Reg, upper: bool) {
        self.out.pmullw(X_SPARE, x(n), x(m));
        self.out.pmulhw(X_OTHER, x(n), x(m));
        if upper {
            self.out.punpckhwd(x(d), X_SPARE, X_OTHER);
        } else {
            self.out.punpcklwd(x(d), X_SPARE, X_OTHER);
        }
    }

    pub fn smull_h(&mut self, d: Reg, n: Reg, m: Reg) {
        self.long_halves(d, n, m, false);
    }

    pub fn smull2_h(&mut self, d: Reg, n: Reg, m: Reg) {
        self.long_halves(d, n, m, true);
    }

    /// The four halves of each part turned around.
    pub fn rev_halves(&mut self, d: Reg, n: Reg) {
        self.out.pshuflw(x(d), x(n), 0x1B);
        self.out.pshufhw(x(d), x(d), 0x1B);
    }

    /// The words of both, held to 16 bits with a sign.
    pub fn narrow_words(&mut self, d: Reg, low: Reg, high: Reg) {
        self.out.packssdw(x(d), x(low), x(high));
    }

    /// Sixteen bytes from byte `by` on of `low` and `high` side by side. Register 0 is
    /// used.
    pub fn funnel(&mut self, d: Reg, low: Reg, high: Reg, by: Reg) {
        self.and_const(0, by, 15, ZR);
        let by = self.goal(0);
        self.out.lea(true, SPARE, PLACES);
        // Places outside a register give zeros.
        self.out.movups(X_SPARE, Place::Sum(SPARE, by, 16));
        self.out.movups(X_OTHER, Place::Sum(SPARE, by, 0));
        self.out.pshufb(X_SPARE, x(low), X_SPARE);
        self.out.pshufb(X_OTHER, x(high), X_OTHER);
        self.out.por(x(d), X_SPARE, X_OTHER);
    }

    /// Numbers with the highest exponent become the largest ones. Those with the lowest
    /// one are zeros to every calculation as they are.
    pub fn hold(&mut self, to: Reg, from: Reg) {
        self.smin(Lanes::Words, to, from, HIGHEST);
        self.umin(Lanes::Words, to, to, LOWEST);
    }
}

/// Words with a bound, which the processor has only for bytes and halves.
trait Bounds {
    fn add_held(&mut self, d: Hard, n: Hard, m: Place);
    fn subtract_held(&mut self, d: Hard, n: Hard, m: Place);
    /// The result in `X_SPARE`, or the bound on the side of `n` where `X_OTHER` says so.
    fn held(&mut self, d: Hard, n: Hard);
    /// Without a sign: no more is added than there is room for.
    fn add_below(&mut self, d: Hard, n: Hard, m: Place);
    fn subtract_above(&mut self, d: Hard, n: Hard, m: Place);
}

impl Bounds for Writer {
    fn add_held(&mut self, d: Hard, n: Hard, m: Place) {
        self.paddd(X_SPARE, n, m);
        // Too large or too small: the sum has a sign that neither operand has.
        self.pxor(X_OTHER, n, X_SPARE);
        self.pxor(x(V1), X_SPARE, m);
        self.pand(X_OTHER, X_OTHER, x(V1));
        self.held(d, n);
    }

    fn subtract_held(&mut self, d: Hard, n: Hard, m: Place) {
        self.psubd(X_SPARE, n, m);
        self.pxor(X_OTHER, n, X_SPARE);
        self.pxor(x(V1), n, m);
        self.pand(X_OTHER, X_OTHER, x(V1));
        self.held(d, n);
    }

    fn held(&mut self, d: Hard, n: Hard) {
        self.shift_parts(2, 4, x(V1), n, 31);
        self.pxor(x(V1), x(V1), ABSOLUTE);
        self.choose(d, X_SPARE, x(V1), X_OTHER);
    }

    fn add_below(&mut self, d: Hard, n: Hard, m: Place) {
        self.pcmpeqd(X_SPARE, X_SPARE, X_SPARE);
        self.pxor(X_SPARE, X_SPARE, m);
        self.pminud(X_SPARE, X_SPARE, n);
        self.paddd(d, X_SPARE, m);
    }

    fn subtract_above(&mut self, d: Hard, n: Hard, m: Place) {
        self.pmaxud(X_SPARE, n, m);
        self.psubd(d, X_SPARE, m);
    }
}
