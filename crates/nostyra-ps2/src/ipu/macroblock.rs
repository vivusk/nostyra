//! Decodes macroblocks. The input may run dry anywhere, so this goes in steps that either
//! take all their bits or none, and remembers where it was.
//!
//! Compared with PCEE2 on made-up macroblocks (`examples/probe`), this is the same but for
//! the last bit of the transform and two places where it keeps to the standard, as a film
//! needs: the five bits for the first quantiser of a whole slice are a code, as they are for
//! a single macroblock, and a weight belongs to its place, whichever way the scan goes.

use super::bits::Bits;
use super::colour::SAMPLES;
use super::control;
use super::tables::{tables, Codes, END, FREE, INTRA, QUANT, SCALES, SCANS};
use super::transform;

/// What comes next in the stream.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Kind,
    FieldLines,
    Scale,
    Pattern,
    /// A block begins.
    Block,
    First,
    Rest,
    /// How far it is to the next macroblock.
    Address,
    /// Zeros up to a start code.
    Search,
}

kept_choice!(Step {
    0 Kind,
    1 FieldLines,
    2 Scale,
    3 Pattern,
    4 Block,
    5 First,
    6 Rest,
    7 Address,
    8 Search,
});

/// What a run of steps ended with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    /// More input is needed.
    Dry,
    /// The samples of a macroblock are there.
    Whole,
    Over,
}

/// Something is wrong with the stream.
struct Wrong;

type Stepped = Result<Option<()>, Wrong>;

#[derive(Clone, PartialEq, Debug)]
pub struct Decoder {
    step: Step,
    /// Many macroblocks out of a stream, rather than one that the program describes.
    many: bool,
    intra: bool,
    field_lines: bool,
    has_field_flag: bool,
    scale: u8,
    pattern: u8,
    block: usize,
    at: usize,
    sum: i32,
    coefficients: [i16; 64],
    predicted: [i16; 3],
    pub samples: [i16; SAMPLES],
}

kept!(Decoder {
    step,
    many,
    intra,
    field_lines,
    has_field_flag,
    scale,
    pattern,
    block,
    at,
    sum,
    coefficients,
    predicted,
    samples
});

impl Default for Decoder {
    fn default() -> Self {
        Self {
            step: Step::Search,
            many: false,
            intra: false,
            field_lines: false,
            has_field_flag: false,
            scale: 0,
            pattern: 0,
            block: 0,
            at: 0,
            sum: 0,
            coefficients: [0; 64],
            predicted: [0; 3],
            samples: [0; SAMPLES],
        }
    }
}

/// Bits of a sequence of pictures: a code, if all of it has come.
fn code(bits: &mut Bits, codes: &Codes) -> Result<Option<super::tables::Code>, Wrong> {
    let found = codes.find(bits.peek());
    if found.bits == 0 {
        return if bits.left() < 16 {
            Ok(None)
        } else {
            Err(Wrong)
        };
    }
    Ok(bits.skip(found.bits.into()).map(|()| found))
}

/// Takes an option out of a result, or leaves because the input is dry.
macro_rules! have {
    ($value:expr) => {
        match $value {
            Some(value) => value,
            None => return Ok(None),
        }
    };
}

impl Decoder {
    /// Macroblocks without motion, one after the other, up to a start code.
    pub fn begin_many(&mut self, scale: u8, has_field_flag: bool, control: u32) {
        self.step = Step::Kind;
        self.many = true;
        self.intra = true;
        self.field_lines = false;
        self.has_field_flag = has_field_flag;
        self.scale = scale;
        self.reset_prediction(control);
    }

    /// One macroblock.
    pub fn begin_one(&mut self, [intra, reset, field_lines]: [bool; 3], scale: u8, control: u32) {
        self.many = false;
        self.intra = intra;
        self.field_lines = field_lines;
        self.scale = scale;
        if reset {
            self.reset_prediction(control);
        }
        self.pattern = 0x3F;
        self.block = 0;
        self.step = if intra { Step::Block } else { Step::Pattern };
    }

    pub fn is_possible(&self) -> bool {
        self.block < 6 && self.at <= 64 && self.scale <= 0x9F
    }

    pub fn pattern(&self) -> u32 {
        self.pattern.into()
    }

    fn reset_prediction(&mut self, control: u32) {
        self.predicted = [128 << (control >> 16 & 3); 3];
    }

