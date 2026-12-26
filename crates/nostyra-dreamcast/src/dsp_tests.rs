//! The program that is made ready has to do what the manual says step by step.

use super::*;
use crate::memory::zeroed;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }
}

/// Flycast, asked with a program of our own, has the same form.
#[test]
fn memory_has_the_sign_the_repeats_and_eleven_bits() {
    for (value, short) in [
        (0, 0x6000),
        (-1, 0xE7FF),
        (0x7FF, 0x67FF),
        (0x800, 0x5800),
        (0x40_0000, 0x0000),
        (-0x40_0000, 0x8800),
        (0x7F_FFFF, 0x07FF),
        (-0x80_0000, 0x8000),
        (-0x65_9600, 0x834D),
    ] {
        assert_eq!(to_short(value), short, "{value:X}");
    }
    for short in 0..=u16::MAX {
        let value = from_short(short);
        assert_eq!(value, signed(value, 24));
        if short >> 11 & 15 <= 12 {
            assert_eq!(to_short(value), short);
        }
    }
}

/// Does each step as it stands in the program, without getting anything ready.
fn run_simply(dsp: &mut Dsp, registers: &[u16], ring: u16, lanes: &[i32], ram: &mut SoundRam) {
    let word = |offset: usize| i32::from(registers[offset / 4]);
    for (i, lane) in lanes.iter().enumerate() {
        dsp.inputs[0x20 + i] = signed(lane << 4, 24);
    }
    let mut landing = [None; STEPS + 2];
    for i in 0..STEPS {
        let bits = |k: usize, high: usize, low: usize| {
            word(0x3400 + 16 * i + 4 * k) as usize >> low & ((2 << (high - low)) - 1)
        };
        if let Some(value) = landing[i] {
            dsp.arrived = value;
        }
        let turn = |at: usize, count: u32| (at + count as usize) % STEPS;
        let input = dsp.inputs[bits(1, 12, 7)];
        let kept = dsp.kept[turn(bits(0, 15, 9), dsp.count)];
        let last = dsp.sum;
        let clamp = |value: i32| value.clamp(-0x80_0000, 0x7F_FFFF);
        let shift = bits(2, 5, 4);
        let out = match shift {
            0 => clamp(last),
            1 => clamp(2 * last),
            2 => signed(2 * last, 24),
            _ => signed(last, 24),
        };
        let x = if bits(1, 15, 15) != 0 { input } else { kept };
        let y = match bits(1, 14, 13) {
            0 => dsp.fraction,
            1 => signed(word(0x3000 + 4 * i) >> 3, 13),
            2 => dsp.factor >> 7,
            _ => dsp.factor & 0xFFF,
        };
        let b = match (bits(2, 1, 1), bits(2, 0, 0)) {
            (1, _) => 0,
            (_, 1) => last,
            _ => kept,
        };
        let b = if bits(2, 2, 2) != 0 { -b } else { b };
        dsp.sum = signed(((i64::from(x) * i64::from(y)) >> 12) as i32 + b, 26);
        if bits(1, 6, 6) != 0 {
            dsp.inputs[bits(1, 5, 1)] = dsp.arrived;
        }
        if bits(0, 8, 8) != 0 {
            dsp.kept[turn(bits(0, 7, 1), dsp.count)] = out;
        }
        if bits(2, 12, 12) != 0 {
            dsp.results[bits(2, 11, 8)] = (out >> 8) as i16;
        }
        if i % 2 == 1 {
            let mask = (0x2000 << (ring >> 13 & 3)) - 1;
            let mut place = word(0x3200 + 4 * bits(3, 14, 9)) + bits(3, 7, 7) as i32;
            if bits(3, 8, 8) != 0 {
                place += dsp.address;
            }
            let place = if bits(2, 15, 15) != 0 {
                place & 0xFFFF
            } else {
                place.wrapping_add(dsp.count as i32) & mask
            };
            let place = (usize::from(ring & 0xFFF) * 0x800 + 2 * place as usize) % SOUND_RAM;
            let is_plain = bits(3, 15, 15) != 0;
            if bits(2, 13, 13) != 0 {
                let short = u16::from_le_bytes([ram.0[place], ram.0[place + 1]]);
                landing[i + 2] = Some(if is_plain {
                    i32::from(short as i16) << 8
                } else {
                    from_short(short)
                });
            }
            if bits(2, 14, 14) != 0 {
                let short = if is_plain {
                    (out >> 8) as u16
                } else {
                    to_short(out)
                };
                ram.0[place..place + 2].copy_from_slice(&short.to_le_bytes());
            }
        }
        if bits(2, 3, 3) != 0 {
            dsp.factor = input >> 4;
        }
        if bits(2, 6, 6) != 0 {
            dsp.fraction = if shift == 3 { out & 0xFFF } else { out >> 11 };
        }
        if bits(2, 7, 7) != 0 {
            dsp.address = if shift == 3 { out >> 12 } else { input >> 16 };
        }
    }
    dsp.count = dsp.count.wrapping_sub(1);
}

#[test]
fn a_program_made_ready_does_the_same() {
    let mut registers = vec![0_u16; 0x8000 / 4];
    for seed in 0..if cfg!(debug_assertions) { 60 } else { 600 } {
        let mut random = Random(seed * 0x9E37_79B9 + 5);
        registers.fill(0);
        // Shorter ones have nothing in their last steps. Nothing there may begin to read.
        let steps = [4, 40, 126, 128][random.below(4) as usize];
        for register in &mut registers[0xC00..0xD00 + 4 * steps] {
            *register = random.next() as u16;
        }
        for step in steps.saturating_sub(2)..steps {
            registers[0xD00 + 4 * step + 2] &= !0x2000;
        }
        let ring = random.next() as u16;
        let mut rams = [0; 2].map(|_| SoundRam(zeroed!(u8, SOUND_RAM)));
        let mut dsps = [0; 2].map(|_| Dsp::new());
        for ram in &mut rams {
            let mut random = Random(seed + 1);
            ram.0.fill_with(|| random.next() as u8);
        }
        let [fast, simple] = &mut dsps;
        fast.prepare(&registers, ring);
        for _ in 0..200 {
            let lanes: [i32; LANES] =
                std::array::from_fn(|_| random.next() as i32 >> (8 + random.below(20)));
            fast.run(&lanes, &[], &mut [[0; 2]], &mut rams[0]);
            run_simply(simple, &registers, ring, &lanes, &mut rams[1]);
            assert_eq!(fast.results, simple.results, "seed {seed}");
        }
        assert!(fast.kept == simple.kept, "seed {seed}");
        assert!(fast.inputs == simple.inputs, "seed {seed}");
        assert!(rams[0].0 == rams[1].0, "seed {seed}");
    }
}
