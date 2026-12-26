//! IMA-ADPCM: four bits say how a sample differs from the one before.

use nostyra_core_kit::state_fields;

#[rustfmt::skip]
const STEPS: [u16; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
    2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630,
    9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

/// What the ADPCM decoder remembers.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Decoder {
    pub value: i16,
    step: u8,
}

state_fields!(Decoder: value, step);

impl Decoder {
    /// The word in front of the samples.
    pub fn new(header: u32) -> Self {
        Self {
            value: header as i16,
            step: (header >> 16 & 127).min(STEPS.len() as u32 - 1) as u8,
        }
    }

    /// The next sample: 4 bits.
    pub fn take(&mut self, bits: u32) {
        let step = i32::from(STEPS[usize::from(self.step) % STEPS.len()]);
        let mut change = step >> 3;
        for (bit, part) in [(1, step >> 2), (2, step >> 1), (4, step)] {
            if bits & bit != 0 {
                change += part;
            }
        }
        let value = i32::from(self.value);
        self.value = if bits & 8 == 0 {
            (value + change).min(0x7FFF) as i16
        } else {
            (value - change).max(-0x7FFF) as i16
        };
        let next = match bits & 7 {
            0..=3 => self.step.saturating_sub(1),
            more => self.step + 2 * (more as u8 - 3),
        };
        self.step = next.min(STEPS.len() as u8 - 1);
    }

    pub fn repair(&mut self) {
        self.step = self.step.min(STEPS.len() as u8 - 1);
    }
}
