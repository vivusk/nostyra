//! Unpacks one line of a sprite's source data and brings it to its size on the screen.

use crate::bus::Ram;

/// Pens in the longest packet.
const PACKET: usize = 16;
/// 254 bytes with one bit per pixel, and room for a whole packet at the end.
const MOST_PENS: usize = 254 * 8 + PACKET;

/// A line of source data as pens, with what the engine needs to know to tell its time.
pub struct SourceLine {
    pens: [u8; MOST_PENS],
    count: usize,
    /// How many bytes and packets the line has.
    pub bytes: usize,
    pub packets: usize,
}

/// Takes groups of bits off a line. One that ends in the very last bit gets lost: a bug that
/// makes programs add a byte of zeros to such lines.
struct Bits<'a> {
    ram: &'a Ram,
    at: u16,
    /// Bits not taken yet, and those of them that are in `buffer`, at its top.
    left: u32,
    buffered: u32,
    buffer: u64,
}

impl Bits<'_> {
    #[inline(always)]
    fn take(&mut self, count: u32) -> Option<u8> {
        if self.left <= count {
            return None;
        }
        self.left -= count;
        self.buffer(count);
        Some(self.next(count))
    }

    /// Makes `next` possible for `count` bits, 32 at most.
    #[inline(always)]
    fn buffer(&mut self, count: u32) {
        if self.buffered < count {
            let next = u32::from_be_bytes(std::array::from_fn(|i| {
                self.ram[usize::from(self.at.wrapping_add(i as u16))]
            }));
            self.at = self.at.wrapping_add(4);
            self.buffer |= u64::from(next) << (32 - self.buffered);
            self.buffered += 32;
        }
    }

    /// The same as `take` for bits that are in `buffer` and not counted in `left` any more.
    #[inline(always)]
    fn next(&mut self, count: u32) -> u8 {
        let value = (self.buffer >> (64 - count)) as u8;
        self.buffer <<= count;
        self.buffered -= count;
        value
    }

    /// Takes `length` groups of `count` bits if there are that many.
    #[inline(always)]
    fn has_run(&mut self, length: usize, count: u32) -> bool {
        let all = length as u32 * count;
        let there = self.left > all;
        if there {
            self.left -= all;
        }
        there
    }
}

impl SourceLine {
    pub fn new() -> Self {
        Self {
            pens: [0; MOST_PENS],
            count: 0,
            bytes: 0,
            packets: 0,
        }
    }

    pub fn pens(&self) -> &[u8] {
        &self.pens[..self.count.min(MOST_PENS)]
    }

    /// Reads `bytes` bytes at `at`. `palette` turns pen numbers of the sprite into those of
    /// the screen.
    pub fn read(
        &mut self,
        ram: &Ram,
        at: u16,
        bytes: usize,
        depth: u32,
        literal: bool,
        palette: &[u8; 16],
    ) {
        self.bytes = bytes;
        self.packets = 0;
        let mut bits = Bits {
            ram,
            at,
            left: 8 * bytes as u32,
            buffered: 0,
            buffer: 0,
        };
        let pen = |index: u8| palette[usize::from(index & 15)];
        let mut count = 0;
        if literal {
            for slot in &mut self.pens {
                let Some(index) = bits.take(depth) else {
                    break;
                };
                *slot = pen(index);
                count += 1;
            }
            self.count = count;
            return;
        }
        // A packet of zeros ends the line.
        while let Some(head @ 1..) = bits.take(5) {
            self.packets += 1;
            let length = usize::from(head & 15) + 1;
            // This cannot be exceeded by a line that fits.
            let Some(slots) = self
                .pens
                .get_mut(count..)
                .and_then(|slots| slots.first_chunk_mut::<PACKET>())
            else {
                break;
            };
            if head & 0x10 == 0 {
                let Some(index) = bits.take(depth) else {
                    break;
                };
                // What is too much does not count.
                *slots = [pen(index); PACKET];
                count += length;
            } else if bits.has_run(length, depth) {
                for slots in slots[..length].chunks_mut(PACKET / 2) {
                    bits.buffer(slots.len() as u32 * depth);
                    for slot in slots {
                        *slot = pen(bits.next(depth));
                    }
                }
                count += length;
            } else {
                for slot in slots {
                    let Some(index) = bits.take(depth) else {
                        break;
                    };
                    *slot = pen(index);
                    count += 1;
                }
                break;
            }
        }
        self.count = count;
    }
}

/// The pixels of one line on the screen.
pub struct Row {
    /// Pens by position on the screen.
    pub pens: [u8; Row::WIDTH],
    /// The part that the sprite covers.
    pub from: usize,
    pub to: usize,
    /// How many source pens it took, up to the edge of the screen.
    pub used: usize,
}

impl Row {
    pub const WIDTH: usize = 160;

    pub fn new() -> Self {
        Self {
            pens: [0; Self::WIDTH],
            from: 0,
            to: 0,
            used: 0,
        }
    }

    /// Lays `pens` out from `x` on, to the left or the right, until the screen ends. Each
    /// adds `size` (1/256 pixels) to `sum`; whole pixels are painted. `x` must not lie beyond
    /// the edge towards which it goes.
    pub fn lay_out(&mut self, pens: &[u8], x: i32, left: bool, size: u16, sum: u16) {
        const WIDTH: i32 = Row::WIDTH as i32;
        // Positions from the edge where the direction starts.
        let start = if left { WIDTH - 1 - x } else { x };
        let mut at = start;
        self.used = pens.len();
        if size == 0x100 && sum < 0x100 {
            // The usual case: pixel for pixel.
            let skipped = (-start).max(0) as usize;
            let pens = pens.get(skipped..).unwrap_or(&[]);
            let from = start.clamp(0, WIDTH) as usize;
            let count = pens.len().min(Self::WIDTH - from);
            if start as i64 + (self.used as i64) > i64::from(WIDTH) {
                self.used = (WIDTH - start) as usize;
            }
            self.set_range(from, from + count, left);
            let target = &mut self.pens[self.from..self.to];
            if left {
                for (target, &pen) in target.iter_mut().rev().zip(pens) {
                    *target = pen;
                }
            } else {
                target.copy_from_slice(&pens[..count]);
            }
            return;
        }
        let mut sum = sum;
        for (index, &pen) in pens.iter().enumerate() {
            sum = sum.wrapping_add(size);
            let count = i32::from(sum >> 8);
            sum &= 0xFF;
            let (from, to) = (at.max(0), (at + count).min(WIDTH));
            at += count;
            if from < to {
                let (from, to) = (from as usize, to as usize);
                let range = if left {
                    Self::WIDTH - to..Self::WIDTH - from
                } else {
                    from..to
                };
                // Mostly one or two pixels, for which `fill` is slow.
                for slot in &mut self.pens[range] {
                    *slot = pen;
                }
            }
            if at > WIDTH {
                self.used = index + 1;
                break;
            }
        }
        let from = start.clamp(0, WIDTH) as usize;
        let to = at.clamp(0, WIDTH) as usize;
        self.set_range(from, to.max(from), left);
    }

    fn set_range(&mut self, from: usize, to: usize, left: bool) {
        (self.from, self.to) = if left {
            (Self::WIDTH - to, Self::WIDTH - from)
        } else {
            (from, to)
        };
    }
}
