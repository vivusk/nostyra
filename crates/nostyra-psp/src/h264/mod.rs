//! Pictures of films: a decoder for the part of ITU-T H.264 that films of the PSP use, written
//! from the text of the standard of May 2003. Numbers of sections and tables are from there.
//!
//! It takes the main profile with arithmetic coding, whole frames of up to 480x272 samples,
//! two pictures that others are made from, B slices with motion from their neighbours, and
//! weights in P slices. Everything else is refused with a word about what it was. There are
//! only whole numbers and one thread, so that pictures are the same everywhere.
//!
//! What comes from a stream is not trusted: sizes and counts have limits, each macroblock is
//! decoded once at most, and one that cannot be read leaves what the last picture had there.
//! Parameters that cannot be read leave the old ones, which are most likely the same. After
//! some that are not supported, nothing is decoded until there are others.

pub mod bits;
mod cabac;
mod cabac_tables;
mod deblock;
mod headers;
mod inter;
mod intra;
mod macroblock;
mod slice;
#[cfg(test)]
#[path = "../../tests/h264/mod.rs"]
pub mod streams;
#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests;
mod transform;

use nostyra_core_kit::{state_fields, StateCodec};

use headers::{Head, Kind, Sequence, Settings, MOST_SETTINGS};
use macroblock::Macroblock;
use slice::{Slice, Surroundings};

/// The largest picture, in macroblocks of 16x16 samples.
pub const MOST_WIDE: usize = 30;
pub const MOST_HIGH: usize = 17;
/// Pictures that others may be made from.
const MOST_REFERENCES: usize = 2;
/// Those, and one that waits without being a reference.
const MOST_PICTURES: usize = MOST_REFERENCES + 1;
/// Slices that cannot be read, until the rest of a picture is given up.
const MOST_FAILURES: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// The stream is not as it should be. What could be read is in the picture.
    Damaged,
    /// Nobody has seen this in a film of the PSP yet.
    Unsupported(&'static str),
}

#[derive(Default)]
pub struct Picture {
    /// Macroblocks in a row, and rows of them.
    pub size: [usize; 2],
    /// Levels go from 0 to 255, instead of from 16 to 235.
    pub is_full: bool,
    /// Brightness, and the two others with half the size.
    pub planes: [Vec<u8>; 3],
    /// Of each macroblock, the blocks that hardly move.
    still: Vec<u16>,
    frame_number: u32,
    /// When it is shown, after the last start.
    order: i32,
    is_reference: bool,
    /// It was not shown yet, since others may come before it.
    waits: bool,
    is_shown: bool,
}

/// Numbers of the last pictures.
#[derive(Clone, Copy, Default)]
struct Before {
    frame_number: u32,
    /// What came round of the frame numbers, and of the numbers for the order.
    frame_rounds: i32,
    order_rounds: i32,
    order: u32,
}

state_fields!(Before: frame_number, frame_rounds, order_rounds, order);

#[derive(Default)]
pub struct Decoder {
    sequence: Sequence,
    settings: [Settings; MOST_SETTINGS],
    before: Before,
    /// Those that others are made from, and one that waits.
    pictures: Vec<Picture>,
    /// The last one that was shown, if it is not among those.
    last: Picture,
    /// Memory for the next ones.
    spare: Vec<Picture>,
    blocks: Vec<Macroblock>,
}

/// What a call of [`Decoder::decode`] has found.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Found {
    /// There is a picture to show.
    pub has_picture: bool,
    pub trouble: Option<Trouble>,
}

impl Decoder {
    /// The picture to show, after a call that has said so.
    pub fn picture(&self) -> &Picture {
        let shown = self.pictures.iter().find(|picture| picture.is_shown);
        shown.unwrap_or(&self.last)
    }

