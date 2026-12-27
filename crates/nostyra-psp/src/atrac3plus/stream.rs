// SPDX-License-Identifier: LGPL-2.1-or-later
//
// ATRAC3+ compatible decoder
// Copyright (c) 2010-2013 Maxim Poliakovski
//
// Ported from FFmpeg n8.0: libavcodec/atrac3plus.c. Changed: translated to safe Rust; codes are
// read bit by bit instead of by tables; a block is read into a structure of its own, and one
// that ends too early or fills more units than it has is an error; the global noise, which
// nobody uses, is not read.

//! What a block of ATRAC3+ says.

use super::tables::{
    Code, BAND_OF_UNIT, CODE_TABLES, COEFFICIENTS, FULL_TABLES, GAINS, PLACES, POWER_GROUPS,
    SCALES, SCALE_SHAPES, SCALE_WEIGHTS, SEGMENTS, SPECTRA, TONES, WORD_LENGTHS,
    WORD_LENGTH_SHAPES, WORD_LENGTH_WEIGHTS,
};
use super::{Envelope, Gain, Tones, Wave, BANDS, NOWHERE, SAMPLES, WAVES};
use crate::h264::bits::Bits;
use crate::h264::Trouble;

const UNITS: usize = 32;
/// The level of a group of bands without noise.
pub const NO_NOISE: u8 = 15;

type Read<T> = Result<T, Trouble>;

/// One of the two sides, or the only one.
pub struct Side {
    pub word_lengths: [i32; UNITS],
    pub scales: [i32; UNITS],
    tables: [i32; UNITS],
    is_second_kind: bool,
    pub spectrum: [i16; SAMPLES],
    pub noise: [u8; 5],
    pub is_steep: [bool; BANDS],
    pub gains: [Gain; BANDS],
    pub tones: [Tones; BANDS],
}

impl Default for Side {
    fn default() -> Self {
        Self {
            word_lengths: [0; UNITS],
            scales: [0; UNITS],
            tables: [0; UNITS],
            is_second_kind: false,
            spectrum: [0; SAMPLES],
            noise: [NO_NOISE; 5],
            is_steep: [false; BANDS],
            gains: [Gain::default(); BANDS],
            tones: [Tones::default(); BANDS],
        }
    }
}

/// A block: one side, or two that share what they have in common.
pub struct Block {
    pub is_single: bool,
    pub is_muted: bool,
    /// Units and bands there are, and those of them with coefficients.
    units: usize,
    pub used: usize,
    pub bands: usize,
    pub coded: usize,
    pub is_swapped: [bool; BANDS],
    pub is_negated: [bool; BANDS],
    pub sides: Box<[Side; 2]>,
    pub waves: [Wave; WAVES],
    pub is_inverted: [bool; BANDS],
}

/// The lowest bits of a number, the first of them being its sign.
fn signed(value: i32, bits: u32) -> i32 {
    value << (32 - bits) >> (32 - bits)
}

/// Bits that a number needs.
fn bits_of(value: i32) -> u32 {
    (value | 1).ilog2() + 1
}

fn number(bits: &mut Bits<'_>, count: u32) -> Read<i32> {
    Ok(bits.number(count)? as i32)
}

impl Code {
    fn read(&self, bits: &mut Bits<'_>) -> Read<i32> {
        let (mut code, mut first, mut before) = (0, 0, 0);
        for count in self.counts {
            code = code << 1 | usize::from(bits.flag()?);
            first <<= 1;
            let count = usize::from(count);
            if code < first + count {
                let value = self.values.get(before + code - first);
                return value.map(|&value| value.into()).ok_or(Trouble::Damaged);
            }
            first += count;
            before += count;
        }
        Err(Trouble::Damaged)
    }
}

/// Flags for bands: none, all, or one by one.
fn flags(bits: &mut Bits<'_>, to: &mut [bool]) -> Read<()> {
    to.fill(false);
    if bits.flag()? {
        if bits.flag()? {
            for flag in to {
                *flag = bits.flag()?;
            }
        } else {
            to.fill(true);
        }
    }
    Ok(())
}

/// Values along a shape that is stored.
fn unpack(start: i32, shape: &[i8; 9], to: &mut [i32; UNITS], count: usize) {
    if count == 0 {
        return;
    }
    to[..3].fill(start);
    for (value, &segment) in to[..count].iter_mut().zip(&SEGMENTS).skip(3) {
        *value = start - i32::from(shape[usize::from(segment) - 1]);
    }
}