    pub fn run(&mut self, bits: &mut Bits, control: &mut u32, weights: &[[u8; 64]; 2]) -> Outcome {
        loop {
            let begun = self.step;
            match self.go(bits, control, weights) {
                Ok(None) => return Outcome::Dry,
                Err(Wrong) => {
                    *control |= control::WRONG;
                    return Outcome::Over;
                }
                Ok(Some(())) => {}
            }
            if begun == Step::Search {
                return Outcome::Over;
            }
            if self.block == 6 {
                self.block = 0;
                return Outcome::Whole;
            }
        }
    }

    fn go(&mut self, bits: &mut Bits, control: &mut u32, weights: &[[u8; 64]; 2]) -> Stepped {
        let tables = tables();
        match self.step {
            Step::Kind => {
                let picture = (*control >> 24 & 7).clamp(1, 4) as usize - 1;
                let kind = have!(code(bits, &tables.types[picture])?).value;
                if kind & INTRA == 0 {
                    return Err(Wrong);
                }
                self.pattern = 0x3F;
                self.step = match (self.has_field_flag, kind & QUANT != 0) {
                    (true, true) => Step::FieldLines,
                    (true, false) => {
                        // The scale does not follow: remembered by the sign.
                        self.scale |= 0x80;
                        Step::FieldLines
                    }
                    (false, true) => Step::Scale,
                    (false, false) => Step::Block,
                };
            }
            Step::FieldLines => {
                self.field_lines = have!(bits.take(1)) != 0;
                self.step = if self.scale & 0x80 != 0 {
                    self.scale &= 0x7F;
                    Step::Block
                } else {
                    Step::Scale
                };
            }
            Step::Scale => {
                self.scale = have!(bits.take(5)) as u8;
                self.step = Step::Block;
            }
            Step::Pattern => {
                self.pattern = have!(code(bits, &tables.patterns)?).value as u8;
                self.step = Step::Block;
            }
            Step::Block => {
                self.coefficients = [0; 64];
                self.at = 0;
                self.sum = 0;
                if self.pattern >> (5 - self.block) & 1 == 0 {
                    self.finish_block();
                } else {
                    self.step = if self.intra { Step::First } else { Step::Rest };
                }
            }
            Step::First => {
                have!(self.first(bits, *control)?);
                self.step = Step::Rest;
            }
            Step::Rest => return self.rest(bits, *control, weights),
            Step::Address => {
                // Slices end with the zeros of a start code.
                if bits.peek() >> 9 == 0 {
                    if bits.left() < 23 {
                        return Ok(None);
                    }
                    self.step = Step::Search;
                    return Ok(Some(()));
                }
                let next = have!(code(bits, &tables.address)?).value;
                if next == 1 {
                    self.step = Step::Kind;
                } else if next < 0x22 {
                    return Err(Wrong);
                }
            }
            // Codes never begin with as many zeros.
            Step::Search if !self.many && bits.left() < 8 => return Ok(None),
            Step::Search if !self.many && bits.peek() >> 24 != 0 => {}
            Step::Search => {
                have!(bits.skip(bits.odd()));
                loop {
                    if bits.left() < 32 {
                        return Ok(None);
                    }
                    match bits.peek() >> 8 {
                        0 => have!(bits.skip(8)),
                        1 => {
                            *control |= control::START_CODE;
                            break;
                        }
                        _ => return Err(Wrong),
                    }
                }
            }
        }
        Ok(Some(()))
    }

    /// The first coefficient of a block without motion: a difference to the one before.
    fn first(&mut self, bits: &mut Bits, control: u32) -> Stepped {
        let part = self.block.saturating_sub(3);
        let size = tables().sizes[usize::from(part > 0)].find(bits.peek());
        if size.bits == 0 {
            return if bits.left() < 16 {
                Ok(None)
            } else {
                Err(Wrong)
            };
        }
        let (length, count) = (usize::from(size.bits), size.value as usize);
        if bits.left() < length + count {
            return Ok(None);
        }
        have!(bits.skip(length));
        let mut change = 0;
        if count > 0 {
            change = have!(bits.take(count)) as i32;
            if change >> (count - 1) == 0 {
                change -= (1 << count) - 1;
            }
        }
        let level = &mut self.predicted[part];
        *level = level.wrapping_add(change as i16);
        // Its weight depends on the precision alone.
        let value = i32::from(*level) << (3 - (control >> 16 & 3).min(3));
        self.set(0, value);
        self.at = 1;
        Ok(Some(()))
    }

