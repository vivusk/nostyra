//! What a stream says about itself: parameter sets and the heads of slices (7.3.2, 7.3.3).

use nostyra_core_kit::state_fields;

use super::bits::Bits;
use super::{Trouble, MOST_HIGH, MOST_REFERENCES, MOST_WIDE};

/// Of the sequence parameter set, as far as pictures of the PSP need it.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Sequence {
    pub id: u32,
    pub frame_number_bits: u32,
    /// Of the number that says in which order pictures are shown. 0: they are shown as they
    /// come.
    pub order_bits: u32,
    pub references: u32,
    /// In macroblocks.
    pub wide: u32,
    pub high: u32,
    pub moves_quarters: bool,
    /// Brightness goes from 0 to 255.
    pub is_full: bool,
}

state_fields!(Sequence: id, frame_number_bits, order_bits, references, wide, high,
    moves_quarters, is_full);

/// Picture parameter sets that a film may have.
pub const MOST_SETTINGS: usize = 4;

/// Of a picture parameter set.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Settings {
    /// It has something that is not supported.
    pub is_refused: bool,
    pub sequence: u32,
    pub has_order_of_bottom: bool,
    /// How many pictures the two lists have. 0 if there are no settings yet.
    pub active: [u32; 2],
    pub is_weighted: bool,
    pub quantizer: i32,
    pub chroma_offset: i32,
    pub has_filter_control: bool,
    pub has_redundant: bool,
}

state_fields!(Settings: is_refused, sequence, has_order_of_bottom, active, is_weighted, quantizer,
    chroma_offset, has_filter_control, has_redundant);

/// 1 << the logarithm, times a sample, plus the offset.
#[derive(Clone, Copy, Default)]
pub struct Weight {
    pub logarithm: u32,
    pub weight: i32,
    pub offset: i32,
}

/// What the filter between blocks does in a slice.
#[derive(Clone, Copy, Default)]
pub struct Filter {
    pub is_on: bool,
    pub stops_at_slices: bool,
    pub alpha: i8,
    pub beta: i8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    P,
    B,
    I,
}

pub struct Head {
    pub settings: Settings,
    pub first: usize,
    pub kind: Kind,
    /// Other pictures may be made from this one.
    pub is_reference: bool,
    /// Nothing from before is needed any more.
    pub is_start: bool,
    pub frame_number: u32,
    pub order: u32,
    pub order_of_bottom: i32,
    pub active: [u32; 2],
    /// Of each picture in the first list, for its three planes.
    pub weights: Option<[[Weight; 3]; MOST_REFERENCES]>,
    /// Which of the start values for contexts.
    pub starts: usize,
    pub quantizer: i32,
    pub filter: Filter,
}

fn only(is_so: bool, what: &'static str) -> Result<(), Trouble> {
    if is_so {
        Ok(())
    } else {
        Err(Trouble::Unsupported(what))
    }
}

fn in_range<T: PartialOrd>(number: T, from: T, to: T) -> Result<T, Trouble> {
    if number >= from && number <= to {
        Ok(number)
    } else {
        Err(Trouble::Damaged)
    }
}

impl Sequence {
    pub fn read(bytes: &[u8]) -> Result<Self, Trouble> {
        let mut bits = Bits::new(bytes);
        let profile = bits.number(8)?;
        bits.number(16)?;
        only(matches!(profile, 66 | 77), "profile")?;
        let id = in_range(bits.short()?, 0, 31)?;
        let frame_number_bits = 4 + in_range(bits.short()?, 0, 12)?;
        let order_bits = match bits.short()? {
            0 => 4 + in_range(bits.short()?, 0, 12)?,
            2 => 0,
            _ => return Err(Trouble::Unsupported("order of pictures")),
        };
        let references = bits.short()?;
        only(references as usize <= MOST_REFERENCES, "references")?;
        only(!bits.flag()?, "missing pictures")?;
        let (wide, high) = (bits.short()? + 1, bits.short()? + 1);
        only(
            wide as usize <= MOST_WIDE && high as usize <= MOST_HIGH,
            "size",
        )?;
        only(bits.flag()?, "fields")?;
        Ok(Self {
            id,
            frame_number_bits,
            order_bits,
            references: references.max(1),
            wide,
            high,
            moves_quarters: bits.flag()?,
            is_full: Self::read_range(&mut bits).unwrap_or(false),
        })
    }

    /// Whether brightness goes from 0 to 255, from what is not needed to decode anything
    /// (7.3.2.1, E.1.1).
    fn read_range(bits: &mut Bits<'_>) -> Result<bool, Trouble> {
        if bits.flag()? {
            for _ in 0..4 {
                bits.short()?;
            }
        }
        if !bits.flag()? {
            return Ok(false);
        }
        if bits.flag()? && bits.number(8)? == 255 {
            bits.number(32)?;
        }
        if bits.flag()? {
            bits.flag()?;
        }
        if !bits.flag()? {
            return Ok(false);
        }
        bits.number(3)?;
        bits.flag()
    }
}

impl Settings {
    /// The number of a set, and what it says.
    pub fn read(bytes: &[u8]) -> Result<(usize, Result<Self, Trouble>), Trouble> {
        let mut bits = Bits::new(bytes);
        let id = in_range(bits.short()?, 0, 255)?;
        Ok((id as usize, Self::read_rest(&mut bits)))
    }

