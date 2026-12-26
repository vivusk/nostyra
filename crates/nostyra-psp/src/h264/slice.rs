//! A slice: one macroblock after the other, from the stream to samples (7.3.4, 7.3.5). The
//! filter between blocks comes later, for the whole picture.

use super::cabac::Cabac;
use super::headers::{Head, Kind};
use super::inter::{self, Plane, Samples};
use super::intra::{self, Around};
use super::macroblock::{
    Lists, Macroblock, Quarter, Shape, Way, ALL_CODED, ALL_PATTERN, B_PARTS, B_QUARTERS, FIRST,
    P_PARTS, P_QUARTERS,
};
use super::transform::{
    add, add_even, chroma_quantizer, first_of_chroma, first_of_luma, scale, scales, ZIGZAG,
};
use super::{Picture, Trouble};

/// In which order the blocks of a macroblock come, and the place of each block in it.
const ORDER: [usize; 16] = [0, 1, 4, 5, 2, 3, 6, 7, 8, 9, 12, 13, 10, 11, 14, 15];

/// What the coefficients of a block belong to. Contexts are different for each.
#[derive(Clone, Copy)]
enum Part {
    /// The first ones of all blocks of a macroblock.
    First = 0,
    /// The others of such a block.
    Others = 1,
    Luma = 2,
    FirstOfChroma = 3,
    Chroma = 4,
}

/// The part of a contexts' table for each of them.
const PARTS: [usize; 5] = [0, 15, 29, 44, 47];
const LEVELS: [usize; 5] = [0, 10, 20, 30, 39];

/// What neighbours know of motion: whether they are there, the number in the list, and how far
/// it goes.
#[derive(Clone, Copy)]
struct Near {
    is_there: bool,
    reference: i8,
    motion: [i16; 2],
}

const NOBODY: Near = Near {
    is_there: false,
    reference: -1,
    motion: [0; 2],
};

/// What a slice does not say about itself.
#[derive(Clone, Copy)]
pub struct Surroundings<'a> {
    /// Macroblocks in a row.
    pub wide: usize,
    /// All pictures that others are made from, and the two lists of them.
    pub references: &'a [Picture],
    pub lists: [&'a [usize]; 2],
    pub chroma_offset: i32,
    /// Where motion follows from the neighbours, a quarter of a macroblock moves as a whole.
    pub moves_quarters: bool,
    /// Of the slice, from 1 on.
    pub number: u16,
}

pub struct Slice<'a> {
    head: &'a Head,
    picture: &'a mut Picture,
    blocks: &'a mut [Macroblock],
    of: Surroundings<'a>,
    cabac: Cabac<'a>,
    quantizer: i32,
    /// The last macroblock has changed the quantizer.
    has_changed: bool,
    /// The one that is being read, and its place.
    at: usize,
    place: [usize; 2],
    /// Which macroblocks around it belong to the same slice: to the left, above, above to the
    /// right and above to the left.
    around: [bool; 4],
    levels: Box<[[i32; 16]; 24]>,
}

impl<'a> Slice<'a> {
    pub fn new(
        head: &'a Head,
        bytes: &'a [u8],
        picture: &'a mut Picture,
        blocks: &'a mut [Macroblock],
        of: Surroundings<'a>,
    ) -> Self {
        Self {
            head,
            picture,
            blocks,
            of,
            cabac: Cabac::new(bytes, head.starts, head.quantizer),
            quantizer: head.quantizer,
            has_changed: false,
            at: 0,
            place: [0; 2],
            around: [false; 4],
            levels: Box::new([[0; 16]; 24]),
        }
    }

    /// Up to the end of the slice, or to where it cannot be read any more.
    pub fn run(&mut self) -> Result<(), Trouble> {
        let mut at = self.head.first;
        loop {
            if at >= self.blocks.len() || self.blocks[at].way != Way::Missing {
                return Err(Trouble::Damaged);
            }
            self.go_to(at);
            let read = self.read();
            if self.cabac.is_past_end() || read.is_err() {
                self.blocks[at] = Macroblock::default();
                return read.and(Err(Trouble::Damaged));
            }
            self.draw();
            self.picture.still[at] = self.still_ones();
            if self.cabac.ends() {
                return Ok(());
            }
            at += 1;
        }
    }

