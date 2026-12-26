//! The lines of a picture that the machine drops.
//!
//! A program that shows 480 lines at full speed draws all of them each time, but keeps only
//! those that the beam needs next: every second one. Two such halves were drawn at different
//! times, so together they show combs wherever something moves. That is why the other half of
//! each picture is kept here. No program can see it.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::vram::{word, VRAM};

const ROW: usize = 640 * 4;
const ROWS: usize = 288;

#[derive(Default)]
struct Half {
    /// Where the lines went that the machine has kept.
    address: u32,
    lines: Vec<u8>,
    /// What those lines were. Where one has changed since, the picture is gone.
    sums: Vec<u64>,
}

/// One for each half picture that the beam shows in turns. The default has no room for any.
#[derive(Default)]
pub struct Halves {
    halves: [Half; 2],
    /// The one that is replaced next.
    oldest: u8,
}

fn sum(vram: &[u8; VRAM], start: u32, bytes: u32) -> u64 {
    (0..bytes.min(ROW as u32))
        .step_by(4)
        .fold(1, |sum: u64, at| {
            (sum ^ u64::from(word(vram, start.wrapping_add(at))))
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .rotate_left(29)
        })
}

impl Halves {
    pub fn new() -> Self {
        Self {
            halves: [0, 1].map(|_| Half {
                address: u32::MAX,
                lines: vec![0; ROW * ROWS],
                sums: vec![0; ROWS],
            }),
            oldest: 0,
        }
    }

    /// Begins with a picture whose other lines go to `address`.
    pub fn begin(&mut self, address: u32) -> &mut [u8] {
        let number = self
            .halves
            .iter()
            .position(|half| half.address == address)
            .unwrap_or(usize::from(self.oldest & 1));
        self.oldest = 1 - number as u8;
        let half = &mut self.halves[number];
        half.address = address;
        &mut half.lines[..]
    }

    /// Everything of the picture that [`Self::begin`] was for is there.
    pub fn end(&mut self, vram: &[u8; VRAM], stride: u32) {
        let half = &mut self.halves[usize::from(1 - (self.oldest & 1))];
        for (line, known) in (0..).zip(&mut half.sums) {
            *known = sum(vram, half.address.wrapping_add(line * stride), stride);
        }
    }

    /// The line that belongs after or before the one at `start`, if they are still a pair.
    pub fn line(&self, vram: &[u8; VRAM], address: u32, line: u32, stride: u32) -> Option<&[u8]> {
        let half = self.halves.iter().find(|half| half.address == address)?;
        let known = half.sums.get(line as usize)?;
        let start = address.wrapping_add(line * stride);
        (sum(vram, start, stride) == *known).then(|| &half.lines[line as usize * ROW..][..ROW])
    }
}

/// Puts a piece of a line where [`Halves::line`] finds it.
pub fn put(lines: &mut [u8], line: u32, at: u32, bytes: &[u8]) {
    let (line, at) = (line as usize, at as usize);
    if line < ROWS && at < ROW {
        let bytes = &bytes[..bytes.len().min(ROW - at)];
        lines[line * ROW + at..][..bytes.len()].copy_from_slice(bytes);
    }
}

impl StateItem for Halves {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for half in &mut self.halves {
            codec.item(&mut half.address);
            codec.bytes(&mut half.lines[..]);
            for sum in &mut half.sums {
                codec.item(sum);
            }
        }
        codec.item(&mut self.oldest);
    }
}