fn unpack_scales(bits: &mut Bits<'_>, to: &mut [i32; UNITS], count: usize) -> Read<()> {
    let start = number(bits, 6)?;
    let shape = &SCALE_SHAPES[bits.number(6)? as usize];
    unpack(start, shape, to, count);
    Ok(())
}

/// How many values there are, and what follows them.
struct Filling {
    mode: i32,
    count: usize,
    split: usize,
}

impl Filling {
    fn read(bits: &mut Bits<'_>, units: usize, second: usize) -> Read<Self> {
        let mode = number(bits, 2)?;
        let mut filling = Self {
            mode,
            count: units,
            split: 0,
        };
        if mode != 0 {
            filling.count = bits.number(5)? as usize;
            if filling.count > units {
                return Err(Trouble::Damaged);
            }
            if mode == 3 {
                filling.split = bits.number(2)? as usize + 2 * second + 1;
            }
        }
        Ok(filling)
    }
}

/// Word lengths of a side. The second one may depend on the first.
fn word_lengths(
    bits: &mut Bits<'_>,
    units: usize,
    first: Option<&[i32; UNITS]>,
) -> Read<[i32; UNITS]> {
    let mut to = [0; UNITS];
    let second = usize::from(first.is_some());
    let mut weight = 0;
    let mut filling = Filling {
        mode: 0,
        count: units,
        split: 0,
    };
    match (number(bits, 2)?, first) {
        (0, _) => {
            for length in &mut to[..units] {
                *length = number(bits, 3)?;
            }
        }
        (1, Some(first)) => {
            filling = Filling::read(bits, units, second)?;
            if filling.count > 0 {
                let code = &WORD_LENGTHS[bits.number(2)? as usize];
                for (length, first) in to.iter_mut().zip(first).take(filling.count) {
                    *length = (first + code.read(bits)?) & 7;
                }
            }
        }
        (1, None) => {
            weight = bits.number(2)? as usize;
            filling = Filling::read(bits, units, second)?;
            if filling.count > 0 {
                let exact = bits.number(5)? as usize;
                if exact > filling.count {
                    return Err(Trouble::Damaged);
                }
                let (size, least) = (bits.number(2)?, number(bits, 3)?);
                for length in &mut to[..exact] {
                    *length = number(bits, 3)?;
                }
                for length in &mut to[exact..filling.count] {
                    *length = (least + number(bits, size)?) & 7;
                }
            }
        }
        (2, Some(first)) => {
            filling = Filling::read(bits, units, second)?;
            if filling.count > 0 {
                let code = &WORD_LENGTHS[bits.number(2)? as usize];
                to[0] = (first[0] + code.read(bits)?) & 7;
                for i in 1..filling.count {
                    let change = first[i] - first[i - 1] + code.read(bits)?;
                    to[i] = (to[i - 1] + change) & 7;
                }
            }
        }
        (2, None) => {
            filling = Filling::read(bits, units, second)?;
            if filling.count > 0 {
                let has_pairs = bits.flag()?;
                let code = &WORD_LENGTHS[bits.number(1)? as usize];
                let start = number(bits, 3)?;
                let shape = &WORD_LENGTH_SHAPES[start as usize][bits.number(4)? as usize];
                unpack(start, shape, &mut to, filling.count);
                for pair in to[..filling.count].chunks_mut(2) {
                    if has_pairs && pair.len() == 2 && bits.flag()? {
                        continue;
                    }
                    for length in pair {
                        *length = (*length + code.read(bits)?) & 7;
                    }
                }
            }
        }
        _ => {
            weight = bits.number(2)? as usize;
            filling = Filling::read(bits, units, second)?;
            if filling.count > 0 {
                let code = &WORD_LENGTHS[bits.number(2)? as usize];
                to[0] = number(bits, 3)?;
                for i in 1..filling.count {
                    to[i] = (to[i - 1] + code.read(bits)?) & 7;
                }
            }
        }
    }

    match filling.mode {
        2 => {
            for length in &mut to[filling.count..units] {
                *length = if second == 1 { number(bits, 1)? } else { 1 };
            }
        }
        3 => {
            let end = if second == 1 {
                (filling.count + filling.split).min(UNITS)
            } else {
                units.checked_sub(filling.split).ok_or(Trouble::Damaged)?
            };
            if filling.count < end {
                to[filling.count..end].fill(1);
            }
        }
        _ => {}
    }
    if weight > 0 {
        let weights = &WORD_LENGTH_WEIGHTS[3 * second + weight - 1];
        for (length, &weight) in to.iter_mut().zip(weights).take(units) {
            *length += i32::from(weight);
            if !(0..=7).contains(length) {
                return Err(Trouble::Damaged);
            }
        }
    }
    Ok(to)
}

