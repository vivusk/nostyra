//! The other computer's processor, an R3000A, run by an interpreter. Interrupts are looked
//! at between instructions that are not in a delay slot, and only when something happened.

use super::Side;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Cpu {
    pub r: [u32; 32],
    pub hi: u32,
    pub lo: u32,
    pub pc: u32,
}

kept!(Cpu { r, hi, lo, pc });

pub const V0: usize = 2;
pub const A0: usize = 4;
pub const GP: usize = 28;
pub const SP: usize = 29;
pub const RA: usize = 31;

/// Instructions with this in the upper six bits exist on no such processor. The loader puts
/// them where a program enters the system: the number of a library and of its function.
pub const CALL: u32 = 0xFC00_0000;

/// Why the processor stopped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// Its time is over, or something is to be looked at.
    Time,
    /// The program calls the system; the program counter still points there.
    Call(u32),
}

impl Side {
    /// Runs for up to `budget` instructions, one a cycle. Gives how many it ran.
    pub fn run_cpu(&mut self, budget: u32) -> (u32, Stop) {
        self.look = false;
        let mut left = budget;
        while left > 0 && !self.look {
            let pc = self.cpu.pc;
            let code = self.fetch(pc);
            left -= 1;
            self.used = budget - left;
            let (s, t) = ((code >> 21 & 31) as usize, (code >> 16 & 31) as usize);
            let r = &self.cpu.r;
            let near = pc
                .wrapping_add(4)
                .wrapping_add((code as i16 as i32 as u32) << 2);
            let goal = match code >> 26 {
                0 if code & 0x3E == 8 => {
                    let goal = r[s];
                    if code & 1 != 0 {
                        self.cpu.r[(code >> 11 & 31) as usize] = pc.wrapping_add(8);
                        self.cpu.r[0] = 0;
                    }
                    goal
                }
                1 => {
                    let taken = ((r[s] as i32) < 0) == (t & 1 == 0);
                    if t & 0x1E == 0x10 {
                        self.cpu.r[RA] = pc.wrapping_add(8);
                    }
                    if taken {
                        near
                    } else {
                        pc.wrapping_add(8)
                    }
                }
                kind @ (2 | 3) => {
                    if kind == 3 {
                        self.cpu.r[RA] = pc.wrapping_add(8);
                    }
                    pc.wrapping_add(4) & 0xF000_0000 | (code & 0x03FF_FFFF) << 2
                }
                kind @ 4..=7 => {
                    let taken = match kind {
                        4 => r[s] == r[t],
                        5 => r[s] != r[t],
                        6 => r[s] as i32 <= 0,
                        _ => r[s] as i32 > 0,
                    };
                    if taken {
                        near
                    } else {
                        pc.wrapping_add(8)
                    }
                }
                0x3F => return (budget - left - 1, Stop::Call(code & 0x03FF_FFFF)),
                _ => {
                    self.cpu.pc = pc.wrapping_add(4);
                    self.step(code);
                    continue;
                }
            };
            let slot = self.fetch(pc.wrapping_add(4));
            left = left.saturating_sub(1);
            self.cpu.pc = goal;
            self.step(slot);
        }
        (budget - left, Stop::Time)
    }