    fn set(&mut self, place: usize, value: i32) {
        let value = value.clamp(-2048, 2047);
        self.sum += value;
        self.coefficients[place] = value as i16;
    }

    /// The other coefficients, up to the end of the block.
    fn rest(&mut self, bits: &mut Bits, control: u32, weights: &[[u8; 64]; 2]) -> Stepped {
        let second = self.intra && control & control::OTHER_CODES != 0;
        let old = control & control::OLD != 0;
        let codes = &tables().coefficients[usize::from(second)];
        let scan = &SCANS[usize::from(control & control::OTHER_SCAN != 0)];
        let scale = if control & control::OTHER_SCALES != 0 {
            i32::from(SCALES[usize::from(self.scale & 31)])
        } else {
            i32::from(self.scale & 31) * 2
        };
        let weights = &weights[usize::from(!self.intra)];
        loop {
            let next = bits.peek();
            let (length, zeros, level);
            if self.at == 0 && next >> 31 != 0 {
                // At the start there is no end, and a shorter code for one.
                (length, zeros) = (2, 0);
                level = if next >> 30 & 1 != 0 { -1 } else { 1 };
            } else {
                let found = codes.find(next);
                match found.zeros {
                    _ if found.bits == 0 => {
                        return if bits.left() < 16 {
                            Ok(None)
                        } else {
                            Err(Wrong)
                        };
                    }
                    END => {
                        have!(bits.skip(found.bits.into()));
                        break;
                    }
                    FREE => {
                        zeros = (next >> 20 & 63) as usize;
                        if old {
                            let short = (next >> 12) as u8 as i8;
                            let long = i32::from((next >> 4) as u8);
                            (length, level) = match short {
                                0 => (28, long),
                                -128 => (28, long - 256),
                                _ => (20, i32::from(short)),
                            };
                        } else {
                            length = 24;
                            level = (next << 12) as i32 >> 20;
                        }
                    }
                    _ => {
                        let sign = next << found.bits >> 31;
                        length = usize::from(found.bits) + 1;
                        zeros = found.zeros.into();
                        let value = i32::from(found.value);
                        level = if sign != 0 { -value } else { value };
                    }
                }
            }
            have!(bits.skip(length));
            self.at += zeros;
            if self.at > 63 {
                return Err(Wrong);
            }
            let place = usize::from(scan[self.at]);
            let weight = i32::from(weights[place]) * scale;
            let mut value = if self.intra {
                level * 2 * weight / 32
            } else {
                (level * 2 + level.signum()) * weight / 32
            };
            if old && value != 0 && value % 2 == 0 {
                value -= value.signum();
            }
            self.set(place, value);
            self.at += 1;
        }
        if !old && self.sum % 2 == 0 {
            // Keeps different decoders from drifting apart.
            self.coefficients[63] ^= 1;
        }
        self.finish_block();
        Ok(Some(()))
    }

    fn finish_block(&mut self) {
        let has = self.pattern >> (5 - self.block) & 1 != 0;
        let mut samples = if has {
            transform::samples(&self.coefficients)
        } else {
            [[0; 8]; 8]
        };
        if self.intra {
            // Nothing is added to these any more, so they are the picture's own.
            samples = samples.map(|row| row.map(|sample| sample.max(0)));
        }
        let (first, step) = match self.block {
            n @ 0..=3 if self.field_lines => ((n & 1) * 8 + (n >> 1) * 16, 32),
            n @ 0..=3 => ((n & 1) * 8 + (n >> 1) * 128, 16),
            n => (256 + (n - 4) * 64, 8),
        };
        for (i, row) in samples.iter().enumerate() {
            self.samples[first + i * step..][..8].copy_from_slice(row);
        }
        self.block += 1;
        self.step = match (self.block, self.many) {
            (6, true) => Step::Address,
            (6, false) => Step::Search,
            _ => Step::Block,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sinks below black in half of its columns, which only a difference may.
    #[test]
    fn a_whole_picture_has_no_negative_samples() {
        for (intra, lowest) in [(true, 0), (false, -256)] {
            let mut decoder = Decoder {
                intra,
                pattern: 63,
                ..Decoder::default()
            };
            decoder.coefficients[1] = 2047;
            decoder.finish_block();
            let samples = &decoder.samples[..8];
            assert_eq!(samples.iter().min(), Some(&lowest));
            assert_eq!(samples.iter().max(), Some(&255));
        }
    }
}