/// Scales of a side.
fn scales(bits: &mut Bits<'_>, used: usize, first: Option<&[i32; UNITS]>) -> Read<[i32; UNITS]> {
    let mut to = [0; UNITS];
    let mut weight = 0;
    match (number(bits, 2)?, first) {
        (0, _) => {
            for scale in &mut to[..used] {
                *scale = number(bits, 6)?;
            }
        }
        (1, Some(first)) => {
            let code = &SCALES[bits.number(2)? as usize];
            for (scale, first) in to.iter_mut().zip(first).take(used) {
                *scale = (first + code.read(bits)?) & 0x3F;
            }
        }
        (1, None) => {
            weight = bits.number(2)? as usize;
            if weight == 3 {
                unpack_scales(bits, &mut to, used)?;
                let exact = bits.number(5)? as usize;
                let (size, least) = (bits.number(2)?, number(bits, 4)? - 7);
                for scale in &mut to[..exact] {
                    *scale = (*scale + number(bits, 4)? - 7) & 0x3F;
                }
                for scale in to[..used].iter_mut().skip(exact) {
                    *scale = (*scale + least + number(bits, size)?) & 0x3F;
                }
            } else {
                let exact = bits.number(5)? as usize;
                let (size, least) = (bits.number(3)?, number(bits, 6)?);
                if exact > used || size == 7 {
                    return Err(Trouble::Damaged);
                }
                for scale in &mut to[..exact] {
                    *scale = number(bits, 6)?;
                }
                for scale in &mut to[exact..used] {
                    *scale = (least + number(bits, size)?) & 0x3F;
                }
            }
        }
        (2, Some(first)) => {
            let code = &SCALES[bits.number(2)? as usize];
            to[0] = (first[0] + code.read(bits)?) & 0x3F;
            for i in 1..used {
                let change = first[i] - first[i - 1] + code.read(bits)?;
                to[i] = (to[i - 1] + change) & 0x3F;
            }
        }
        (2, None) => {
            let code = &SCALES[bits.number(2)? as usize + 4];
            unpack_scales(bits, &mut to, used)?;
            for scale in &mut to[..used] {
                *scale = (*scale + signed(code.read(bits)?, 4)) & 0x3F;
            }
        }
        (_, Some(first)) => to[..used].copy_from_slice(&first[..used]),
        (_, None) => {
            weight = bits.number(2)? as usize;
            let code = bits.number(2)? as usize;
            if weight == 3 {
                let code = &SCALES[code + 4];
                unpack_scales(bits, &mut to, used)?;
                let mut change = number(bits, 4)? + 56;
                to[0] = (to[0] + change) & 0x3F;
                for scale in &mut to[1..used] {
                    change = (change + signed(code.read(bits)?, 4)) & 0x3F;
                    *scale = (*scale + change) & 0x3F;
                }
            } else {
                to[0] = number(bits, 6)?;
                for i in 1..used {
                    to[i] = (to[i - 1] + SCALES[code].read(bits)?) & 0x3F;
                }
            }
        }
    }
    if (1..3).contains(&weight) {
        for (scale, &weight) in to.iter_mut().zip(&SCALE_WEIGHTS[weight - 1]).take(used) {
            *scale -= i32::from(weight);
            if !(0..=63).contains(scale) {
                return Err(Trouble::Damaged);
            }
        }
    }
    Ok(to)
}

/// The numbers of the code tables of a side.
fn code_tables(
    bits: &mut Bits<'_>,
    used: usize,
    is_full: bool,
    side: &mut Side,
    first: Option<&Side>,
) -> Read<()> {
    let mask = if is_full { 7 } else { 3 };
    side.is_second_kind = bits.flag()?;
    side.tables = [0; UNITS];
    let mode = number(bits, 2)?;
    if mode == 3 && first.is_none() {
        return Ok(());
    }
    let mut count = used;
    if bits.flag()? {
        count = bits.number(5)? as usize;
        if count > used {
            return Err(Trouble::Damaged);
        }
    }
    let code = &CODE_TABLES[usize::from(is_full)];
    let changes = &CODE_TABLES[if is_full { 2 } else { 0 }];
    let differences = &CODE_TABLES[if is_full { 3 } else { 0 }];
    let mut last = 0;
    for i in 0..count {
        if side.word_lengths[i] != 0 {
            side.tables[i] = match mode {
                0 => number(bits, if is_full { 3 } else { 2 })?,
                2 if i > 0 => (last + changes.read(bits)?) & mask,
                1 | 2 => code.read(bits)?,
                _ => {
                    let first = first.map_or(0, |first| first.tables[i]);
                    (first + differences.read(bits)?) & mask
                }
            };
            last = side.tables[i];
        } else if first.is_some_and(|first| first.word_lengths[i] != 0) {
            // Whether the coefficients are not those of the first side.
            side.tables[i] = number(bits, 1)?;
        }
    }
    Ok(())
}