    /// Decodes one picture from all units that belong to it.
    pub fn decode(&mut self, stream: &[u8]) -> Found {
        let mut current: Option<(Picture, Head)> = None;
        let mut trouble = None;
        let (mut slices, mut failures) = (0, 0);
        for unit in bits::units(stream) {
            let Some((&head, bytes)) = unit.split_first() else {
                continue;
            };
            let bytes = bits::without_guards(bytes);
            let done = match head & 31 {
                1 | 5 if failures == MOST_FAILURES => break,
                1 | 5 => {
                    // Each that is good has a macroblock at least, so that there are few.
                    slices += 1;
                    let done = self.decode_slice(head, &bytes, &mut current, slices);
                    failures += u32::from(done.is_err());
                    done
                }
                2..=4 => Err(Trouble::Unsupported("divided slices")),
                7 => self.begin(Sequence::read(&bytes), current.is_some()),
                8 => self.set(Settings::read(&bytes)),
                _ => Ok(()),
            };
            if let Err(error) = done {
                trouble = trouble.or(Some(error));
            }
        }
        let has_picture = current.is_some_and(|(picture, head)| self.finish(picture, &head));
        Found {
            has_picture,
            trouble,
        }
    }

    /// Gives the picture that still waits after the last one, if there is one.
    pub fn end(&mut self) -> bool {
        self.show_none();
        let waiting = self.pictures.iter_mut().find(|picture| picture.waits);
        let has_one = waiting.is_some();
        if let Some(picture) = waiting {
            (picture.waits, picture.is_shown) = (false, true);
        }
        self.drop_unused();
        has_one
    }

    /// Another sequence begins, unless one is in the middle of a picture.
    fn begin(
        &mut self,
        sequence: Result<Sequence, Trouble>,
        has_picture: bool,
    ) -> Result<(), Trouble> {
        let (sequence, done) = match sequence {
            Ok(sequence) => (sequence, Ok(())),
            Err(Trouble::Damaged) => return Err(Trouble::Damaged),
            Err(error) => (Sequence::default(), Err(error)),
        };
        if sequence != self.sequence {
            if has_picture {
                return Err(Trouble::Damaged);
            }
            (self.sequence, self.before) = (sequence, Before::default());
            // The one that waits is shown all the same.
            for picture in &mut self.pictures {
                picture.is_reference = false;
            }
            self.drop_unused();
        }
        done
    }

    /// What is wrong with some settings is told, but does no harm if nothing uses them.
    fn set(
        &mut self,
        read: Result<(usize, Result<Settings, Trouble>), Trouble>,
    ) -> Result<(), Trouble> {
        let (id, settings) = read?;
        let settings = match settings {
            Err(Trouble::Unsupported(_)) => Settings {
                is_refused: true,
                ..Settings::default()
            },
            settings => settings?,
        };
        if let Some(place) = self.settings.get_mut(id) {
            *place = settings;
        }
        Ok(())
    }

    /// `current` is the picture that the slice belongs to, if there was one before.
    fn decode_slice(
        &mut self,
        unit: u8,
        bytes: &[u8],
        current: &mut Option<(Picture, Head)>,
        number: u16,
    ) -> Result<(), Trouble> {
        if self.sequence.wide == 0 {
            // A stream that begins in the middle.
            return Err(Trouble::Damaged);
        }
        let (head, bytes) = Head::read(unit, bytes, &self.sequence, &self.settings)?;
        let mut picture = match current.take() {
            Some((picture, first)) => {
                let is_same = first.frame_number == head.frame_number
                    && first.is_reference == head.is_reference
                    && first.is_start == head.is_start
                    && first.settings == head.settings
                    && first.order == head.order;
                if !is_same {
                    *current = Some((picture, first));
                    return Err(Trouble::Unsupported("several pictures at once"));
                }
                picture
            }
            None => self.new_picture(&head),
        };
        let lists = self.lists(&head, picture.order);
        let of = Surroundings {
            wide: self.sequence.wide as usize,
            references: &self.pictures,
            lists: [&lists[0], &lists[1]],
            chroma_offset: head.settings.chroma_offset,
            moves_quarters: self.sequence.moves_quarters,
            number,
        };
        let done = Slice::new(&head, bytes, &mut picture, &mut self.blocks, of).run();
        *current = Some((picture, head));
        done
    }