    fn go_to(&mut self, at: usize) {
        let (x, y, wide) = (at % self.of.wide, at / self.of.wide, self.of.wide);
        self.at = at;
        self.place = [x, y];
        let is_same = |is_inside: bool, distance: usize| {
            is_inside && self.blocks[at - distance].slice == self.of.number
        };
        self.around = [
            is_same(x > 0, 1),
            is_same(y > 0, wide),
            is_same(y > 0 && x + 1 < wide, wide.saturating_sub(1)),
            is_same(x > 0 && y > 0, wide + 1),
        ];
        self.blocks[at] = Macroblock {
            way: Way::Missing,
            slice: self.of.number,
            filter: self.head.filter,
            references: [[-1; 4]; 2],
            pictures: [[-1; 4]; 2],
            ways: [intra::EVEN; 16],
            ..Macroblock::default()
        };
    }

    fn this(&mut self) -> &mut Macroblock {
        &mut self.blocks[self.at]
    }

    fn left(&self) -> Option<&Macroblock> {
        self.around[0].then(|| &self.blocks[self.at - 1])
    }

    fn above(&self) -> Option<&Macroblock> {
        self.around[1].then(|| &self.blocks[self.at - self.of.wide])
    }

    /// The macroblock with the block to the left of one, and its number there.
    fn left_of(&self, block: usize) -> Option<(&Macroblock, usize)> {
        if block.is_multiple_of(4) {
            Some((self.left()?, block + 3))
        } else {
            Some((&self.blocks[self.at], block - 1))
        }
    }

    fn above_of(&self, block: usize) -> Option<(&Macroblock, usize)> {
        if block < 4 {
            Some((self.above()?, block + 12))
        } else {
            Some((&self.blocks[self.at], block - 4))
        }
    }

    /// How many of the two neighbours are so.
    fn count(&self, is_so: impl Fn(&Macroblock) -> bool) -> usize {
        let is_so = |block: Option<&Macroblock>| usize::from(block.is_some_and(&is_so));
        is_so(self.left()) + is_so(self.above())
    }

    /// Reads all that belongs to the macroblock but its coefficients, finds out its motion,
    /// and then reads those.
    fn read(&mut self) -> Result<(), Trouble> {
        let number = match self.head.kind {
            Kind::I => {
                let near = self.count(|block| block.way != Way::Blocks);
                self.read_intra(3 + near, 6)
            }
            Kind::P => {
                if self.is_skipped(11) {
                    self.skip_in_p()?;
                    return Ok(());
                }
                if self.cabac.decide(14) {
                    self.read_intra(17, 17)
                } else {
                    let first = self.cabac.decide(15);
                    let second = self.cabac.decide(if first { 17 } else { 16 });
                    match (first, second) {
                        (false, false) => self.read_parts(P_PARTS[0], [[true, false]; 2])?,
                        (true, true) => self.read_parts(P_PARTS[1], [[true, false]; 2])?,
                        (true, false) => self.read_parts(P_PARTS[2], [[true, false]; 2])?,
                        (false, true) => {
                            let quarters = [(); 4].map(|()| P_QUARTERS[self.p_quarter()]);
                            self.read_quarters(quarters)?;
                        }
                    }
                    None
                }
            }
            Kind::B => {
                if self.is_skipped(24) {
                    self.this().way = Way::Skipped;
                    return self.find_direct(0xF);
                }
                let near = self.count(|block| !matches!(block.way, Way::Skipped | Way::Direct));
                match self.b_number(near) {
                    0 => {
                        self.this().way = Way::Direct;
                        self.find_direct(0xF)?;
                        None
                    }
                    22 => {
                        let quarters = [(); 4].map(|()| B_QUARTERS[self.b_quarter()]);
                        self.read_quarters(quarters)?;
                        None
                    }
                    23 => self.read_intra(32, 32),
                    number => {
                        let (shape, lists) = B_PARTS[number - 1];
                        self.read_parts(shape, lists)?;
                        None
                    }
                }
            }
        };
        let pattern = match number {
            Some(Way::Plain) => return self.read_plain(),
            Some(Way::Blocks) => {
                self.this().way = Way::Blocks;
                self.read_ways();
                None
            }
            Some(way) => {
                let pattern = self.this().pattern;
                self.this().way = way;
                Some(pattern)
            }
            None => None,
        };
        if self.this().way.is_intra() {
            let near = self.count(|block| block.chroma_way != 0);
            let way = if self.cabac.decide(64 + near) {
                1 + self.cabac.count(2, |_| 67)
            } else {
                0
            };
            self.this().chroma_way = way as u8;
        }
        let pattern = pattern.unwrap_or_else(|| self.read_pattern());
        self.this().pattern = pattern;
        if pattern != 0 || matches!(self.this().way, Way::Whole(_)) {
            self.read_quantizer()?;
            self.read_coefficients();
        } else {
            self.has_changed = false;
        }
        self.this().quantizer = self.quantizer as u8;
        Ok(())
    }