fn coefficients(bits: &mut Bits<'_>, table: usize, to: &mut [i16]) -> Read<()> {
    let table = &SPECTRA[table];
    let code = &COEFFICIENTS[usize::from(table.code)];
    let size = u32::from(table.bits);
    let words = usize::from(table.coefficients);
    for group in to.chunks_mut(usize::from(table.group) * words) {
        if table.group != 1 && !bits.flag()? {
            continue;
        }
        for word in group.chunks_mut(words) {
            let mut value = code.read(bits)?;
            for to in word {
                let part = value & ((1 << size) - 1);
                *to = if table.is_signed {
                    signed(part, size)
                } else if part != 0 && bits.flag()? {
                    -part
                } else {
                    part
                } as i16;
                value >>= size;
            }
        }
    }
    Ok(())
}

fn spectrum(
    bits: &mut Bits<'_>,
    used: usize,
    coded: usize,
    is_full: bool,
    side: &mut Side,
    first: Option<&Side>,
) -> Read<()> {
    for unit in 0..used {
        let range = usize::from(PLACES[unit])..usize::from(PLACES[unit + 1]);
        let length = side.word_lengths[unit] as usize;
        let mut table = side.tables[unit] as usize;
        if length > 0 {
            let kind = usize::from(side.is_second_kind);
            if !is_full {
                table = FULL_TABLES[kind][length - 1][table & 3].into();
            }
            let table = (kind * 8 + table) * 7 + length - 1;
            coefficients(bits, table, &mut side.spectrum[range])?;
        } else if let Some(first) = first {
            if first.word_lengths[unit] != 0 && table == 0 {
                side.spectrum[range.clone()].copy_from_slice(&first.spectrum[range]);
                side.word_lengths[unit] = first.word_lengths[unit];
            }
        }
    }
    // The lowest units never have noise.
    if used > 2 {
        for level in &mut side.noise[..POWER_GROUPS[coded - 1].into()] {
            *level = bits.number(4)? as u8;
        }
    }
    Ok(())
}

// How the numbers of a gain change.
impl Gain {
    fn level(&self, point: usize) -> i32 {
        if point < self.count.into() {
            self.levels[point].into()
        } else {
            7
        }
    }

    fn levels_as_changes(&mut self, bits: &mut Bits<'_>) -> Read<()> {
        for i in 0..self.count.into() {
            self.levels[i] = if i == 0 {
                GAINS[2].read(bits)? as u8
            } else {
                (i32::from(self.levels[i - 1]) + GAINS[3].read(bits)?) as u8 & 0xF
            };
        }
        Ok(())
    }

    fn levels_like(&mut self, other: &Self) {
        for i in 0..self.count.into() {
            self.levels[i] = other.level(i) as u8;
        }
    }

    /// Whether the volume grows up to this point.
    fn rises(&self, point: usize) -> bool {
        self.levels[point] > self.levels[point - 1]
    }

    /// A place as a number, with as few bits as those behind the last one need.
    fn plain_place(&mut self, bits: &mut Bits<'_>, point: usize) -> Read<()> {
        let last = point
            .checked_sub(1)
            .map(|last| i32::from(self.places[last]));
        self.places[point] = match last {
            None | Some(..15) => number(bits, 5)?,
            Some(30..) => 31,
            Some(last) => last + number(bits, bits_of(30 - last))? + 1,
        } as u8;
        Ok(())
    }

    fn place_after(&mut self, point: usize, change: i32) {
        self.places[point] = (i32::from(self.places[point - 1]) + change) as u8;
    }

    fn places_as_changes(&mut self, bits: &mut Bits<'_>) -> Read<()> {
        for i in 0..self.count.into() {
            if i == 0 {
                self.places[0] = bits.number(5)? as u8;
            } else {
                let code = &GAINS[if self.rises(i) { 9 } else { 7 }];
                let change = code.read(bits)?;
                self.place_after(i, change);
            }
        }
        Ok(())
    }

