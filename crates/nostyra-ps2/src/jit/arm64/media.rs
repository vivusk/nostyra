//! The multimedia instructions. See `ee::media`.

use super::asm::{Lanes, Reg, ZR};
use super::block::Translator;
use super::integers::{HI1, LO1, QUAD_HI, QUAD_LO, SHIFT};
use super::vectors::{V0, V1, V2, V3};
use crate::ee::op::Op;

use Lanes::{Bytes, Doubles, Halves, Words};

const SIZES: [Lanes; 3] = [Words, Halves, Bytes];

impl Translator<'_> {
    pub fn media(&mut self, op: Op) -> bool {
        let (rs, rt, rd, sa) = (op.rs() as u8, op.rt() as u8, op.rd() as u8, op.sa());
        match op.function() {
            0 | 1 | 32 | 33 => self.multiply_add(op),
            4 => {
                if rd != 0 {
                    let s = self.regs.read(&mut self.asm, rs);
                    let asm = &mut self.asm;
                    asm.lsr_x_const(1, s, 32);
                    asm.cls(0, s);
                    asm.cls(1, 1);
                    let d = self.regs.write(asm, rd);
                    asm.orr_x_shifted(d, 0, 1, 32);
                }
            }
            8 => return self.media0(op),
            9 => return self.media2(op),
            16 => self.copy(rd, HI1),
            17 => self.copy(HI1, rs),
            18 => self.copy(rd, LO1),
            19 => self.copy(LO1, rs),
            24..=27 => self.multiply(op, HI1, LO1),
            40 => return self.media1(op),
            41 => return self.media3(op),
            48 => return self.both_operands(op),
            49 => {
                // The even words of `lo` and `hi` get the words of the register.
                let (asm, regs) = (&mut self.asm, &mut self.regs);
                let s = regs.read_quad(asm, rs);
                for (key, odd) in [(QUAD_LO, 0), (QUAD_HI, 1)] {
                    let old = regs.read_quad(asm, key);
                    asm.mov_q(V0, old);
                    asm.ins(V0, 0, s, odd);
                    asm.ins(V0, 2, s, odd + 2);
                    let d = regs.write_quad(asm, key);
                    asm.mov_q(d, V0);
                }
            }
            52 | 54 | 55 | 60 | 62 | 63 => {
                if rd == 0 {
                    return true;
                }
                let (lanes, by) = if op.function() < 60 {
                    (Halves, sa & 15)
                } else {
                    (Words, sa)
                };
                let t = self.regs.read_quad(&mut self.asm, rt);
                let d = self.regs.write_quad(&mut self.asm, rd);
                let asm = &mut self.asm;
                match op.function() & 3 {
                    _ if by == 0 => asm.mov_q(d, t),
                    0 => asm.shl(lanes, d, t, by),
                    2 => asm.ushr(lanes, d, t, by),
                    _ => asm.sshr(lanes, d, t, by),
                }
            }
            _ => return false,
        }
        true
    }

    /// The operands and the goal of an instruction on whole registers.
    fn quads(&mut self, op: Op) -> (Reg, Reg, Reg) {
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let s = regs.read_quad(asm, op.rs() as u8);
        let t = regs.read_quad(asm, op.rt() as u8);
        let d = match op.rd() {
            0 => V0,
            rd => regs.write_quad(asm, rd as u8),
        };
        (s, t, d)
    }

    fn media0(&mut self, op: Op) -> bool {
        let sa = op.sa();
        if !matches!(sa, 0..=10 | 16..=27) {
            return false;
        }
        let (s, t, d) = self.quads(op);
        let asm = &mut self.asm;
        let size = SIZES[(sa as usize & 15) / 4];
        match sa {
            0 | 4 | 8 => asm.vadd(size, d, s, t),
            1 | 5 | 9 => asm.vsub(size, d, s, t),
            2 | 6 | 10 => asm.cmgt(size, d, s, t),
            3 | 7 => asm.smax(size, d, s, t),
            16 | 20 | 24 => asm.sqadd(size, d, s, t),
            17 | 21 | 25 => asm.sqsub(size, d, s, t),
            18 | 22 | 26 => asm.zip1(size, d, t, s),
            _ => asm.uzp1(size, d, t, s),
        }
        true
    }

    fn media1(&mut self, op: Op) -> bool {
        let sa = op.sa();
        if !matches!(sa, 1..=7 | 10 | 16..=18 | 20..=22 | 24..=27) {
            return false;
        }
        if sa == 27 && self.shift.is_none() {
            return self.funnel(op);
        }
        let (s, t, d) = self.quads(op);
        let asm = &mut self.asm;
        let size = SIZES[(sa as usize & 15) / 4];
        match sa {
            1 | 5 => asm.sqabs(size, d, t),
            2 | 6 | 10 => asm.cmeq(size, d, s, t),
            3 | 7 => asm.smin(size, d, s, t),
            4 => {
                asm.vsub(Halves, V1, s, t);
                asm.vadd(Halves, V2, s, t);
                asm.ins_d(V1, 1, V2, 1);
                asm.mov_q(d, V1);
            }
            16 | 20 | 24 => asm.uqadd(size, d, s, t),
            17 | 21 | 25 => asm.uqsub(size, d, s, t),
            27 => match self.shift {
                Some(by @ 1..) => asm.ext(d, t, s, by),
                _ => asm.mov_q(d, t),
            },
            _ => asm.zip2(size, d, t, s),
        }
        true
    }

    /// `qfsrv` by a number of bytes that only the running program knows.
    fn funnel(&mut self, op: Op) -> bool {
        let by = self.regs.read32(&mut self.asm, SHIFT);
        let (s, t, d) = self.quads(op);
        let asm = &mut self.asm;
        // The places 0 to 15, moved on by that number, in two registers side by side.
        asm.set_x(0, 0x0706_0504_0302_0100);
        asm.ins_x(V3, 0, 0);
        asm.set_x(0, 0x0F0E_0D0C_0B0A_0908);
        asm.ins_x(V3, 1, 0);
        asm.put(0x4E01_0C00 | by << 5 | V0);
        asm.vadd(Bytes, V3, V3, V0);
        asm.mov_q(V1, t);
        asm.mov_q(V2, s);
        asm.tbl_two(d, V1, V3);
        true
    }

    fn media2(&mut self, op: Op) -> bool {
        let (rd, sa) = (op.rd() as u8, op.sa());
        match sa {
            8 | 9 => {
                if rd != 0 {
                    let key = if sa == 8 { QUAD_HI } else { QUAD_LO };
                    let s = self.regs.read_quad(&mut self.asm, key);
                    let d = self.regs.write_quad(&mut self.asm, rd);
                    self.asm.mov_q(d, s);
                }
                return true;
            }
            16 | 20 | 28 => {
                self.multiply_halves(op);
                return true;
            }
            10 | 14 | 18 | 19 | 26 | 27 | 30 | 31 => {}
            _ => return false,
        }
        let (s, t, d) = self.quads(op);
        let asm = &mut self.asm;
        match sa {
            10 => {
                asm.ext(V1, s, s, 8);
                asm.zip1(Halves, d, t, V1);
            }
            14 => asm.zip1(Doubles, d, t, s),
            18 => asm.and_q(d, s, t),
            19 => asm.eor_q(d, s, t),
            26 | 27 => {
                // The halves of each part turned around; then two of them back.
                asm.put(0x4E60_0800 | t << 5 | V1);
                if sa == 26 {
                    // h2 h1 h0 h3: the turned ones moved on by one half.
                    asm.shl(Doubles, V2, V1, 48);
                    asm.ushr(Doubles, V1, V1, 16);
                    asm.orr_q(V1, V1, V2);
                }
                asm.mov_q(d, V1);
            }
            30 => {
                asm.mov_q(V1, t);
                asm.ins(V1, 0, t, 2);
                asm.ins(V1, 2, t, 0);
                asm.mov_q(d, V1);
            }
            _ => {
                asm.mov_q(V1, t);
                asm.ins(V1, 0, t, 1);
                asm.ins(V1, 1, t, 2);
                asm.ins(V1, 2, t, 0);
                asm.mov_q(d, V1);
            }
        }
        true
    }

    fn media3(&mut self, op: Op) -> bool {
        let (rs, sa) = (op.rs() as u8, op.sa());
        match sa {
            8 | 9 => {
                let key = if sa == 8 { QUAD_HI } else { QUAD_LO };
                let s = self.regs.read_quad(&mut self.asm, rs);
                let d = self.regs.write_quad(&mut self.asm, key);
                self.asm.mov_q(d, s);
                return true;
            }
            10 | 14 | 18 | 19 | 26 | 27 | 30 => {}
            _ => return false,
        }
        let (s, t, d) = self.quads(op);
        let asm = &mut self.asm;
        match sa {
            10 => {
                // Even halves of the one, and the other's even ones in the odd places.
                asm.trn1(Halves, d, t, s);
            }
            14 => asm.zip2(Doubles, d, s, t),
            18 => asm.orr_q(d, s, t),
            19 => {
                asm.orr_q(d, s, t);
                asm.not_q(d, d);
            }
            26 => {
                // h0 h2 h1 h3 of each part.
                asm.uzp1(Halves, V1, t, t);
                asm.uzp2(Halves, V2, t, t);
                asm.zip1(Words, d, V1, V2);
            }
            27 => {
                // Half 0 and half 4, each four times.
                asm.trn1(Halves, V1, t, t);
                asm.trn1(Words, d, V1, V1);
            }
            _ => {
                asm.mov_q(V1, t);
                asm.ins(V1, 1, t, 2);
                asm.ins(V1, 2, t, 1);
                asm.mov_q(d, V1);
            }
        }
        true
    }

    /// `pmulth`, `pmaddh`, `pmsubh`.
    fn multiply_halves(&mut self, op: Op) {
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let s = regs.read_quad(asm, op.rs() as u8);
        let t = regs.read_quad(asm, op.rt() as u8);
        asm.smull_h(V0, s, t);
        asm.smull2_h(V1, s, t);
        // Products 0, 1, 4, 5 belong to `lo`, 2, 3, 6, 7 to `hi`.
        asm.zip1(Doubles, V2, V0, V1);
        asm.zip2(Doubles, V3, V0, V1);
        let onto = op.sa() != 28;
        let old = [QUAD_LO, QUAD_HI].map(|key| if onto { regs.read_quad(asm, key) } else { ZR });
        let new = [QUAD_LO, QUAD_HI].map(|key| regs.write_quad(asm, key));
        for i in 0..2 {
            let product = [V2, V3][i];
            match op.sa() {
                16 => asm.vadd(Words, new[i], old[i], product),
                20 => asm.vsub(Words, new[i], old[i], product),
                _ => asm.mov_q(new[i], product),
            }
        }
        if op.rd() != 0 {
            let d = regs.write_quad(asm, op.rd() as u8);
            asm.trn1(Words, d, new[0], new[1]);
        }
    }

    fn both_operands(&mut self, op: Op) -> bool {
        if !matches!(op.sa(), 0 | 1 | 3 | 4) {
            return false;
        }
        if op.rd() == 0 {
            return true;
        }
        let (asm, regs) = (&mut self.asm, &mut self.regs);
        let low = regs.read_quad(asm, QUAD_LO);
        let high = regs.read_quad(asm, QUAD_HI);
        let d = regs.write_quad(asm, op.rd() as u8);
        match op.sa() {
            0 => asm.trn1(Words, d, low, high),
            1 => asm.trn2(Words, d, low, high),
            sa => {
                if sa == 3 {
                    asm.uzp1(Halves, V1, low, high);
                } else {
                    // Held to 16 bits: narrowed into the lower half, then the upper.
                    asm.put(0x0E61_4800 | low << 5 | V1);
                    asm.put(0x4E61_4800 | high << 5 | V1);
                }
                // l0 l2 l4 l6 h0 h2 h4 h6 becomes l0 l2 h0 h2 l4 l6 h4 h6.
                asm.mov_q(V2, V1);
                asm.ins(V2, 1, V1, 2);
                asm.ins(V2, 2, V1, 1);
                asm.mov_q(d, V2);
            }
        }
        true
    }
}