    fn is_skipped(&mut self, context: usize) -> bool {
        let near = self.count(|block| block.way != Way::Skipped);
        let is_skipped = self.cabac.decide(context + near);
        if is_skipped {
            self.has_changed = false;
            self.this().quantizer = self.quantizer as u8;
        }
        is_skipped
    }

    /// `first` is the context of the first bit, `others` what comes before those of the next.
    /// The pattern of coefficients is a part of it.
    fn read_intra(&mut self, first: usize, others: usize) -> Option<Way> {
        if !self.cabac.decide(first) {
            return Some(Way::Blocks);
        }
        if self.cabac.ends() {
            return Some(Way::Plain);
        }
        // Slices that also have other macroblocks share more contexts.
        let is_shared = first == others;
        let contexts = if is_shared {
            [1, 2, 2, 3, 3]
        } else {
            [0, 1, 2, 3, 4]
        };
        let mut bit = |i: usize| self.cabac.decide(others + contexts[i]);
        let luma = if bit(0) { 15 } else { 0 };
        let chroma = if bit(1) { 1 + u8::from(bit(2)) } else { 0 };
        let way = u8::from(bit(3)) << 1 | u8::from(bit(4));
        self.this().pattern = luma | chroma << 4;
        Some(Way::Whole(way))
    }

    fn b_number(&mut self, near: usize) -> usize {
        if !self.cabac.decide(27 + near) {
            return 0;
        }
        let mut bit = |context: usize| usize::from(self.cabac.decide(context));
        if bit(30) == 0 {
            return 1 + bit(32);
        }
        let four = bit(31) << 3 | bit(32) << 2 | bit(32) << 1 | bit(32);
        match four {
            0..=7 => 3 + four,
            13 => 23,
            14 => 11,
            15 => 22,
            _ => (four << 1 | bit(32)) - 4,
        }
    }

    fn p_quarter(&mut self) -> usize {
        if self.cabac.decide(21) {
            0
        } else if !self.cabac.decide(22) {
            1
        } else if self.cabac.decide(23) {
            2
        } else {
            3
        }
    }

    fn b_quarter(&mut self) -> usize {
        let mut bit = |context: usize| usize::from(self.cabac.decide(context));
        if bit(36) == 0 {
            return 0;
        }
        if bit(37) == 0 {
            return 1 + bit(39);
        }
        if bit(38) == 0 {
            return 3 + (bit(39) << 1 | bit(39));
        }
        if bit(39) == 1 {
            return 11 + bit(39);
        }
        7 + (bit(39) << 1 | bit(39))
    }

    fn read_plain(&mut self) -> Result<(), Trouble> {
        let bytes = self.cabac.plain(384).ok_or(Trouble::Damaged)?;
        let mut rest = bytes;
        let [x, y] = self.place;
        for (plane, size) in self.picture.planes.iter_mut().zip([16, 8, 8]) {
            let stride = size * self.of.wide;
            let at = size * (y * stride + x);
            for line in plane[at..].chunks_mut(stride).take(size) {
                let (samples, others) = rest.split_at(size);
                line[..size].copy_from_slice(samples);
                rest = others;
            }
        }
        self.has_changed = false;
        let this = self.this();
        this.way = Way::Plain;
        (this.coded, this.pattern) = (ALL_CODED, ALL_PATTERN);
        Ok(())
    }

    fn read_ways(&mut self) {
        for block in ORDER {
            let way = |near: Option<(&Macroblock, usize)>| near.map(|(near, at)| near.ways[at]);
            let near = way(self.left_of(block)).zip(way(self.above_of(block)));
            let expected = near.map_or(intra::EVEN, |(left, above)| left.min(above));
            let way = if self.cabac.decide(68) {
                expected
            } else {
                let bits = [(); 3].map(|()| u8::from(self.cabac.decide(69)));
                let other = bits[0] | bits[1] << 1 | bits[2] << 2;
                other + u8::from(other >= expected)
            };
            self.this().ways[block] = way;
        }
    }