    #[inline(always)]
    fn fetch(&self, pc: u32) -> u32 {
        let at = (pc & (super::MEMORY as u32 - 4)) as usize;
        let b = &self.memory[at..at + 4];
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    /// An instruction that is no branch.
    #[inline(always)]
    fn step(&mut self, code: u32) {
        let (s, t, d) = (
            (code >> 21 & 31) as usize,
            (code >> 16 & 31) as usize,
            (code >> 11 & 31) as usize,
        );
        let signed = code as i16 as i32 as u32;
        let r = &mut self.cpu.r;
        let at = r[s].wrapping_add(signed);
        match code >> 26 {
            0 => {
                self.special(code, [s, t, d]);
                return;
            }
            8 | 9 => r[t] = at,
            10 => r[t] = u32::from((r[s] as i32) < signed as i32),
            11 => r[t] = u32::from(r[s] < signed),
            12 => r[t] = r[s] & (code & 0xFFFF),
            13 => r[t] = r[s] | code & 0xFFFF,
            14 => r[t] = r[s] ^ code & 0xFFFF,
            15 => r[t] = code << 16,
            // The system takes care of what the control registers are for.
            16 => {
                if s == 0 {
                    r[t] = 0;
                }
            }
            32 => {
                let value = self.read8(at) as i8 as u32;
                self.cpu.r[t] = value;
            }
            33 => {
                let value = self.read16(at) as i16 as u32;
                self.cpu.r[t] = value;
            }
            34 => {
                let (word, shift) = (self.read32(at & !3), (at & 3) * 8);
                let kept = self.cpu.r[t] & (0x00FF_FFFF >> shift);
                self.cpu.r[t] = kept | word << (24 - shift);
            }
            35 => {
                let value = self.read32(at);
                self.cpu.r[t] = value;
            }
            36 => {
                let value = u32::from(self.read8(at));
                self.cpu.r[t] = value;
            }
            37 => {
                let value = u32::from(self.read16(at));
                self.cpu.r[t] = value;
            }
            38 => {
                let (word, shift) = (self.read32(at & !3), (at & 3) * 8);
                let kept = self.cpu.r[t] & !(u32::MAX >> shift);
                self.cpu.r[t] = kept | word >> shift;
            }
            40 => {
                let value = r[t] as u8;
                self.write8(at, value);
            }
            41 => {
                let value = r[t] as u16;
                self.write16(at, value);
            }
            42 => {
                let (value, shift) = (r[t], (at & 3) * 8);
                let kept = self.read32(at & !3) & !(u32::MAX >> (24 - shift));
                self.write32(at & !3, kept | value >> (24 - shift));
            }
            43 => {
                let value = r[t];
                self.write32(at, value);
            }
            46 => {
                let (value, shift) = (r[t], (at & 3) * 8);
                let kept = self.read32(at & !3) & !(u32::MAX << shift);
                self.write32(at & !3, kept | value << shift);
            }
            _ => self.stray(code),
        }
        self.cpu.r[0] = 0;
    }

    #[inline(always)]
    fn special(&mut self, code: u32, [s, t, d]: [usize; 3]) {
        let cpu = &mut self.cpu;
        let (a, b, shift) = (cpu.r[s], cpu.r[t], code >> 6 & 31);
        let value = match code & 63 {
            0 => b << shift,
            2 => b >> shift,
            3 => (b as i32 >> shift) as u32,
            4 => b << (a & 31),
            6 => b >> (a & 31),
            7 => (b as i32 >> (a & 31)) as u32,
            16 => cpu.hi,
            17 => return cpu.hi = a,
            18 => cpu.lo,
            19 => return cpu.lo = a,
            24 => {
                let product = i64::from(a as i32) * i64::from(b as i32);
                (cpu.hi, cpu.lo) = ((product >> 32) as u32, product as u32);
                return;
            }
            25 => {
                let product = u64::from(a) * u64::from(b);
                (cpu.hi, cpu.lo) = ((product >> 32) as u32, product as u32);
                return;
            }
            26 => {
                (cpu.lo, cpu.hi) = if b == 0 {
                    (if (a as i32) < 0 { 1 } else { u32::MAX }, a)
                } else {
                    let (a, b) = (a as i32, b as i32);
                    (a.wrapping_div(b) as u32, a.wrapping_rem(b) as u32)
                };
                return;
            }
            27 => {
                (cpu.lo, cpu.hi) = match a.checked_div(b) {
                    Some(quotient) => (quotient, a % b),
                    None => (u32::MAX, a),
                };
                return;
            }
            32 | 33 => a.wrapping_add(b),
            34 | 35 => a.wrapping_sub(b),
            36 => a & b,
            37 => a | b,
            38 => a ^ b,
            39 => !(a | b),
            42 => u32::from((a as i32) < b as i32),
            43 => u32::from(a < b),
            _ => return self.stray(code),
        };
        cpu.r[d] = value;
        cpu.r[0] = 0;
    }

    fn stray(&mut self, code: u32) {
        let pc = self.cpu.pc;
        self.note(|| format!("no instruction: {code:08X} before {pc:08X}"));
    }
}
