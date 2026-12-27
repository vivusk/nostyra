//! Music in ATRAC3: 1024 samples of two sides out of a block of bytes.
//!
//! The format of the stream is described at <https://wiki.multimedia.cx/index.php/ATRAC3>.
//! What is missing there (which value a code stands for, scales, gains, and all about blocks
//! whose sides share what they have in common) was measured with streams of our own, by
//! listening to what FFmpeg makes of them.
//!
//! What comes from a stream is not trusted: every count has a limit, and a block that cannot
//! be read is silent. There are only sums and products of `f32`, which IEEE 754 defines
//! exactly, so that samples are the same everywhere.

#[cfg(test)]
use Decoder as MusicDecoder;
#[cfg(test)]
#[path = "../../tests/atrac3/mod.rs"]
mod pieces;
mod synthesis;
#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::h264::bits::Bits;
use crate::h264::Trouble;
use crate::maths::exp2;
pub(crate) use synthesis::sync_samples;
use synthesis::{Channel, BAND};

/// Samples of a side in a block.
pub const SAMPLES: usize = 1024;
const BANDS: usize = SAMPLES / BAND;
/// The coefficients of tones come in pieces of this size.
const PIECE: usize = 64;
/// The bits that a unit begins with, and those of a second one that shares its block.
const HEAD: (u32, u32) = (0x28, 6);
const SECOND_HEAD: (u32, u32) = (3, 2);

/// How many coefficients have the same scale.
const WIDTHS: [u8; 32] = [
    8, 8, 8, 8, 8, 8, 8, 8, 16, 16, 16, 16, 16, 16, 16, 16, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32,
    64, 64, 64, 64, 128, 128,
];

/// How values are written, by the number of the table. The first one has none.
struct Table {
    /// What stands for a coefficient as large as its scale.
    one: f32,
    /// Bits of a value without a code.
    plain: u32,
    /// How many codes there are of each length, from 1 bit on. Codes of the same length
    /// follow each other, and each length goes on where the last one ended.
    codes: [u8; 8],
    /// What codes stand for, without the 0 that comes first. A value is followed by the same
    /// one below 0.
    values: &'static [u8],
}

const fn table(one: f32, plain: u32, codes: [u8; 8], values: &'static [u8]) -> Table {
    Table {
        one,
        plain,
        codes,
        values,
    }
}

const TABLES: [Table; 7] = [
    // Its codes stand for pairs.
    table(1.5, 2, [1, 0, 2, 2, 4, 0, 0, 0], &[]),
    table(2.5, 3, [1, 0, 4, 0, 0, 0, 0, 0], &[1, 2]),
    table(3.5, 3, [1, 0, 2, 4, 0, 0, 0, 0], &[1, 2, 3]),
    table(4.5, 4, [1, 0, 2, 2, 4, 0, 0, 0], &[1, 2, 3, 4]),
    table(7.5, 4, [0, 1, 2, 6, 2, 4, 0, 0], &[1, 2, 3, 7, 4, 5, 6]),
    table(
        15.5,
        5,
        [0, 0, 1, 8, 6, 8, 8, 0],
        &[1, 2, 3, 15, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14],
    ),
    table(
        31.5,
        6,
        [0, 0, 1, 2, 10, 16, 14, 20],
        &[
            31, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
            24, 25, 26, 27, 28, 29, 30,
        ],
    ),
];
const PAIRS: [[i32; 2]; 9] = [
    [0, 0],
    [0, 1],
    [0, -1],
    [1, 0],
    [-1, 0],
    [1, 1],
    [1, -1],
    [-1, 1],
    [-1, -1],
];

impl Table {
    /// The place of the next code in the table.
    fn code(&self, bits: &mut Bits<'_>) -> Result<usize, Trouble> {
        let (mut code, mut first, mut before) = (0, 0, 0);
        for count in self.codes {
            code = code << 1 | usize::from(bits.flag()?);
            first <<= 1;
            let count = usize::from(count);
            if code < first + count {
                return Ok(before + code - first);
            }
            first += count;
            before += count;
        }
        Err(Trouble::Damaged)
    }

    /// Adds values to coefficients.
    fn read(
        &self,
        bits: &mut Bits<'_>,
        is_plain: bool,
        scale: u32,
        to: &mut [f32],
    ) -> Result<(), Trouble> {
        let step = exp2((scale as f32 - 15.0) / 3.0) / self.one;
        if self.values.is_empty() && !is_plain {
            for to in to.chunks_mut(2) {
                let pair = PAIRS.get(self.code(bits)?).ok_or(Trouble::Damaged)?;
                for (to, &value) in to.iter_mut().zip(pair) {
                    *to += value as f32 * step;
                }
            }
            return Ok(());
        }
        for to in to {
            let value = if is_plain {
                let unused = 32 - self.plain;
                (bits.number(self.plain)? << unused) as i32 >> unused
            } else {
                match self.code(bits)? {
                    0 => 0,
                    code => {
                        let value = self.values.get((code - 1) / 2).ok_or(Trouble::Damaged)?;
                        i32::from(*value) * if code % 2 == 1 { 1 } else { -1 }
                    }
                }
            };
            *to += value as f32 * step;
        }
        Ok(())
    }
}

