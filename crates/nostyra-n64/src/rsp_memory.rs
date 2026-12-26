//! How the RSP moves vectors between its registers and its data memory.

use crate::rsp_core::Core;
use crate::vector::Lanes;

/// The bytes of a vector as one number, the first one on top.
#[inline(always)]
fn join(v: &Lanes) -> u128 {
    v.iter().fold(0, |all, lane| all << 16 | u128::from(*lane))
}

#[inline(always)]
fn split(all: u128) -> Lanes {
    std::array::from_fn(|i| (all >> (112 - 16 * i)) as u16)
}

/// Bits of the first `16 - n` bytes. `n` is not 0.
#[inline(always)]
fn after(n: u32) -> u128 {
    u128::MAX << (8 * n)
}

impl Core {
    #[inline(always)]
    fn line(&mut self, at: u32) -> &mut [u8; 16] {
        &mut self.dmem.as_chunks_mut().0[at as usize >> 4 & 0xFF]
    }

    /// The bytes from an address up to the end of its 16 go to the beginning of a register.
    #[inline(always)]
    pub fn load_begin(&mut self, register: u8, at: u32) {
        let (n, line) = (at & 15, u128::from_be_bytes(*self.line(at)));
        let v = &mut self.vector.v[usize::from(register & 31)];
        *v = split(line << (8 * n) | join(v) & !after(n));
    }

    /// The bytes before an address, from the beginning of its 16 on, go to the end of a
    /// register.
    #[inline(always)]
    pub fn load_rest(&mut self, register: u8, at: u32) {
        let (n, line) = (at & 15, u128::from_be_bytes(*self.line(at)));
        if n != 0 {
            let v = &mut self.vector.v[usize::from(register & 31)];
            *v = split(line >> (8 * (16 - n)) | join(v) & after(n));
        }
    }

    #[inline(always)]
    pub fn store_begin(&mut self, register: u8, at: u32) {
        let (n, v) = (at & 15, join(&self.vector.v[usize::from(register & 31)]));
        let line = self.line(at);
        let old = u128::from_be_bytes(*line);
        *line = (v >> (8 * n) | old & !(u128::MAX >> (8 * n))).to_be_bytes();
    }

    #[inline(always)]
    pub fn store_rest(&mut self, register: u8, at: u32) {
        let (n, v) = (at & 15, join(&self.vector.v[usize::from(register & 31)]));
        if n != 0 {
            let line = self.line(at);
            let old = u128::from_be_bytes(*line);
            *line = (v << (8 * (16 - n)) | old & u128::MAX >> (8 * n)).to_be_bytes();
        }
    }

    /// Copies `count` bytes to a register from byte `first` on, as far as it goes.
    #[inline(never)]
    fn load_run(&mut self, register: u8, first: usize, at: u32, count: u32) {
        for n in 0..(count as usize).min(16 - first) {
            let byte = self.dmem[(at as usize + n) & 0xFFF];
            set_lane_byte(
                &mut self.vector.v[usize::from(register & 31)],
                first + n,
                byte,
            );
        }
    }

    /// Copies `count` bytes from a register, beginning anew at its end.
    #[inline(never)]
    fn store_run(&mut self, register: u8, first: usize, at: u32, count: u32) {
        for n in 0..count as usize {
            let byte = lane_byte(&self.vector.v[usize::from(register & 31)], first + n);
            self.dmem[(at as usize + n) & 0xFFF] = byte;
        }
    }

    #[inline(never)]
    pub fn load_vector(&mut self, opcode: u32) {
        let base = self.r[(opcode >> 21 & 31) as usize];
        let vt = (opcode >> 16 & 31) as u8;
        let first = (opcode >> 7 & 15) as usize;
        let offset = ((opcode << 25) as i32 >> 25) as u32;
        let at = |scale: u32| base.wrapping_add(offset << scale);
        match opcode >> 11 & 31 {
            kind @ 0..=3 => self.load_run(vt, first, at(kind), 1 << kind),
            4 => {
                let at = at(4);
                self.load_run(vt, first, at, 16 - (at & 15));
            }
            5 => {
                let at = at(4);
                let count = at & 15;
                let first = first + 16 - count as usize;
                if first < 16 {
                    self.load_run(vt, first, at & !15, count);
                }
            }
            kind @ 6..=9 => {
                // Packed: every byte, or every second or fourth, becomes a lane.
                let (scale, step, shift) = match kind {
                    6 => (3, 1, 8),
                    7 => (3, 1, 7),
                    8 => (4, 2, 7),
                    _ => (4, 4, 7),
                };
                let at = at(scale);
                let (line, start) = (at & !7, (at & 7) as usize + 16 - first);
                let byte = |n: usize| {
                    let place = (start + n * step) & 15;
                    u16::from(self.dmem[(line as usize + place) & 0xFFF]) << shift
                };
                let lanes: Lanes = if kind == 9 {
                    // Only eight bytes are written.
                    let mut lanes = self.vector.v[usize::from(vt)];
                    for place in first..(first + 8).min(16) {
                        // The element turns the line, the upper half back again.
                        let n = place / 2;
                        let value = byte(n + n / 4 * 2).to_be_bytes();
                        set_lane_byte(&mut lanes, place, value[place % 2]);
                    }
                    lanes
                } else {
                    std::array::from_fn(byte)
                };
                self.vector.v[usize::from(vt)] = lanes;
            }
            11 => {
                // Eight registers get one lane each.
                let at = at(4);
                let line = at & !7;
                let start = first + (at as usize & 8);
                for n in 0..8 {
                    let register = usize::from(vt & !7) | ((first / 2 + n) & 7);
                    for half in 0..2 {
                        let place = (start + n * 2 + half) & 15;
                        let byte = self.dmem[(line as usize + place) & 0xFFF];
                        set_lane_byte(&mut self.vector.v[register], n * 2 + half, byte);
                    }
                }
            }
            _ => {}
        }
    }

