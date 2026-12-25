//! BIOS functions that unpack and check memory. Those that fetch their input through
//! functions of the game are a program for the console: `bios/callbacks.c`.

use crate::bios_tables::{PITCHES, SINES, VOLUMES};
use crate::console::Console;

/// Nothing larger fits into the console.
const MOST: u32 = 1 << 23;

/// Reads the input of a function byte by byte.
struct Reader {
    at: u32,
}

impl Reader {
    fn byte<const SIDE: usize>(&mut self, console: &mut Console) -> u8 {
        let ([value], _) = console.load_any::<SIDE, 1>(self.at, 0);
        self.at = self.at.wrapping_add(1);
        value
    }

    fn word<const SIDE: usize>(&mut self, console: &mut Console) -> u32 {
        let (value, _) = console.load_any::<SIDE, 4>(self.at & !3, 0);
        self.at = self.at.wrapping_add(4);
        u32::from_le_bytes(value)
    }
}

impl Console {
    /// Runs one of the functions. The cycles it takes, or `None` if it is none of them.
    pub(crate) fn unpack<const SIDE: usize>(&mut self, number: u32, r: [u32; 4]) -> Option<u64> {
        let source = Reader { at: r[0] };
        let written = match number {
            0x0E => return Some(self.sum_up::<SIDE>(r)),
            0x10 => self.unpack_bits::<SIDE>(source, r[1], r[2]),
            0x11 => self.unpack_lz::<SIDE>(source, r[1]),
            0x14 => self.unpack_runs::<SIDE>(source, r[1]),
            0x16 => self.add_up::<SIDE, 1>(source, r[1]),
            0x18 => self.add_up::<SIDE, 2>(source, r[1]),
            _ => return None,
        };
        // Loops of about this length, over memory that is mostly in the cache.
        Some(u64::from(written) * 12 + 40)
    }

    /// Values from the ARM7's tables for its sound driver.
    pub(crate) fn look_up(number: u32, index: u32) -> u32 {
        let index = index as usize;
        match number {
            0x1A => SINES.get(index).map_or(0, |&value| value.into()),
            0x1B => PITCHES.get(index).map_or(0, |&value| value.into()),
            _ => VOLUMES.get(index).map_or(0, |&value| value.into()),
        }
    }

    fn put_byte<const SIDE: usize>(&mut self, address: u32, value: u8) {
        self.store_any::<SIDE, 1>(address, [value], 0);
    }

    /// CRC-16.
    fn sum_up<const SIDE: usize>(&mut self, r: [u32; 4]) -> u64 {
        let mut source = Reader { at: r[1] & !1 };
        let size = r[2] & !1 & (MOST - 1);
        let (mut sum, mut last) = (r[0] as u16, [0; 2]);
        for _ in 0..size / 2 {
            last = [0; 2].map(|_: u8| source.byte::<SIDE>(self));
            sum = crate::startup::checksum(sum, &last);
        }
        let cpu = &mut self.cores[SIDE].cpu;
        cpu.r[0] = sum.into();
        if size != 0 {
            cpu.r[3] = u16::from_le_bytes(last).into();
        }
        u64::from(size) * 30
    }

    fn unpack_bits<const SIDE: usize>(
        &mut self,
        mut source: Reader,
        mut target: u32,
        form: u32,
    ) -> u32 {
        let mut form = Reader { at: form };
        let sizes = form.word::<SIDE>(self);
        let offset = form.word::<SIDE>(self);
        let (length, from, to) = (sizes & 0xFFFF, sizes >> 16 & 0xFF, sizes >> 24);
        if !matches!(from, 1 | 2 | 4 | 8) || !matches!(to, 1 | 2 | 4 | 8 | 16 | 32) {
            return 0;
        }
        let (mut word, mut have, mut written) = (0u32, 0, 0);
        for _ in 0..length {
            let byte = u32::from(source.byte::<SIDE>(self));
            for unit in 0..8 / from {
                let value = byte >> (unit * from) & ((1 << from) - 1);
                let value = if value != 0 || offset >> 31 != 0 {
                    value.wrapping_add(offset & 0x7FFF_FFFF)
                } else {
                    0
                };
                word |= value << have;
                have += to;
                if have >= 32 {
                    self.store_any::<SIDE, 4>(target & !3, word.to_le_bytes(), 0);
                    target = target.wrapping_add(4);
                    (word, have) = (0, 0);
                    written += 4;
                }
            }
        }
        written
    }

    fn unpack_lz<const SIDE: usize>(&mut self, mut source: Reader, target: u32) -> u32 {
        let size = (source.word::<SIDE>(self) >> 8).min(MOST);
        let mut written = 0;
        while written < size {
            let flags = source.byte::<SIDE>(self);
            for block in (0..8).rev() {
                if written >= size {
                    break;
                }
                if flags >> block & 1 == 0 {
                    let byte = source.byte::<SIDE>(self);
                    self.put_byte::<SIDE>(target.wrapping_add(written), byte);
                    written += 1;
                    continue;
                }
                let [high, low] = [0; 2].map(|_: u8| u32::from(source.byte::<SIDE>(self)));
                let back = ((high & 15) << 8 | low) + 1;
                for _ in 0..((high >> 4) + 3).min(size - written) {
                    let at = target.wrapping_add(written);
                    let ([byte], _) = self.load_any::<SIDE, 1>(at.wrapping_sub(back), 0);
                    self.put_byte::<SIDE>(at, byte);
                    written += 1;
                }
            }
        }
        size
    }

    fn unpack_runs<const SIDE: usize>(&mut self, mut source: Reader, target: u32) -> u32 {
        let size = (source.word::<SIDE>(self) >> 8).min(MOST);
        let mut written = 0;
        while written < size {
            let flag = source.byte::<SIDE>(self);
            let is_run = flag & 0x80 != 0;
            let count = u32::from(flag & 0x7F) + if is_run { 3 } else { 1 };
            let run = if is_run { source.byte::<SIDE>(self) } else { 0 };
            for _ in 0..count.min(size - written) {
                let byte = if is_run {
                    run
                } else {
                    source.byte::<SIDE>(self)
                };
                self.put_byte::<SIDE>(target.wrapping_add(written), byte);
                written += 1;
            }
        }
        size
    }

    /// Every unit of `N` bytes is the difference to the one before.
    fn add_up<const SIDE: usize, const N: usize>(&mut self, mut source: Reader, to: u32) -> u32 {
        let size = (source.word::<SIDE>(self) >> 8).min(MOST);
        let mut sum = 0u16;
        for at in (0..size).step_by(N) {
            let bytes: [u8; 2] =
                std::array::from_fn(|i| if i < N { source.byte::<SIDE>(self) } else { 0 });
            sum = sum.wrapping_add(u16::from_le_bytes(bytes));
            let sum = sum.to_le_bytes();
            let unit: [u8; N] = std::array::from_fn(|i| sum[i & 1]);
            self.store_any::<SIDE, N>(to.wrapping_add(at), unit, 0);
        }
        size
    }
}
