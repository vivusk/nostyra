//! Volumes: closed shapes that are not drawn themselves. What lies inside of them gets other
//! colours, which gives shadows and spots of light.
//!
//! A dot is inside if an odd number of the shape's sides is in front of it. One after the
//! other, volumes add what is inside of them to the area, or take it away.

use crate::face::{Face, Outlines, Steps, BLOCKS, LANES};

/// The sides that a tile may have in a group of dots, together. No game comes near; it limits
/// the memory that damaged lists take.
const MOST_CUTS: usize = 1 << 16;

/// Some dots that a side of a volume covers, all in one group.
#[derive(Clone, Copy)]
struct Cut {
    volume: u32,
    mask: u32,
    /// The next cut of the same group.
    next: u32,
    depth: [f32; LANES],
}

const LAST: u32 = u32::MAX;

/// What a volume does to the area.
#[derive(Clone, Copy)]
enum Effect {
    /// The list ended before the volume did.
    None,
    Add,
    TakeAway,
}

/// The volumes of a tile for one kind of polygons.
pub struct Volumes {
    effects: Vec<Effect>,
    cuts: Vec<Cut>,
    /// The first and the last cut of each group.
    chains: Box<[[u32; 2]; BLOCKS]>,
    counts: Box<[u32; BLOCKS]>,
}

impl Volumes {
    pub fn new() -> Self {
        Self {
            effects: Vec::new(),
            cuts: Vec::new(),
            chains: Box::new([[LAST; 2]; BLOCKS]),
            counts: Box::new([0; BLOCKS]),
        }
    }

    pub fn clear(&mut self) {
        self.effects.clear();
        if !self.cuts.is_empty() {
            self.cuts.clear();
            self.chains.fill([LAST; 2]);
            self.counts.fill(0);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cuts.is_empty()
    }

    /// Takes the next side in the list. `first_word` tells whether it completes its volume,
    /// also if no dot of the tile can see it.
    pub fn push(&mut self, first_word: u32, side: Option<(Face, Outlines)>, steps: &Steps) {
        if self.effects.is_empty() {
            self.effects.push(Effect::None);
        }
        if let Some((face, outlines)) = side {
            for outline in outlines.iter().flatten() {
                outline.for_each(steps, |block, outside| {
                    let mask = (0..LANES)
                        .fold(0, |mask, lane| mask | u32::from(outside[lane] >= 0) << lane);
                    if mask != 0 {
                        self.cut(block, mask, face.depth.lanes(block, steps));
                    }
                });
            }
        }
        let effect = match first_word >> 29 {
            1 => Effect::Add,
            2 => Effect::TakeAway,
            _ => return,
        };
        if let Some(last) = self.effects.last_mut() {
            *last = effect;
        }
        self.effects.push(Effect::None);
    }

    fn cut(&mut self, block: usize, mask: u32, depth: [f32; LANES]) {
        if self.cuts.len() == MOST_CUTS {
            return;
        }
        let place = self.cuts.len() as u32;
        self.cuts.push(Cut {
            volume: self.effects.len() as u32 - 1,
            mask,
            next: LAST,
            depth,
        });
        self.counts[block] += 1;
        let [first, last] = &mut self.chains[block];
        if *first == LAST {
            *first = place;
        } else {
            self.cuts[*last as usize].next = place;
        }
        *last = place;
    }

    /// Cuts of a group.
    pub fn count(&self, block: usize) -> u32 {
        self.counts[block]
    }

    /// The dots of a group that are inside, if they are so far away.
    pub fn inside(&self, block: usize, depth: &[f32; LANES]) -> u32 {
        let mut next = self.chains[block][0];
        let (mut area, mut volume, mut is_odd) = (0, 0, 0);
        while next != LAST {
            let cut = &self.cuts[next as usize];
            if cut.volume != volume {
                area = self.complete(area, volume, is_odd);
                (volume, is_odd) = (cut.volume, 0);
            }
            let mut nearer = 0;
            for (lane, (side, dot)) in cut.depth.iter().zip(depth).enumerate() {
                nearer |= u32::from(side > dot) << lane;
            }
            is_odd ^= nearer & cut.mask;
            next = cut.next;
        }
        self.complete(area, volume, is_odd)
    }

    fn complete(&self, area: u32, volume: u32, inside: u32) -> u32 {
        match self.effects.get(volume as usize) {
            Some(Effect::Add) => area | inside,
            Some(Effect::TakeAway) => area & !inside,
            _ => area,
        }
    }
}