    /// The first place, near that of another gain.
    fn first_place(&mut self, bits: &mut Bits<'_>, code: usize, other: &Self) -> Read<()> {
        let near = if other.count > 0 { other.places[0] } else { 0 };
        self.places[0] = (i32::from(near) + GAINS[code].read(bits)?) as u8 & 0x1F;
        Ok(())
    }

    fn place_near(
        &mut self,
        bits: &mut Bits<'_>,
        code: usize,
        point: usize,
        other: &Self,
    ) -> Read<()> {
        self.places[point] =
            (i32::from(other.places[point]) + GAINS[code].read(bits)?) as u8 & 0x1F;
        Ok(())
    }

    fn is_right(&self) -> bool {
        let places = &self.places[..self.count.into()];
        places.iter().all(|&place| place < 32) && places.windows(2).all(|two| two[0] < two[1])
    }
}

fn gain_counts(bits: &mut Bits<'_>, gains: &mut [Gain], first: Option<&[Gain; BANDS]>) -> Read<()> {
    match (number(bits, 2)?, first) {
        (0, _) => {
            for gain in gains {
                gain.count = bits.number(3)? as u8;
            }
        }
        (1, _) => {
            for gain in gains {
                gain.count = GAINS[0].read(bits)? as u8;
            }
        }
        (2, Some(first)) => {
            for (gain, first) in gains.iter_mut().zip(first) {
                gain.count = (first.count + GAINS[1].read(bits)? as u8) & 7;
            }
        }
        (2, None) => {
            let mut last = None;
            for gain in gains {
                gain.count = match last {
                    None => GAINS[0].read(bits)? as u8,
                    Some(last) => (last + GAINS[1].read(bits)? as u8) & 7,
                };
                last = Some(gain.count);
            }
        }
        (_, Some(first)) => {
            for (gain, first) in gains.iter_mut().zip(first) {
                gain.count = first.count;
            }
        }
        (_, None) => {
            let (size, least) = (bits.number(2)?, bits.number(3)?);
            for gain in gains {
                gain.count = (least + bits.number(size)?) as u8;
                if gain.count > 7 {
                    return Err(Trouble::Damaged);
                }
            }
        }
    }
    Ok(())
}

fn gain_levels(bits: &mut Bits<'_>, gains: &mut [Gain], first: Option<&[Gain; BANDS]>) -> Read<()> {
    match (number(bits, 2)?, first) {
        (0, _) => {
            for gain in gains {
                for level in &mut gain.levels[..gain.count.into()] {
                    *level = bits.number(4)? as u8;
                }
            }
        }
        (1, Some(first)) => {
            for (gain, first) in gains.iter_mut().zip(first) {
                for i in 0..gain.count.into() {
                    gain.levels[i] = (first.level(i) + GAINS[5].read(bits)?) as u8 & 0xF;
                }
            }
        }
        (1, None) => {
            for gain in gains {
                gain.levels_as_changes(bits)?;
            }
        }
        (2, Some(first)) => {
            for (gain, first) in gains.iter_mut().zip(first) {
                if gain.count == 0 {
                    continue;
                }
                if bits.flag()? {
                    gain.levels_as_changes(bits)?;
                } else {
                    gain.levels_like(first);
                }
            }
        }
        (2, None) => {
            let mut last: Option<Gain> = None;
            for gain in gains {
                match last {
                    None => gain.levels_as_changes(bits)?,
                    Some(last) => {
                        for i in 0..gain.count.into() {
                            gain.levels[i] = (last.level(i) + GAINS[4].read(bits)?) as u8 & 0xF;
                        }
                    }
                }
                last = Some(*gain);
            }
        }
        (_, Some(first)) => {
            for (gain, first) in gains.iter_mut().zip(first) {
                gain.levels_like(first);
            }
        }
        (_, None) => {
            let (size, least) = (bits.number(2)?, bits.number(4)?);
            for gain in gains {
                for level in &mut gain.levels[..gain.count.into()] {
                    *level = (least + bits.number(size)?) as u8;
                    if *level > 15 {
                        return Err(Trouble::Damaged);
                    }
                }
            }
        }
    }
    Ok(())
}