/// Where a band gets louder or quieter.
#[derive(Clone, Copy, Default)]
struct Gains {
    count: u8,
    /// Up to a place in units of 8 samples, a power of 2 (plus 11).
    points: [[u8; 2]; 7],
}

state_fields!(Gains: count, points);

impl Gains {
    fn read(bits: &mut Bits<'_>) -> Result<Self, Trouble> {
        let mut gains = Self::default();
        let count = bits.number(3)?;
        for i in 0..count as usize {
            gains.points[i] = [15 - bits.number(4)? as u8, bits.number(5)? as u8];
            if i > 0 && gains.points[i][1] <= gains.points[i - 1][1] {
                return Err(Trouble::Damaged);
            }
        }
        gains.count = count as u8;
        Ok(gains)
    }

    fn repair(&mut self) {
        self.count = self.count.min(7);
        self.points = self.points.map(|[power, end]| [power.min(15), end.min(31)]);
    }
}

/// What a unit holds: the coefficients of the four bands, and how loud each of them is.
struct Unit {
    spectrum: [f32; SAMPLES],
    gains: [Gains; BANDS],
}

impl Unit {
    const SILENT: Self = Self {
        spectrum: [0.0; SAMPLES],
        gains: [Gains {
            count: 0,
            points: [[0; 2]; 7],
        }; BANDS],
    };

    fn read(bits: &mut Bits<'_>, (head, size): (u32, u32)) -> Result<Self, Trouble> {
        if bits.number(size)? != head {
            return Err(Trouble::Damaged);
        }
        let mut unit = Self::SILENT;
        let bands = bits.number(2)? as usize + 1;
        for gains in &mut unit.gains[..bands] {
            *gains = Gains::read(bits)?;
        }
        unit.read_tones(bits, bands)?;
        unit.read_rest(bits)?;
        Ok(unit)
    }

    /// Single tones, which would make everything around them louder.
    fn read_tones(&mut self, bits: &mut Bits<'_>, bands: usize) -> Result<(), Trouble> {
        let count = bits.number(5)?;
        if count == 0 {
            return Ok(());
        }
        let coding = bits.number(2)?;
        if coding == 2 {
            return Err(Trouble::Damaged);
        }
        for _ in 0..count {
            let mut has_tones = [false; BANDS];
            for has_tones in &mut has_tones[..bands] {
                *has_tones = bits.flag()?;
            }
            let length = bits.number(3)? as usize + 1;
            let table = bits.number(3)? as usize;
            if table < 2 {
                return Err(Trouble::Damaged);
            }
            let is_plain = if coding == 3 {
                bits.flag()?
            } else {
                coding == 1
            };
            for piece in 0..bands * BAND / PIECE {
                if !has_tones[piece * PIECE / BAND] {
                    continue;
                }
                for _ in 0..bits.number(3)? {
                    let scale = bits.number(6)?;
                    let from = piece * PIECE + bits.number(6)? as usize;
                    let to = &mut self.spectrum[from..(from + length).min(SAMPLES)];
                    TABLES[table - 1].read(bits, is_plain, scale, to)?;
                }
            }
        }
        Ok(())
    }

    /// Everything else.
    fn read_rest(&mut self, bits: &mut Bits<'_>) -> Result<(), Trouble> {
        let count = bits.number(5)? as usize + 1;
        let is_plain = bits.flag()?;
        let mut tables = [0; 32];
        for table in &mut tables[..count] {
            *table = bits.number(3)? as usize;
        }
        let mut scales = [0; 32];
        for (scale, &table) in scales.iter_mut().zip(&tables) {
            if table != 0 {
                *scale = bits.number(6)?;
            }
        }
        let mut rest = &mut self.spectrum[..];
        for ((width, table), scale) in WIDTHS.into_iter().zip(tables).zip(scales) {
            let (to, after) = rest.split_at_mut(width.into());
            if table != 0 {
                TABLES[table - 1].read(bits, is_plain, scale, to)?;
            }
            rest = after;
        }
        Ok(())
    }
}

/// How the two sides are made of what they have in common and of the rest.
#[derive(Clone, Copy)]
struct Sharing {
    /// Which side is louder in the upper three bands, and the part of the other one in 7ths.
    is_left_louder: bool,
    weight: u8,
    /// The number of a matrix for each band.
    matrices: [u8; BANDS],
}

state_fields!(Sharing: is_left_louder, weight, matrices);

/// Parts of the first and of the second unit in the left and in the right side.
const MATRICES: [[[f32; 2]; 2]; 4] = [
    [[0.0, 2.0], [2.0, -2.0]],
    [[2.0, 2.0], [0.0, -2.0]],
    [[1.0, 1.0], [1.0, -1.0]],
    [[1.0, 1.0], [1.0, -1.0]],
];
/// Samples of a band until a change is complete.
const CHANGE: usize = 8;

impl Default for Sharing {
    fn default() -> Self {
        Self {
            is_left_louder: false,
            weight: 7,
            matrices: [3; BANDS],
        }
    }
}