    fn read_pattern(&mut self) -> u8 {
        for quarter in 0..4 {
            let block = quarter / 2 * 8 + quarter % 2 * 2;
            let is_empty = |near: Option<(&Macroblock, usize)>| {
                let is_empty = |(near, at): (&Macroblock, usize)| {
                    near.pattern >> (at / 8 * 2 + at % 4 / 2) & 1 == 0
                };
                usize::from(near.is_some_and(is_empty))
            };
            let near = is_empty(self.left_of(block)) + 2 * is_empty(self.above_of(block));
            let bit = u8::from(self.cabac.decide(73 + near));
            self.this().pattern |= bit << quarter;
        }
        let near = |slice: &Self, least: u8| {
            let has = |near: Option<&Macroblock>| {
                usize::from(near.is_some_and(|near| near.pattern >> 4 >= least))
            };
            has(slice.left()) + 2 * has(slice.above())
        };
        let mut pattern = self.this().pattern;
        let context = 77 + near(self, 1);
        if self.cabac.decide(context) {
            let context = 81 + near(self, 2);
            pattern |= 16 << u8::from(self.cabac.decide(context));
        }
        pattern
    }

    fn read_quantizer(&mut self) -> Result<(), Trouble> {
        let mut change = 0;
        if self.cabac.decide(60 + usize::from(self.has_changed)) {
            change = 1 + self.cabac.count(104, |i| if i == 0 { 62 } else { 63 }) as i32;
        }
        if change > 103 {
            return Err(Trouble::Damaged);
        }
        self.has_changed = change != 0;
        // 1, -1, 2, -2 and so on.
        let change = if change & 1 != 0 {
            (change + 1) / 2
        } else {
            -change / 2
        };
        self.quantizer = (self.quantizer + change + 104) % 52;
        Ok(())
    }

    /// The coefficients of a block, in the order of the stream. `block` is its place in
    /// `coded`. The scales are for places in the block. False if there are none.
    fn read_levels(
        &mut self,
        part: Part,
        block: usize,
        near: usize,
        scales: Option<&[i32; 16]>,
        to: &mut [i32; 16],
    ) -> bool {
        let (start, most) = match part {
            Part::First | Part::Luma => (0, 16),
            Part::Others | Part::Chroma => (1, 15),
            Part::FirstOfChroma => (0, 4),
        };
        let kind = part as usize;
        if !self.cabac.decide(85 + 4 * kind + near) {
            return false;
        }
        self.this().coded |= 1 << block;
        let (is_there, is_last) = (105 + PARTS[kind], 166 + PARTS[kind]);
        let mut places = [0_u8; 16];
        let mut count = 0;
        let mut at = 0;
        while at < most - 1 {
            if self.cabac.decide(is_there + at) {
                places[count] = at as u8;
                count += 1;
                if self.cabac.decide(is_last + at) {
                    break;
                }
            }
            at += 1;
        }
        if at == most - 1 {
            places[count] = at as u8;
            count += 1;
        }
        let first = 227 + LEVELS[kind];
        let (mut ones, mut larger) = (0, 0);
        for &place in places[..count].iter().rev() {
            let context = if larger > 0 { 0 } else { (1 + ones).min(4) };
            let mut level = 1;
            if self.cabac.decide(first + context) {
                let context = first + 5 + larger.min(4);
                level += 1 + self.cabac.count(13, |_| context);
                if level == 15 {
                    level += self.cabac.golomb(0);
                }
                larger += 1;
            } else {
                ones += 1;
            }
            let level = if self.cabac.even() {
                -(level as i32)
            } else {
                level as i32
            };
            let place = usize::from(place) + start;
            match scales {
                Some(scales) => {
                    let place = usize::from(ZIGZAG[place]);
                    to[place] = scale(level, scales[place]);
                }
                None => to[place] = level,
            }
        }
        true
    }

    /// The context for whether a block has coefficients.
    fn near_coded(
        &self,
        left: Option<(&Macroblock, usize)>,
        above: Option<(&Macroblock, usize)>,
    ) -> usize {
        // Outside of the slice, those that need no other picture count as if they had.
        let nobody = self.blocks[self.at].way.is_intra();
        let is_coded = |near: Option<(&Macroblock, usize)>| {
            usize::from(near.map_or(nobody, |(near, bit)| near.coded >> bit & 1 != 0))
        };
        is_coded(left) + 2 * is_coded(above)
    }