fn gain_places(bits: &mut Bits<'_>, gains: &mut [Gain], first: Option<&[Gain; BANDS]>) -> Read<()> {
    match (number(bits, 2)?, first) {
        (0, _) => {
            for gain in &mut *gains {
                for i in 0..gain.count.into() {
                    gain.plain_place(bits, i)?;
                }
            }
        }
        (1, Some(first)) => {
            for (gain, first) in gains.iter_mut().zip(first) {
                if gain.count > 0 {
                    gain.first_place(bits, 10, first)?;
                }
                for i in 1..gain.count.into() {
                    let is_there = i < first.count.into();
                    match (gain.rises(i), is_there) {
                        (rises, false) => {
                            let change = GAINS[if rises { 9 } else { 7 }].read(bits)?;
                            gain.place_after(i, change);
                        }
                        (true, true) if bits.flag()? => gain.plain_place(bits, i)?,
                        (true, true) => gain.places[i] = first.places[i],
                        (false, true) => gain.place_near(bits, 10, i, first)?,
                    }
                }
            }
        }
        (1, None) => {
            for gain in &mut *gains {
                gain.places_as_changes(bits)?;
            }
        }
        (2, Some(first)) => {
            for (gain, first) in gains.iter_mut().zip(first) {
                if gain.count == 0 {
                    continue;
                }
                if gain.count > first.count || bits.flag()? {
                    gain.places_as_changes(bits)?;
                } else {
                    gain.places = first.places;
                }
            }
        }
        (2, None) => {
            let mut last: Option<Gain> = None;
            for gain in &mut *gains {
                match last {
                    Some(last) if gain.count > 0 => {
                        gain.first_place(bits, 6, &last)?;
                        for i in 1..gain.count.into() {
                            let code = if gain.rises(i) { 8 } else { 6 };
                            if i < last.count.into() {
                                gain.place_near(bits, code, i, &last)?;
                            } else {
                                let change = GAINS[code + 1].read(bits)?;
                                gain.place_after(i, change);
                            }
                        }
                    }
                    Some(_) => {}
                    None => {
                        for i in 0..gain.count.into() {
                            gain.plain_place(bits, i)?;
                        }
                    }
                }
                last = Some(*gain);
            }
        }
        (_, Some(first)) => {
            for (gain, first) in gains.iter_mut().zip(first) {
                for i in 0..gain.count.into() {
                    if i < first.count.into() {
                        gain.places[i] = first.places[i];
                    } else {
                        gain.plain_place(bits, i)?;
                    }
                }
            }
        }
        (_, None) => {
            let (size, least) = (bits.number(2)? + 1, bits.number(5)?);
            for gain in &mut *gains {
                for (i, place) in gain.places[..gain.count.into()].iter_mut().enumerate() {
                    *place = (least + i as u32 + bits.number(size)?) as u8;
                }
            }
        }
    }
    if gains.iter().all(Gain::is_right) {
        Ok(())
    } else {
        Err(Trouble::Damaged)
    }
}

/// Where bands of a side get louder or quieter.
fn gains(bits: &mut Bits<'_>, first: Option<&[Gain; BANDS]>) -> Read<[Gain; BANDS]> {
    let mut gains = [Gain::default(); BANDS];
    if bits.flag()? {
        let coded = bits.number(4)? as usize + 1;
        let mut all = coded;
        // The bands above may be like the last one.
        if bits.flag()? {
            all = bits.number(4)? as usize + 1;
        }
        gain_counts(bits, &mut gains[..coded], first)?;
        gain_levels(bits, &mut gains[..coded], first)?;
        gain_places(bits, &mut gains[..coded], first)?;
        let last = gains[coded - 1];
        if all > coded {
            gains[coded..all].fill(last);
        }
    }
    Ok(gains)
}

/// The tones of a side, for the bands that have some of their own.
struct ToneReader<'a> {
    has_tones: &'a [bool],
    waves: &'a mut [Wave; WAVES],
    /// Waves that were given to bands.
    given: &'a mut usize,
    first: Option<&'a [Tones; BANDS]>,
}