    /// A picture that is the last one until something is decoded.
    fn new_picture(&mut self, head: &Head) -> Picture {
        let count = (self.sequence.wide * self.sequence.high) as usize;
        self.blocks.clear();
        self.blocks.resize(count, Macroblock::default());
        let mut picture = self.spare.pop().unwrap_or_default();
        let last = self.pictures.iter().filter(|picture| picture.is_reference);
        let last = last.max_by_key(|picture| self.age(picture, head));
        for (i, plane) in picture.planes.iter_mut().enumerate() {
            match last {
                Some(last) => plane.clone_from(&last.planes[i]),
                None => {
                    plane.clear();
                    let (size, sample) = if i == 0 { (256, 0) } else { (64, 128) };
                    plane.resize(count * size, sample);
                }
            }
        }
        picture.still.clear();
        picture.still.resize(count, 0);
        picture.size = [self.sequence.wide, self.sequence.high].map(|size| size as usize);
        picture.is_full = self.sequence.is_full;
        picture.frame_number = head.frame_number;
        picture.order = self.order(head);
        picture.is_reference = head.is_reference;
        (picture.waits, picture.is_shown) = (false, false);
        picture
    }

    /// The number of a reference as it is when there is no end to them, for a picture that has
    /// `head`: the larger, the newer (8.2.4.1).
    fn age(&self, picture: &Picture, head: &Head) -> i32 {
        let number = picture.frame_number as i32;
        if picture.frame_number > head.frame_number {
            number - (1 << self.sequence.frame_number_bits)
        } else {
            number
        }
    }

    /// When a picture is shown (8.2.1).
    fn order(&mut self, head: &Head) -> i32 {
        if head.is_start {
            self.before = Before::default();
        }
        let before = self.before;
        if self.sequence.order_bits == 0 {
            let mut rounds = before.frame_rounds;
            if before.frame_number > head.frame_number {
                rounds = rounds.wrapping_add(1 << self.sequence.frame_number_bits);
            }
            (self.before.frame_rounds, self.before.frame_number) = (rounds, head.frame_number);
            let order = rounds
                .wrapping_add(head.frame_number as i32)
                .wrapping_mul(2);
            return order.wrapping_sub((!head.is_reference).into());
        }
        let whole = 1 << self.sequence.order_bits;
        let step = head.order as i32 - before.order as i32;
        let rounds = if step <= -whole / 2 {
            before.order_rounds.wrapping_add(whole)
        } else if step > whole / 2 {
            before.order_rounds.wrapping_sub(whole)
        } else {
            before.order_rounds
        };
        if head.is_reference {
            (self.before.order_rounds, self.before.order) = (rounds, head.order);
        }
        let order = rounds.wrapping_add(head.order as i32);
        order.min(order.wrapping_add(head.order_of_bottom))
    }

    /// The two lists of references for a slice (8.2.4.2).
    fn lists(&self, head: &Head, order: i32) -> [Vec<usize>; 2] {
        let all = (0..self.pictures.len()).filter(|&i| self.pictures[i].is_reference);
        let mut all: Vec<usize> = all.collect();
        let mut lists = match head.kind {
            Kind::I => return Default::default(),
            Kind::P => {
                all.sort_by_key(|&i| -self.age(&self.pictures[i], head));
                [all, Vec::new()]
            }
            Kind::B => {
                // From this picture back and then on, and the other way round.
                let key = |i: usize| i64::from(self.pictures[i].order) - i64::from(order);
                let mut other = all.clone();
                all.sort_by_key(|&i| (key(i) > 0, key(i).abs()));
                other.sort_by_key(|&i| (key(i) <= 0, key(i).abs()));
                if other.len() > 1 && all == other {
                    other.swap(0, 1);
                }
                [all, other]
            }
        };
        for (list, count) in lists.iter_mut().zip(head.active) {
            list.truncate(count as usize);
        }
        lists
    }

    /// Everything of a picture is decoded. Whether there is one to show now.
    fn finish(&mut self, mut picture: Picture, head: &Head) -> bool {
        let wide = self.sequence.wide as usize;
        let offset = head.settings.chroma_offset;
        deblock::filter(&mut picture.planes, &self.blocks, wide, offset);
        self.show_none();
        // Without numbers for the order, pictures are shown as they come.
        let has_other = self.pictures.iter().any(|other| other.waits);
        picture.waits = self.sequence.order_bits != 0 || has_other;
        picture.is_shown = !picture.waits;
        if picture.waits {
            if let Some(other) = self.pictures.iter_mut().find(|other| other.waits) {
                let is_first = !head.is_start && picture.order < other.order;
                let shown = if is_first { &mut picture } else { other };
                (shown.waits, shown.is_shown) = (false, true);
            }
        }
        let has_one = picture.is_shown || self.pictures.iter().any(|other| other.is_shown);
        // Which ones can still be used (8.2.5).
        if head.is_start {
            for other in &mut self.pictures {
                other.is_reference = false;
            }
        } else if head.is_reference {
            let count = self.pictures.iter().filter(|other| other.is_reference);
            if count.count() >= self.sequence.references as usize {
                let ages = self.pictures.iter().map(|other| self.age(other, head));
                let oldest = ages
                    .enumerate()
                    .filter(|&(i, _)| self.pictures[i].is_reference);
                if let Some((oldest, _)) = oldest.min_by_key(|&(_, age)| age) {
                    self.pictures[oldest].is_reference = false;
                }
            }
        }
        self.pictures.push(picture);
        self.drop_unused();
        has_one
    }