    #[inline(never)]
    pub fn store_vector(&mut self, opcode: u32) {
        let base = self.r[(opcode >> 21 & 31) as usize];
        let vt = (opcode >> 16 & 31) as u8;
        let first = (opcode >> 7 & 15) as usize;
        let offset = ((opcode << 25) as i32 >> 25) as u32;
        let at = |scale: u32| base.wrapping_add(offset << scale);
        match opcode >> 11 & 31 {
            kind @ 0..=3 => self.store_run(vt, first, at(kind), 1 << kind),
            4 => {
                let at = at(4);
                self.store_run(vt, first, at, 16 - (at & 15));
            }
            5 => {
                let at = at(4);
                let count = at & 15;
                self.store_run(vt, first + 16 - count as usize, at & !15, count);
            }
            kind @ (6 | 7) => {
                let at = at(3);
                let v = self.vector.v[usize::from(vt)];
                for n in 0..8 {
                    // The upper eight elements are stored in the other way.
                    let place = (first + n) & 15;
                    let shift = if (place < 8) == (kind == 6) { 8 } else { 7 };
                    self.dmem[(at as usize + n) & 0xFFF] = (v[place & 7] >> shift) as u8;
                }
            }
            8 => {
                let at = at(4);
                let v = self.vector.v[usize::from(vt)];
                let (line, start) = (at & !7, at as usize & 7);
                for n in 0..8 {
                    let place = first + n * 2;
                    let value =
                        u16::from_be_bytes([lane_byte(&v, place), lane_byte(&v, place + 1)]);
                    let to = line as usize + ((start + n * 2) & 15);
                    self.dmem[to & 0xFFF] = (value >> 7) as u8;
                }
            }
            9 => {
                let at = at(4);
                let v = self.vector.v[usize::from(vt)];
                let (line, start) = (at & !7, at as usize & 7);
                // Only some elements give anything sensible.
                let lanes: [usize; 4] = match first {
                    0 | 15 => [0, 1, 2, 3],
                    1 => [6, 7, 4, 5],
                    4 => [1, 2, 3, 0],
                    5 => [7, 4, 5, 6],
                    8 => [4, 5, 6, 7],
                    11 => [3, 0, 1, 2],
                    12 => [5, 6, 7, 4],
                    _ => [8; 4],
                };
                for (n, lane) in lanes.into_iter().enumerate() {
                    let value = v.get(lane).copied().unwrap_or(0);
                    let to = line as usize + ((start + n * 4) & 15);
                    self.dmem[to & 0xFFF] = (value >> 7) as u8;
                }
            }
            10 => {
                let at = at(4);
                let (line, start) = (at & !7, at as usize & 7);
                let v = self.vector.v[usize::from(vt)];
                for n in 0..16 {
                    let to = line as usize + ((start + n) & 15);
                    self.dmem[to & 0xFFF] = lane_byte(&v, first + n);
                }
            }
            11 => {
                let at = at(4);
                let (line, start) = (at & !7, at as usize & 7);
                for n in 0..8 {
                    let register = usize::from(vt & !7) | ((first / 2 + n) & 7);
                    let value = self.vector.v[register][n].to_be_bytes();
                    for (half, byte) in value.into_iter().enumerate() {
                        let to = line as usize + ((start + n * 2 + half) & 15);
                        self.dmem[to & 0xFFF] = byte;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Byte `n` of a register, in the order of the console.
#[inline(always)]
pub fn lane_byte(v: &Lanes, n: usize) -> u8 {
    let lane = v[n >> 1 & 7];
    if n & 1 == 0 {
        (lane >> 8) as u8
    } else {
        lane as u8
    }
}

#[inline(always)]
pub fn set_lane_byte(v: &mut Lanes, n: usize, byte: u8) {
    let lane = &mut v[n >> 1 & 7];
    *lane = if n & 1 == 0 {
        *lane & 0x00FF | u16::from(byte) << 8
    } else {
        *lane & 0xFF00 | u16::from(byte)
    };
}