    fn read_rest(bits: &mut Bits<'_>) -> Result<Self, Trouble> {
        let sequence = bits.short()?;
        only(bits.flag()?, "variable length codes")?;
        let has_order_of_bottom = bits.flag()?;
        only(bits.short()? == 0, "groups of slices")?;
        let active = [bits.short()?, bits.short()?].map(|last| last.saturating_add(1));
        let is_weighted = bits.flag()?;
        only(bits.number(2)? == 0, "weights in B slices")?;
        let quantizer = 26 + in_range(bits.signed()?, -26, 25)?;
        bits.signed()?;
        let chroma_offset = in_range(bits.signed()?, -12, 12)?;
        let has_filter_control = bits.flag()?;
        only(!bits.flag()?, "constrained prediction")?;
        Ok(Self {
            is_refused: false,
            sequence,
            has_order_of_bottom,
            active,
            is_weighted,
            quantizer,
            chroma_offset,
            has_filter_control,
            has_redundant: bits.flag()?,
        })
    }
}

impl Head {
    /// `unit` is the first byte of the unit. Gives the bytes behind the head as well.
    pub fn read<'a>(
        unit: u8,
        bytes: &'a [u8],
        sequence: &Sequence,
        settings: &[Settings; MOST_SETTINGS],
    ) -> Result<(Self, &'a [u8]), Trouble> {
        let mut bits = Bits::new(bytes);
        let first = bits.short()? as usize;
        let kind = match bits.short()? % 5 {
            0 => Kind::P,
            1 => Kind::B,
            2 => Kind::I,
            _ => return Err(Trouble::Unsupported("switching slices")),
        };
        let settings = *settings
            .get(bits.short()? as usize)
            .ok_or(Trouble::Unsupported("many parameter sets"))?;
        only(!settings.is_refused, "parameters")?;
        if settings.active[0] == 0 {
            // A stream that begins in the middle.
            return Err(Trouble::Damaged);
        }
        only(settings.sequence == sequence.id, "several parameter sets")?;
        let frame_number = bits.number(sequence.frame_number_bits)?;
        let (is_reference, is_start) = (unit >> 5 & 3 != 0, unit & 31 == 5);
        if is_start {
            bits.short()?;
        }
        let (mut order, mut order_of_bottom) = (0, 0);
        if sequence.order_bits != 0 {
            order = bits.number(sequence.order_bits)?;
            if settings.has_order_of_bottom {
                order_of_bottom = bits.signed()?;
            }
        }
        if settings.has_redundant {
            only(bits.short()? == 0, "redundant pictures")?;
        }
        if kind == Kind::B {
            only(bits.flag()?, "motion by time")?;
        }
        let mut active = match kind {
            Kind::I => [0, 0],
            Kind::P => [settings.active[0], 0],
            Kind::B => settings.active,
        };
        if kind != Kind::I && bits.flag()? {
            for active in active.iter_mut().filter(|active| **active != 0) {
                *active = bits.short()?.saturating_add(1);
            }
        }
        only(
            active
                .iter()
                .all(|&count| count as usize <= MOST_REFERENCES),
            "references",
        )?;
        for _ in active.iter().filter(|&&count| count != 0) {
            only(!bits.flag()?, "another order of references")?;
        }
        let mut weights = None;
        if settings.is_weighted && kind == Kind::P {
            weights = Some(read_weights(&mut bits, active[0] as usize)?);
        }
        if is_reference {
            if is_start {
                bits.flag()?;
                only(!bits.flag()?, "references for long")?;
            } else {
                only(!bits.flag()?, "marks of references")?;
            }
        }
        let starts = match kind {
            Kind::I => 0,
            _ => 1 + in_range(bits.short()?, 0, 2)? as usize,
        };
        let quantizer = bits.signed()?.saturating_add(settings.quantizer);
        let quantizer = in_range(quantizer, 0, 51)?;
        let mut filter = Filter {
            is_on: true,
            ..Filter::default()
        };
        if settings.has_filter_control {
            let how = in_range(bits.short()?, 0, 2)?;
            (filter.is_on, filter.stops_at_slices) = (how != 1, how == 2);
            if filter.is_on {
                filter.alpha = 2 * in_range(bits.signed()?, -6, 6)? as i8;
                filter.beta = 2 * in_range(bits.signed()?, -6, 6)? as i8;
            }
        }
        let head = Self {
            settings,
            first,
            kind,
            is_reference,
            is_start,
            frame_number,
            order,
            order_of_bottom,
            active,
            weights,
            starts,
            quantizer,
            filter,
        };
        Ok((head, bits.rest()))
    }
}

fn read_weights(
    bits: &mut Bits<'_>,
    count: usize,
) -> Result<[[Weight; 3]; MOST_REFERENCES], Trouble> {
    let logarithms = [
        in_range(bits.short()?, 0, 7)?,
        in_range(bits.short()?, 0, 7)?,
    ];
    let mut weights = [[Weight::default(); 3]; MOST_REFERENCES];
    for weights in weights.iter_mut().take(count) {
        let (luma, chroma) = weights.split_at_mut(1);
        for (planes, logarithm) in [luma, chroma].into_iter().zip(logarithms) {
            let is_there = bits.flag()?;
            for weight in planes {
                *weight = Weight {
                    logarithm,
                    weight: 1 << logarithm,
                    offset: 0,
                };
                if is_there {
                    weight.weight = in_range(bits.signed()?, -128, 127)?;
                    weight.offset = in_range(bits.signed()?, -128, 127)?;
                }
            }
        }
    }
    Ok(weights)
}