impl ToneReader<'_> {
    fn bands<'a>(&'a self) -> impl Iterator<Item = usize> + 'a {
        (0..self.has_tones.len()).filter(|&band| self.has_tones[band])
    }

    fn envelopes(&self, bits: &mut Bits<'_>, to: &mut [Tones; BANDS]) -> Read<()> {
        let first = match self.first {
            Some(first) if bits.flag()? => Some(first),
            _ => None,
        };
        for band in self.bands() {
            to[band].pending = match first {
                Some(first) => first[band].pending,
                None => {
                    let mut place = || -> Read<u8> {
                        let is_there = bits.flag()?;
                        Ok(if is_there {
                            bits.number(5)? as u8
                        } else {
                            NOWHERE
                        })
                    };
                    Envelope {
                        start: place()?,
                        stop: place()?,
                    }
                }
            };
        }
        Ok(())
    }

    fn counts(&mut self, bits: &mut Bits<'_>, to: &mut [Tones; BANDS]) -> Read<()> {
        let mode = number(bits, if self.first.is_some() { 2 } else { 1 })?;
        for band in self.bands() {
            let first = self.first.map_or(0, |first| i32::from(first[band].count));
            to[band].count = match mode {
                0 => number(bits, 4)?,
                1 => TONES[1].read(bits)?,
                2 => (first + signed(TONES[2].read(bits)?, 3)) & 0xF,
                _ => first,
            } as u8;
        }
        let mut given = *self.given;
        for band in self.bands() {
            to[band].first = given as u8;
            given += usize::from(to[band].count);
            if given > WAVES {
                return Err(Trouble::Damaged);
            }
        }
        *self.given = given;
        Ok(())
    }

    fn frequencies(&mut self, bits: &mut Bits<'_>, tones: &[Tones; BANDS]) -> Read<()> {
        let bands: Vec<usize> = self.bands().filter(|&band| tones[band].count > 0).collect();
        let first = match self.first {
            Some(first) if bits.flag()? => Some(first),
            _ => None,
        };
        for band in bands {
            let range = tones[band].range();
            if let Some(first) = first {
                let near = first[band].range();
                for (i, at) in range.enumerate() {
                    let change = signed(TONES[6].read(bits)?, 8);
                    let near = near.clone().take(i + 1).next_back();
                    let near = near.map_or(0, |near| i32::from(self.waves[near].frequency));
                    self.waves[at].frequency = ((near + change) & 0x3FF) as u16;
                }
                continue;
            }
            let waves = &mut self.waves[range];
            let mut last = None;
            if waves.len() > 1 && bits.flag()? {
                // From the highest one down.
                for wave in waves.iter_mut().rev() {
                    let size = last.map_or(10, bits_of);
                    let frequency = number(bits, size)?;
                    wave.frequency = frequency as u16;
                    last = Some(frequency);
                }
            } else {
                for wave in waves {
                    let frequency = match last {
                        None | Some(..512) => number(bits, 10)?,
                        Some(last) => {
                            let size = bits_of(1023 - last);
                            number(bits, size)? + 1024 - (1 << size)
                        }
                    };
                    wave.frequency = frequency as u16;
                    last = Some(frequency);
                }
            }
        }
        Ok(())
    }

    /// The wave of the first side that is most like each one.
    fn likes(&self, tones: &[Tones; BANDS]) -> [Option<usize>; WAVES] {
        let mut likes = [None; WAVES];
        let Some(first) = self.first else {
            return likes;
        };
        for band in self.bands() {
            let others = first[band].range();
            for (i, at) in tones[band].range().enumerate() {
                let distance = |&other: &usize| {
                    self.waves[at]
                        .frequency
                        .abs_diff(self.waves[other].frequency)
                };
                let nearest = others.clone().min_by_key(distance);
                likes[at] = nearest
                    .filter(|other| distance(other) < 8)
                    .or_else(|| others.clone().nth(i));
            }
        }
        likes
    }

    fn amplitudes(&mut self, bits: &mut Bits<'_>, tones: &[Tones; BANDS]) -> Read<()> {
        let likes = self.likes(tones);
        let mode = number(bits, if self.first.is_some() { 2 } else { 1 })?;
        let bands: Vec<usize> = self.bands().collect();
        for at in bands.into_iter().flat_map(|band| tones[band].range()) {
            let like = likes[at].map(|like| i32::from(self.waves[like].amplitude));
            self.waves[at].amplitude = match mode {
                0 => number(bits, 6)?,
                1 => TONES[3].read(bits)? + 20,
                2 => (like.unwrap_or(34) + signed(TONES[5].read(bits)?, 5)) & 0x3F,
                _ => like.unwrap_or(32),
            } as u8;
        }
        Ok(())
    }

    fn phases(&mut self, bits: &mut Bits<'_>, tones: &[Tones; BANDS]) -> Read<()> {
        let bands: Vec<usize> = self.bands().collect();
        for at in bands.into_iter().flat_map(|band| tones[band].range()) {
            self.waves[at].phase = bits.number(5)? as u8;
        }
        Ok(())
    }

    fn read(&mut self, bits: &mut Bits<'_>) -> Read<[Tones; BANDS]> {
        let mut tones = [Tones::default(); BANDS];
        self.envelopes(bits, &mut tones)?;
        self.counts(bits, &mut tones)?;
        self.frequencies(bits, &tones)?;
        self.amplitudes(bits, &tones)?;
        self.phases(bits, &tones)?;
        Ok(tones)
    }
}

