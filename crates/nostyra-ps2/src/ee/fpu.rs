//! Instructions of the floating-point unit.

use super::cpu::fcr31;
use super::op::Op;
use crate::console::Console;
use crate::float;

const SIGN: u32 = 0x8000_0000;

impl Console {
    pub(super) fn floating(&mut self, op: Op) {
        let (rt, fs, fd) = (op.rt(), op.rd(), op.sa() as usize);
        let cpu = &mut self.cpu;
        match op.rs() {
            0 => cpu.set32(rt, cpu.fpr[fs]),
            2 => {
                let value = if fs == 31 { cpu.fcr31 } else { 0x2E00 };
                cpu.set32(rt, value);
            }
            4 => cpu.fpr[fs] = cpu.r32(rt),
            6 if fs == 31 => cpu.fcr31 = cpu.r32(rt) & 0x0083_C078 | 0x0100_0001,
            6 => {}
            16 => self.single(op),
            20 if op.function() == 32 => cpu.fpr[fd] = float::from_integer(cpu.fpr[fs], 0),
            _ => self.stray(op.0),
        }
    }

    fn single(&mut self, op: Op) {
        self.single_as(op.function(), op);
    }

    #[inline(always)]
    pub(super) fn single_as(&mut self, function: u32, op: Op) {
        let cpu = &mut self.cpu;
        let fd = op.sa() as usize;
        let (s, t) = (cpu.fpr[op.rd()], cpu.fpr[op.rt()]);
        let result = match function {
            0 => float::add(s, t),
            1 => float::subtract(s, t),
            2 => float::multiply(s, t),
            3 => {
                cpu.fcr31 &= !(fcr31::INVALID | fcr31::DIVIDED_BY_ZERO);
                if float::operand(t) & !SIGN == 0 {
                    // Zero by zero is invalid; both give the largest number.
                    cpu.fcr31 |= if float::operand(s) & !SIGN == 0 {
                        fcr31::INVALID | fcr31::STICKY_INVALID
                    } else {
                        fcr31::DIVIDED_BY_ZERO | fcr31::STICKY_DIVIDED
                    };
                    (s ^ t) & SIGN | float::LARGEST
                } else {
                    float::divide(s, t)
                }
            }
            4 => {
                cpu.fcr31 &= !(fcr31::INVALID | fcr31::DIVIDED_BY_ZERO);
                if float::operand(t) & !SIGN == 0 {
                    t & SIGN
                } else {
                    if t & SIGN != 0 {
                        cpu.fcr31 |= fcr31::INVALID | fcr31::STICKY_INVALID;
                    }
                    float::root(t)
                }
            }
            5 => s & !SIGN,
            6 => s,
            7 => s ^ SIGN,
            22 => {
                cpu.fcr31 &= !(fcr31::INVALID | fcr31::DIVIDED_BY_ZERO);
                if float::operand(t) & !SIGN == 0 {
                    cpu.fcr31 |= fcr31::DIVIDED_BY_ZERO | fcr31::STICKY_DIVIDED;
                    (s ^ t) & SIGN | float::LARGEST
                } else {
                    if t & SIGN != 0 {
                        cpu.fcr31 |= fcr31::INVALID | fcr31::STICKY_INVALID;
                    }
                    float::divide(s, float::root(t))
                }
            }
            24 => return cpu.acc = float::add(s, t),
            25 => return cpu.acc = float::subtract(s, t),
            26 => return cpu.acc = float::multiply(s, t),
            28 => float::add(cpu.acc, float::multiply(s, t)),
            29 => float::subtract(cpu.acc, float::multiply(s, t)),
            30 => return cpu.acc = float::add(cpu.acc, float::multiply(s, t)),
            31 => return cpu.acc = float::subtract(cpu.acc, float::multiply(s, t)),
            36 => float::to_integer(s, 0),
            40 => float::larger(s, t),
            41 => float::smaller(s, t),
            48 | 50 | 52 | 54 => {
                let (s, t) = (float::order_of_value(s), float::order_of_value(t));
                let holds = match function {
                    48 => false,
                    50 => s == t,
                    52 => s < t,
                    _ => s <= t,
                };
                cpu.fcr31 = cpu.fcr31 & !fcr31::CONDITION | u32::from(holds) << 23;
                return;
            }
            _ => return self.stray(op.0),
        };
        self.cpu.fpr[fd] = result;
    }
}
