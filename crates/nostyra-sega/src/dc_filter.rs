//! Keeps the middle of the sound at 0, as the capacitors of the consoles do.

/// Samples over which the middle is taken, as a power of two.
const LENGTH: u32 = 10;

/// Not part of a save state: only the ear notices it.
#[derive(Clone, Copy, Default)]
pub struct DcFilter {
    /// The middle of each side, times the length.
    middle: [i32; 2],
}

impl DcFilter {
    #[inline]
    pub fn filter(&mut self, level: [i32; 2]) -> [i16; 2] {
        std::array::from_fn(|side| {
            let middle = &mut self.middle[side];
            *middle += level[side] - (*middle >> LENGTH);
            let sample = level[side] - (*middle >> LENGTH);
            sample.clamp(-0x8000, 0x7FFF) as i16
        })
    }
}