    fn show_none(&mut self) {
        for picture in &mut self.pictures {
            picture.is_shown = false;
        }
    }

    /// Takes away what nobody needs. The one that is shown stays until the next.
    fn drop_unused(&mut self) {
        let is_kept = |picture: &Picture| picture.is_reference || picture.waits;
        let (kept, others) = std::mem::take(&mut self.pictures)
            .into_iter()
            .partition::<Vec<_>, _>(is_kept);
        self.pictures = kept;
        for picture in others {
            if picture.is_shown {
                let last = std::mem::replace(&mut self.last, picture);
                self.spare.push(last);
            } else {
                self.spare.push(picture);
            }
        }
        self.spare.truncate(2);
    }
}

/// What a save state keeps: all but the picture that is shown, which the program has already.
impl Decoder {
    pub fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.field("sequence", &mut self.sequence);
        codec.field("settings", &mut self.settings);
        codec.field("before", &mut self.before);
        let sequence = self.sequence;
        if codec.is_loading() {
            let is_good = sequence.wide as usize <= MOST_WIDE
                && sequence.high as usize <= MOST_HIGH
                && sequence.frame_number_bits <= 16
                && sequence.order_bits <= 16
                && sequence.references as usize <= MOST_REFERENCES
                && (self.settings.iter()).all(|set| (-12..=12).contains(&set.chroma_offset));
            if !is_good {
                *self = Self::default();
            }
            self.pictures.clear();
            self.before.frame_number &= 0xFFFF;
            self.before.order &= 0xFFFF;
        }
        let mut nothing = Picture::default();
        for i in 0..MOST_PICTURES {
            let picture = self.pictures.get_mut(i);
            let mut is_there = picture.is_some();
            codec.field("is_there", &mut is_there);
            let mut loaded = Picture::default();
            let picture = match picture {
                Some(picture) => picture,
                None if codec.is_loading() => &mut loaded,
                None => &mut nothing,
            };
            let mut size = picture.size.map(|size| size as u32);
            codec.field("size", &mut size);
            picture.size = [
                (size[0] as usize).min(MOST_WIDE),
                (size[1] as usize).min(MOST_HIGH),
            ];
            let count = picture.size[0] * picture.size[1];
            codec.field("is_full", &mut picture.is_full);
            codec.field("frame_number", &mut picture.frame_number);
            codec.field("order", &mut picture.order);
            codec.field("is_reference", &mut picture.is_reference);
            codec.field("waits", &mut picture.waits);
            const MOST: usize = MOST_WIDE * MOST_HIGH;
            for (plane, size) in picture.planes.iter_mut().zip([256, 64, 64]) {
                // The state always has the same size.
                plane.resize(MOST * size, 0);
                codec.bytes(plane);
                plane.truncate(count * size);
            }
            picture.still.resize(MOST, 0);
            for still in &mut picture.still {
                codec.field("still", still);
            }
            picture.still.truncate(count);
            if codec.is_loading() && is_there {
                self.add_loaded(loaded);
            }
        }
    }

    /// What a state has is not trusted either.
    fn add_loaded(&mut self, mut picture: Picture) {
        let size = [self.sequence.wide, self.sequence.high].map(|size| size as usize);
        let references = self.pictures.iter().filter(|other| other.is_reference);
        picture.is_reference &= picture.size == size && references.count() < MOST_REFERENCES;
        picture.waits &= !self.pictures.iter().any(|other| other.waits);
        picture.frame_number &= 0xFFFF;
        if picture.size[0] * picture.size[1] != 0 && (picture.is_reference || picture.waits) {
            self.pictures.push(picture);
        }
    }
}