impl Block {
    /// A block with nothing in it, after which the last one ends as it should.
    pub fn silent(is_single: bool) -> Self {
        Self {
            is_single,
            is_muted: true,
            units: UNITS,
            used: 0,
            bands: BANDS,
            coded: 0,
            is_swapped: [false; BANDS],
            is_negated: [false; BANDS],
            sides: Box::default(),
            waves: [Wave::default(); WAVES],
            is_inverted: [false; BANDS],
        }
    }

    pub fn read(is_single: bool, block: &[u8]) -> Read<Self> {
        let bits = &mut Bits::new(block);
        let kind = if is_single { 0 } else { 1 };
        // Blocks with other parts are for more than two sides.
        if bits.flag()? || bits.number(2)? != kind {
            return Err(Trouble::Damaged);
        }
        let mut block = Self::silent(is_single);
        block.units = bits.number(5)? as usize + 1;
        if (29..32).contains(&block.units) {
            return Err(Trouble::Damaged);
        }
        block.is_muted = bits.flag()?;
        block.read_spectrum(bits)?;
        let count = if is_single { 1 } else { 2 };
        for side in &mut block.sides[..count] {
            flags(bits, &mut side.is_steep[..block.bands])?;
        }
        let [first, second] = &mut *block.sides;
        first.gains = gains(bits, None)?;
        if !is_single {
            second.gains = gains(bits, Some(&first.gains))?;
        }
        block.read_tones(bits)?;
        Ok(block)
    }

    fn read_spectrum(&mut self, bits: &mut Bits<'_>) -> Read<()> {
        let units = self.units;
        let is_double = !self.is_single;
        let [first, second] = &mut *self.sides;
        first.word_lengths = word_lengths(bits, units, None)?;
        if is_double {
            second.word_lengths = word_lengths(bits, units, Some(&first.word_lengths))?;
        }
        let is_used =
            |&unit: &usize| first.word_lengths[unit] != 0 || second.word_lengths[unit] != 0;
        let used = (0..units).rev().find(is_used).map_or(0, |last| last + 1);
        self.used = used;
        self.bands = usize::from(BAND_OF_UNIT[units - 1]) + 1;
        if used == 0 {
            return self.read_sharing(bits);
        }
        self.coded = usize::from(BAND_OF_UNIT[used - 1]) + 1;
        first.scales = scales(bits, used, None)?;
        if is_double {
            second.scales = scales(bits, used, Some(&first.scales))?;
        }
        let is_full = bits.flag()?;
        code_tables(bits, used, is_full, first, None)?;
        if is_double {
            code_tables(bits, used, is_full, second, Some(first))?;
        }
        spectrum(bits, used, self.coded, is_full, first, None)?;
        if is_double {
            spectrum(bits, used, self.coded, is_full, second, Some(first))?;
        }
        self.read_sharing(bits)
    }

    fn read_sharing(&mut self, bits: &mut Bits<'_>) -> Read<()> {
        if !self.is_single {
            flags(bits, &mut self.is_swapped[..self.coded])?;
            flags(bits, &mut self.is_negated[..self.coded])?;
        }
        Ok(())
    }

    fn read_tones(&mut self, bits: &mut Bits<'_>) -> Read<()> {
        if !bits.flag()? {
            return Ok(());
        }
        if !bits.flag()? {
            return Err(Trouble::Unsupported("tones of the other kind"));
        }
        let count = TONES[0].read(bits)? as usize + 1;
        let (mut is_shared, mut is_swapped) = ([false; BANDS], [false; BANDS]);
        if !self.is_single {
            flags(bits, &mut is_shared[..count])?;
            flags(bits, &mut is_swapped[..count])?;
            flags(bits, &mut self.is_inverted[..count])?;
        }
        let (mut given, has_tones) = (0, [true; BANDS]);
        let mut reader = ToneReader {
            has_tones: &has_tones[..count],
            waves: &mut self.waves,
            given: &mut given,
            first: None,
        };
        let first = reader.read(bits)?;
        self.sides[0].tones = first;
        if self.is_single {
            return Ok(());
        }
        let has_tones = is_shared.map(|is_shared| !is_shared);
        let mut reader = ToneReader {
            has_tones: &has_tones[..count],
            waves: &mut self.waves,
            given: &mut given,
            first: Some(&first),
        };
        self.sides[1].tones = reader.read(bits)?;
        let [first, second] = &mut *self.sides;
        for band in 0..count {
            let (first, second) = (&mut first.tones[band], &mut second.tones[band]);
            if is_shared[band] {
                *second = *first;
            }
            if is_swapped[band] {
                std::mem::swap(first, second);
            }
        }
        Ok(())
    }
}