    fn read_coefficients(&mut self) {
        let mut levels = std::mem::take(&mut self.levels);
        *levels = [[0; 16]; 24];
        let (way, pattern) = (self.this().way, self.this().pattern);
        let is_whole = matches!(way, Way::Whole(_));
        let luma = scales(self.quantizer);
        let mut firsts = None;
        if is_whole {
            let near = self.near_coded(
                self.left().map(|near| (near, FIRST)),
                self.above().map(|near| (near, FIRST)),
            );
            let mut list = [0; 16];
            if self.read_levels(Part::First, FIRST, near, None, &mut list) {
                let mut block = [0; 16];
                for (at, level) in ZIGZAG.into_iter().zip(list) {
                    block[usize::from(at)] = level;
                }
                firsts = Some(first_of_luma(&block, self.quantizer));
            }
        }
        let part = if is_whole { Part::Others } else { Part::Luma };
        for (i, block) in ORDER.into_iter().enumerate() {
            if pattern >> (i / 4) & 1 != 0 {
                let near = self.near_coded(self.left_of(block), self.above_of(block));
                self.read_levels(part, block, near, Some(&luma), &mut levels[block]);
            }
        }
        if let Some(firsts) = firsts {
            for (block, first) in levels.iter_mut().zip(firsts) {
                block[0] = first;
            }
        }
        let quantizer = chroma_quantizer(self.quantizer, self.of.chroma_offset);
        let scales = scales(quantizer);
        let mut firsts = [[0; 4]; 2];
        for (plane, firsts) in firsts.iter_mut().enumerate() {
            if pattern >> 4 == 0 {
                break;
            }
            let bit = FIRST + 1 + plane;
            let near = self.near_coded(
                self.left().map(|near| (near, bit)),
                self.above().map(|near| (near, bit)),
            );
            let mut list = [0; 16];
            if self.read_levels(Part::FirstOfChroma, bit, near, None, &mut list) {
                *firsts = first_of_chroma([list[0], list[1], list[2], list[3]], quantizer);
            }
        }
        for (block, first) in firsts.into_iter().flatten().enumerate() {
            let (i, block) = (block % 4, 16 + block);
            if pattern >> 4 == 2 {
                let this = &self.blocks[self.at];
                let left = if i % 2 == 0 {
                    self.left().map(|near| (near, block + 1))
                } else {
                    Some((this, block - 1))
                };
                let above = if i < 2 {
                    self.above().map(|near| (near, block + 2))
                } else {
                    Some((this, block - 2))
                };
                let near = self.near_coded(left, above);
                let to = &mut levels[block];
                self.read_levels(Part::Chroma, block, near, Some(&scales), to);
            }
            levels[block][0] = first;
        }
        self.levels = levels;
    }
}