impl Sharing {
    fn read(bits: &mut Bits<'_>) -> Result<Self, Trouble> {
        let mut sharing = Self {
            is_left_louder: bits.flag()?,
            weight: bits.number(3)? as u8,
            ..Self::default()
        };
        for matrix in &mut sharing.matrices {
            *matrix = bits.number(2)? as u8;
        }
        Ok(sharing)
    }

    fn matrix(&self, band: usize) -> [[f32; 2]; 2] {
        let mut matrix = MATRICES[usize::from(self.matrices[band] & 3)];
        if band > 0 {
            let part = f32::from(self.weight.min(7)) / 7.0;
            let mut volumes = [part, (2.0 - part * part).sqrt()];
            if self.is_left_louder {
                volumes.reverse();
            }
            for (side, volume) in matrix.iter_mut().zip(volumes) {
                *side = side.map(|part| part * volume);
            }
        }
        matrix
    }
}

/// How a stream is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Format {
    /// Bytes of a block.
    pub block: u32,
    /// The two sides share what they have in common.
    pub is_shared: bool,
    /// There is one side only, and it is heard on both.
    pub is_single: bool,
}

state_fields!(Format: block, is_shared, is_single);

/// The largest block.
pub const MOST_BLOCK: usize = 384;

impl Format {
    /// Whether there are streams like that.
    pub fn is_known(&self) -> bool {
        // Those that PPSSPP takes.
        let blocks: &[u32] = if self.is_single {
            &[96, 152, 192]
        } else if self.is_shared {
            &[192]
        } else {
            &[152, 192, 304, MOST_BLOCK as u32]
        };
        blocks.contains(&self.block)
    }
}

/// What is left of the last blocks.
#[derive(Default)]
pub struct Decoder {
    channels: [Channel; 2],
    /// Of the last two blocks, the newer one last. They are heard one block later than what
    /// is next to them in the stream.
    sharing: [Sharing; 2],
}

impl StateItem for Decoder {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("channels", &mut self.channels);
        codec.field("sharing", &mut self.sharing);
    }
}

impl Decoder {
    /// The next samples. If the block cannot be read there are some as well: the end of the
    /// last ones.
    pub fn decode(
        &mut self,
        format: Format,
        block: &[u8],
    ) -> (Result<(), Trouble>, [[i16; 2]; SAMPLES]) {
        let (units, sharing, result) = match read(format, block) {
            Ok((units, sharing)) => (units, sharing, Ok(())),
            Err(trouble) => ([Unit::SILENT; 2], self.sharing[1], Err(trouble)),
        };
        if format.is_single {
            let mut bands = [[0.0; BAND]; BANDS];
            self.channels[0].make_bands(&units[0], &mut bands);
            let side = self.channels[0].join_bands(&bands);
            return (result, side.map(|sample| [sample; 2]));
        }
        let mut bands = [[[0.0; BAND]; BANDS]; 2];
        for ((channel, unit), bands) in self.channels.iter_mut().zip(&units).zip(&mut bands) {
            channel.make_bands(unit, bands);
        }
        if format.is_shared {
            self.share(&mut bands);
            self.sharing = [self.sharing[1], sharing];
        }
        let [left, right] = &bands;
        let left = self.channels[0].join_bands(left);
        let right = self.channels[1].join_bands(right);
        (result, std::array::from_fn(|i| [left[i], right[i]]))
    }

    /// Makes two sides of two units.
    fn share(&self, [first, second]: &mut [[[f32; BAND]; BANDS]; 2]) {
        for (band, (first, second)) in first.iter_mut().zip(second).enumerate() {
            let [old, new] = self.sharing.map(|sharing| sharing.matrix(band));
            for (i, (first, second)) in first.iter_mut().zip(second).enumerate() {
                let part = i.min(CHANGE) as f32 / CHANGE as f32;
                let side = |side: usize| {
                    let [a, b] = [0, 1].map(|i| old[side][i] * (1.0 - part) + new[side][i] * part);
                    a * *first + b * *second
                };
                (*first, *second) = (side(0), side(1));
            }
        }
    }
}

fn read(format: Format, block: &[u8]) -> Result<([Unit; 2], Sharing), Trouble> {
    if !format.is_known() || block.len() != format.block as usize {
        return Err(Trouble::Damaged);
    }
    if format.is_single {
        let unit = Unit::read(&mut Bits::new(block), HEAD)?;
        return Ok(([unit, Unit::SILENT], Sharing::default()));
    }
    if !format.is_shared {
        let (first, second) = block.split_at(block.len() / 2);
        let [first, second] = [first, second].map(|unit| Unit::read(&mut Bits::new(unit), HEAD));
        return Ok(([first?, second?], Sharing::default()));
    }
    // The second one begins at the end, and goes backwards byte by byte.
    let first = Unit::read(&mut Bits::new(block), HEAD)?;
    let mut backwards = block.to_vec();
    backwards.reverse();
    let mut bits = Bits::new(&backwards);
    let sharing = Sharing::read(&mut bits)?;
    Ok(([first, Unit::read(&mut bits, SECOND_HEAD)?], sharing))
}