/// Motion: from the stream, and from the neighbours (8.4.1).
impl Slice<'_> {
    /// What the block at such a place around this macroblock knows, if it comes before the
    /// block `from`.
    fn near(&self, list: usize, [x, y]: [i32; 2], from: usize) -> Near {
        let (left, above) = (x < 0, y < 0);
        let (is_there, distance) = match (left, above) {
            (false, false) if x > 3 => (false, 0),
            (false, false) => {
                let block = (4 * y + x) as usize;
                (ORDER[block] < ORDER[from], 0)
            }
            (true, false) => (self.around[0], 1),
            (true, true) => (self.around[3], self.of.wide + 1),
            (false, true) if x > 3 => (self.around[2], self.of.wide.wrapping_sub(1)),
            (false, true) => (self.around[1], self.of.wide),
        };
        if !is_there {
            return NOBODY;
        }
        let near = &self.blocks[self.at - distance];
        let block = (y & 3) as usize * 4 + (x & 3) as usize;
        Near {
            is_there,
            reference: near.references[list][block / 8 * 2 + block % 4 / 2],
            motion: near.motion[list][block],
        }
    }

    /// The neighbours of a part that begins with `block`: to the left, above, and above to the
    /// right, or to the left if there is nothing.
    fn three(&self, list: usize, block: usize, wide: usize) -> [Near; 3] {
        let [x, y] = [block % 4, block / 4].map(|at| at as i32);
        let right = self.near(list, [x + wide as i32, y - 1], block);
        let right = if right.is_there {
            right
        } else {
            self.near(list, [x - 1, y - 1], block)
        };
        [
            self.near(list, [x - 1, y], block),
            self.near(list, [x, y - 1], block),
            right,
        ]
    }

    /// The motion that is to be expected from the neighbours.
    fn expect(near: [Near; 3], reference: i8) -> [i16; 2] {
        let [left, above, right] = near;
        if left.is_there && !above.is_there && !right.is_there {
            return left.motion;
        }
        let mut same = near.iter().filter(|near| near.reference == reference);
        if let (Some(one), None) = (same.next(), same.next()) {
            return one.motion;
        }
        [0, 1].map(|i| {
            let [a, b, c] = near.map(|near| near.motion[i]);
            a.max(b).min(a.min(b).max(c))
        })
    }

    fn set_motion(&mut self, list: usize, block: usize, shape: Shape, motion: [i16; 2]) {
        for line in self.this().motion[list][block..]
            .chunks_mut(4)
            .take(shape[1])
        {
            line[..shape[0]].fill(motion);
        }
    }

    /// `quarters` has a bit for each of them.
    fn set_reference(&mut self, list: usize, quarters: u8, number: u32) -> Result<(), Trouble> {
        let picture = *self.of.lists[list]
            .get(number as usize)
            .ok_or(Trouble::Damaged)?;
        let this = self.this();
        for quarter in (0..4).filter(|quarter| quarters >> quarter & 1 != 0) {
            this.references[list][quarter] = number as i8;
            this.pictures[list][quarter] = picture as i8;
        }
        Ok(())
    }

    /// The number in a list for a part that begins with a quarter.
    fn read_reference(&mut self, list: usize, quarters: u8) -> Result<(), Trouble> {
        if self.head.active[list] < 2 {
            return self.set_reference(list, quarters, 0);
        }
        let block = [0, 2, 8, 10][quarters.trailing_zeros() as usize];
        let is_other = |near: Option<(&Macroblock, usize)>| {
            let is_other = |(near, at): (&Macroblock, usize)| {
                near.other_references[list] >> (at / 8 * 2 + at % 4 / 2) & 1 != 0
            };
            usize::from(near.is_some_and(is_other))
        };
        let near = is_other(self.left_of(block)) + 2 * is_other(self.above_of(block));
        let number = self
            .cabac
            .count(32, |i| 54 + [near, 4].get(i as usize).copied().unwrap_or(5));
        if number > 0 {
            self.this().other_references[list] |= quarters;
        }
        self.set_reference(list, quarters, number)
    }

    /// How far the motion of a part is from what was expected.
    fn read_difference(&mut self, list: usize, block: usize, shape: Shape) -> [i16; 2] {
        let differences = [0, 1].map(|axis| {
            let of = |near: Option<(&Macroblock, usize)>| {
                near.map_or(0, |(near, at)| u32::from(near.differences[list][at][axis]))
            };
            let first = match of(self.left_of(block)) + of(self.above_of(block)) {
                0..=2 => 0,
                3..=32 => 1,
                _ => 2,
            };
            let base = [40, 47][axis];
            let mut size = self.cabac.count(9, |i| {
                base + if i == 0 {
                    first
                } else {
                    (2 + i as usize).min(6)
                }
            });
            if size == 9 {
                size += self.cabac.golomb(3);
            }
            let is_negative = size != 0 && self.cabac.even();
            if is_negative {
                -(size as i32)
            } else {
                size as i32
            }
        });
        let sizes = differences.map(|difference| difference.unsigned_abs().min(255) as u8);
        for line in self.this().differences[list][block..]
            .chunks_mut(4)
            .take(shape[1])
        {
            line[..shape[0]].fill(sizes);
        }
        // Too far for a good stream.
        differences.map(|difference| difference as i16)
    }

    /// A macroblock of one or two parts.
    fn read_parts(&mut self, shape: Shape, lists: [Lists; 2]) -> Result<(), Trouble> {
        self.this().way = Way::Motion;
        // The quarters and the first block of each part.
        let parts: &[(u8, usize)] = match shape {
            [4, 4] => &[(0b1111, 0)],
            [4, _] => &[(0b0011, 0), (0b1100, 8)],
            _ => &[(0b0101, 0), (0b1010, 2)],
        };
        for list in 0..2 {
            for (&(quarters, _), lists) in parts.iter().zip(lists) {
                if lists[list] {
                    self.read_reference(list, quarters)?;
                }
            }
        }
        for list in 0..2 {
            for (part, (&(_, block), lists)) in parts.iter().zip(lists).enumerate() {
                if !lists[list] {
                    continue;
                }
                let difference = self.read_difference(list, block, shape);
                let reference = self.this().references[list][block / 8 * 2 + block % 4 / 2];
                let near = self.three(list, block, shape[0]);
                // Halves look at one neighbour first.
                let favourite = match (shape, part) {
                    ([4, 2], 0) => Some(near[1]),
                    ([4, 2], _) | ([2, 4], 0) => Some(near[0]),
                    ([2, 4], _) => Some(near[2]),
                    _ => None,
                };
                let expected = match favourite {
                    Some(near) if near.reference == reference => near.motion,
                    _ => Self::expect(near, reference),
                };
                let motion = [0, 1].map(|i| expected[i].wrapping_add(difference[i]));
                self.set_motion(list, block, shape, motion);
            }
        }
        Ok(())
    }

    /// A macroblock of four quarters that are divided again.
    fn read_quarters(&mut self, quarters: [Quarter; 4]) -> Result<(), Trouble> {
        self.this().way = Way::Motion;
        let direct = (0..4).filter(|&i| quarters[i].is_direct);
        let direct: u8 = direct.map(|i| 1 << i).sum();
        if direct != 0 {
            self.find_direct(direct)?;
        }
        for list in 0..2 {
            for (i, quarter) in quarters.iter().enumerate() {
                if quarter.lists[list] {
                    self.read_reference(list, 1 << i)?;
                }
            }
        }
        for list in 0..2 {
            for (i, quarter) in quarters.iter().enumerate() {
                if !quarter.lists[list] {
                    continue;
                }
                let reference = self.this().references[list][i];
                let shape = quarter.shape;
                for y in (0..2).step_by(shape[1]) {
                    for x in (0..2).step_by(shape[0]) {
                        let block = 4 * (i / 2 * 2 + y) + i % 2 * 2 + x;
                        let difference = self.read_difference(list, block, shape);
                        let expected = Self::expect(self.three(list, block, shape[0]), reference);
                        let motion = [0, 1].map(|i| expected[i].wrapping_add(difference[i]));
                        self.set_motion(list, block, shape, motion);
                    }
                }
            }
        }
        Ok(())
    }

    fn skip_in_p(&mut self) -> Result<(), Trouble> {
        self.this().way = Way::Skipped;
        self.set_reference(0, 0xF, 0)?;
        let near = self.three(0, 0, 4);
        let stands = |near: Near| !near.is_there || (near.reference == 0 && near.motion == [0; 2]);
        if !stands(near[0]) && !stands(near[1]) {
            let motion = Self::expect(near, 0);
            self.set_motion(0, 0, [4, 4], motion);
        }
        Ok(())
    }

    /// Motion that is not in the stream, for some quarters of a macroblock of a B slice
    /// (8.4.1.2.2).
    fn find_direct(&mut self, quarters: u8) -> Result<(), Trouble> {
        let near = [0, 1].map(|list| self.three(list, 0, 4));
        // Compared without a sign, "none" is larger than all others.
        let least = |near: [Near; 3]| near.map(|near| near.reference as u8).into_iter().min();
        let mut references = near.map(|near| least(near).map_or(-1, |least| least as i8));
        let has_none = references == [-1; 2];
        if has_none {
            references = [0; 2];
        }
        let first = *self.of.lists[1].first().ok_or(Trouble::Damaged)?;
        let still = self.of.references[first].still[self.at];
        let moves_quarters = self.of.moves_quarters;
        let of = |block: usize| {
            if moves_quarters {
                // The block in the corner speaks for its quarter.
                block / 8 * 12 + block % 4 / 2 * 3
            } else {
                block
            }
        };
        for list in 0..2 {
            let Ok(number) = u32::try_from(references[list]) else {
                continue;
            };
            self.set_reference(list, quarters, number)?;
            if has_none {
                continue;
            }
            let motion = Self::expect(near[list], number as i8);
            let this = self.this();
            for (block, to) in this.motion[list].iter_mut().enumerate() {
                let is_meant = quarters >> (block / 8 * 2 + block % 4 / 2) & 1 != 0;
                let stands = number == 0 && still >> of(block) & 1 != 0;
                if is_meant && !stands {
                    *to = motion;
                }
            }
        }
        Ok(())
    }

    /// Blocks that hardly move from the first picture of their list, for `find_direct` of
    /// other pictures.
    fn still_ones(&self) -> u16 {
        let this = &self.blocks[self.at];
        let is_still = |block: &usize| {
            let quarter = block / 8 * 2 + block % 4 / 2;
            let list = usize::from(this.references[0][quarter] < 0);
            let is_small = |axis: i16| (-1..=1).contains(&axis);
            this.references[list][quarter] == 0
                && this.motion[list][*block].iter().all(|&axis| is_small(axis))
        };
        (0..16).filter(is_still).map(|block| 1 << block).sum()
    }
}

/// Samples.
impl Slice<'_> {
    fn draw(&mut self) {
        let this = self.blocks[self.at];
        let [x, y] = self.place;
        let around = Around {
            left: self.around[0],
            above: self.around[1],
        };
        let stride = 16 * self.of.wide;
        let start = 16 * (y * stride + x);
        match this.way {
            Way::Missing | Way::Plain => return,
            Way::Blocks => {
                for block in ORDER {
                    let (column, row) = (block % 4, block / 4);
                    let has_right = match (row, column) {
                        (0, 3) => self.around[2],
                        (0, _) => self.around[1],
                        (_, 3) => false,
                        _ => ORDER[block - 3] < ORDER[block],
                    };
                    let around = Around {
                        left: column > 0 || around.left,
                        above: row > 0 || around.above,
                    };
                    let at = start + 4 * (row * stride + column);
                    let plane = &mut self.picture.planes[0];
                    intra::block(plane, stride, at, this.ways[block], around, has_right);
                    if this.coded >> block & 1 != 0 {
                        add(&self.levels[block], &mut plane[at..], stride);
                    }
                }
            }
            Way::Whole(way) => {
                intra::luma(&mut self.picture.planes[0], stride, start, way, around);
            }
            Way::Motion | Way::Direct | Way::Skipped => self.move_samples(),
        }
        if this.way.is_intra() {
            let start = 8 * (y * stride / 2 + x);
            for plane in &mut self.picture.planes[1..] {
                intra::chroma(plane, stride / 2, start, this.chroma_way, around);
            }
        }
        if this.coded == 0 {
            return;
        }
        if this.way != Way::Blocks {
            let is_whole = matches!(this.way, Way::Whole(_));
            for block in 0..16 {
                let at = start + 4 * (block / 4 * stride + block % 4);
                self.add_block(0, block, at, stride, is_whole);
            }
        }
        if this.pattern >> 4 != 0 {
            let start = 8 * (y * stride / 2 + x);
            for block in 0..8 {
                let at = start + 4 * (block / 2 % 2 * (stride / 2) + block % 2);
                self.add_block(1 + block / 4, 16 + block, at, stride / 2, true);
            }
        }
    }

    /// `has_first`: the first coefficient does not come from the block itself.
    fn add_block(&mut self, plane: usize, block: usize, at: usize, stride: usize, has_first: bool) {
        let levels = &self.levels[block];
        let plane = &mut self.picture.planes[plane][at..];
        if self.blocks[self.at].coded >> block & 1 != 0 {
            add(levels, plane, stride);
        } else if has_first && levels[0] != 0 {
            add_even(levels[0], plane, stride);
        }
    }

    fn move_samples(&mut self) {
        let this = self.blocks[self.at];
        let is_same = |a: usize, b: usize| {
            let quarter = |block: usize| block / 8 * 2 + block % 4 / 2;
            (0..2).all(|list| {
                this.motion[list][a] == this.motion[list][b]
                    && this.references[list][quarter(a)] == this.references[list][quarter(b)]
            })
        };
        let is_even = |first: usize| [1, 4, 5].iter().all(|next| is_same(first, first + next));
        let firsts = [0, 2, 8, 10];
        let even = firsts.map(is_even);
        if even == [true; 4] && firsts.iter().all(|&first| is_same(0, first)) {
            self.this().is_even = this.coded & 0xFFFF == 0;
            self.move_part(&this, 0, 16);
            return;
        }
        for (first, is_even) in firsts.into_iter().zip(even) {
            if is_even {
                self.move_part(&this, first, 8);
            } else {
                for next in [0, 1, 4, 5] {
                    self.move_part(&this, first + next, 4);
                }
            }
        }
    }

    /// Predicts a square that begins with a block.
    fn move_part(&mut self, this: &Macroblock, block: usize, size: usize) {
        let quarter = block / 8 * 2 + block % 4 / 2;
        let x = 16 * self.place[0] + 4 * (block % 4);
        let y = 16 * self.place[1] + 4 * (block / 4);
        for plane in 0..3 {
            let half = usize::from(plane > 0);
            let (at, size) = ([x >> half, y >> half], size >> half);
            let stride = (16 * self.of.wide) >> half;
            let mut samples: Option<Samples> = None;
            for list in 0..2 {
                let Ok(number) = usize::try_from(this.references[list][quarter]) else {
                    continue;
                };
                let from = &self.of.references[self.of.lists[list][number]];
                let from = Plane {
                    samples: &from.planes[plane],
                    wide: stride,
                };
                let motion = this.motion[list][block];
                let at = at.map(|at| at as i32);
                let mut to = [0; 256];
                if plane == 0 {
                    inter::luma(from, at, size, motion, &mut to);
                } else {
                    inter::chroma(from, at, size, motion, &mut to);
                }
                if let Some(weights) = &self.head.weights {
                    inter::weigh(&mut to, weights[number][plane]);
                }
                match &mut samples {
                    Some(samples) => inter::mix(samples, &to),
                    None => samples = Some(to),
                }
            }
            let Some(samples) = samples else {
                continue;
            };
            let start = at[1] * stride + at[0];
            let lines = self.picture.planes[plane][start..].chunks_mut(stride);
            for (line, samples) in lines.zip(samples.as_chunks::<16>().0).take(size) {
                line[..size].copy_from_slice(&samples[..size]);
            }
        }
    }
}
