//! Draws one tile of 32x32 dots: first who is in front, then the colours of those only.

// Loops over the lanes of several arrays read better with a number.
#![allow(clippy::needless_range_loop)]

use crate::face::{
    Face, Inside, Outline, Outlines, Plane, Reader, Steps, BLOCKS, LANES, NO_PAINT, SIDE,
};
use crate::paint::{blend, Colors, Paint, Shelf};
use crate::pvr::reg;
use crate::scene::{Pass, Scene, Tile};
use crate::volume::Volumes;
use crate::vram::word;

/// What the parts of a picture cost, in nanoseconds or so. A tile that has no more to spend
/// draws the rest wrong, or not at all: that is for damaged lists only.
mod cost {
    pub const ENTRY: u32 = 50;
    /// Besides 1 for each group of dots around it.
    pub const TRIANGLE: u32 = 80;
    /// A piece that is blended, or may have holes.
    pub const PIECE: u32 = 100;
    /// A piece that is looked at to find the farthest one.
    pub const LOOK: u32 = 5;
    /// A side of a volume that may be before a piece.
    pub const CUT: u32 = 6;
}

/// False if there is not enough left.
#[inline(always)]
fn spend(effort: &mut u32, cost: u32) -> bool {
    let is_enough = *effort >= cost;
    *effort = effort.saturating_sub(cost);
    is_enough
}

/// Nobody has drawn here.
const NOBODY: u32 = u32::MAX;

/// What it took, for those who measure.
#[derive(Clone, Copy, Default, Debug)]
pub struct Work {
    /// Triangles that cover a dot of a tile.
    pub faces: u64,
    /// Dots of opaque, and of translucent triangles that are in front.
    pub opaque: u64,
    pub translucent: u64,
    /// Groups of eight dots that got colours.
    pub groups: u64,
    /// See [`cost`].
    pub effort: u64,
}

impl Work {
    pub fn add(&mut self, other: &Self) {
        self.faces += other.faces;
        self.opaque += other.opaque;
        self.translucent += other.translucent;
        self.groups += other.groups;
        self.effort += other.effort;
    }
}

/// Some dots of a translucent triangle, all in one group.
#[derive(Clone, Copy)]
struct Piece {
    face: u32,
    mask: u32,
    /// The next piece of the same group.
    next: u32,
    depth: [f32; LANES],
}

const LAST: u32 = u32::MAX;

/// Pieces that a tile may have. No game comes near; it limits the memory that damaged lists
/// take.
const MOST_PIECES: usize = 1 << 19;

/// The pieces of a group, from the first to the last.
#[derive(Clone, Copy)]
struct Chain {
    first: u32,
    last: u32,
    last_face: u32,
    /// Each piece is in front of the ones before.
    is_ordered: bool,
}

const EMPTY: Chain = Chain {
    first: LAST,
    last: LAST,
    last_face: 0,
    is_ordered: true,
};

pub struct Painter {
    depth: Box<[[f32; LANES]; BLOCKS]>,
    owner: Box<[[u32; LANES]; BLOCKS]>,
    pub colors: Box<[Colors; BLOCKS]>,
    /// The chip's second buffer: programs put several translucent layers together there and
    /// then draw them as one.
    apart: Box<[Colors; BLOCKS]>,
    /// The present tile has something there.
    has_apart: bool,
    /// This is the tile's first pass: nothing is in its buffers yet.
    is_first: bool,
    /// The nearest translucent dots so far.
    front: Box<[[f32; LANES]; BLOCKS]>,
    chains: Box<[Chain; BLOCKS]>,
    pieces: Vec<Piece>,
    faces: Vec<Face>,
    paints: Vec<Paint>,
    pub shelf: Shelf,
    order: Vec<u32>,
    /// What the present tile may still cost. See [`cost`].
    effort: u32,
    outlines: Vec<Outlines>,
    volumes: Volumes,
    steps: Steps,
    pub work: Work,
}

/// All ones where a dot is nearer or farther, as a program wants it.
#[inline(always)]
fn compare(
    how: u32,
    new: &[f32; LANES],
    old: &[f32; LANES],
    outside: &[i32; LANES],
) -> [u32; LANES] {
    #[inline(always)]
    fn all(
        new: &[f32; LANES],
        old: &[f32; LANES],
        outside: &[i32; LANES],
        test: impl Fn(f32, f32) -> bool,
    ) -> [u32; LANES] {
        let mut mask = [0; LANES];
        for lane in 0..LANES {
            let passes = test(new[lane], old[lane]) & (outside[lane] >= 0);
            mask[lane] = u32::from(passes).wrapping_neg();
        }
        mask
    }
    match how {
        6 => all(new, old, outside, |new, old| new >= old),
        4 => all(new, old, outside, |new, old| new > old),
        7 => all(new, old, outside, |_, _| true),
        3 => all(new, old, outside, |new, old| new <= old),
        1 => all(new, old, outside, |new, old| new < old),
        2 => all(new, old, outside, |new, old| new == old),
        5 => all(new, old, outside, |new, old| new != old),
        _ => [0; LANES],
    }
}

/// Takes the new numbers where `mask` is all ones. With bits, because an `if` for each lane
/// becomes a branch for each lane.
#[inline(always)]
fn replace(old: &mut [f32; LANES], new: &[f32; LANES], mask: &[u32; LANES]) {
    for lane in 0..LANES {
        let bits = new[lane].to_bits() & mask[lane] | old[lane].to_bits() & !mask[lane];
        old[lane] = f32::from_bits(bits);
    }
}

#[inline(always)]
fn any(mask: &[u32; LANES]) -> bool {
    mask.iter().fold(0, |all, lane| all | lane) != 0
}

#[inline(always)]
fn bits(mask: &[u32; LANES]) -> u32 {
    let mut all = 0;
    for lane in 0..LANES {
        all |= mask[lane] & 1 << lane;
    }
    all
}

#[inline(always)]
fn halves(bits: u32) -> [u16; LANES] {
    let mut mask = [0; LANES];
    for (lane, mask) in mask.iter_mut().enumerate() {
        *mask = ((bits as u16 >> lane) & 1).wrapping_neg();
    }
    mask
}

impl Painter {
    pub fn new() -> Self {
        Self {
            depth: Box::new([[0.0; LANES]; BLOCKS]),
            owner: Box::new([[0; LANES]; BLOCKS]),
            colors: Box::new([[[0; LANES]; 4]; BLOCKS]),
            apart: Box::new([[[0; LANES]; 4]; BLOCKS]),
            has_apart: false,
            is_first: true,
            front: Box::new([[0.0; LANES]; BLOCKS]),
            chains: Box::new([EMPTY; BLOCKS]),
            pieces: Vec::new(),
            faces: Vec::new(),
            paints: Vec::new(),
            shelf: Shelf::new(),
            order: Vec::new(),
            effort: 0,
            outlines: Vec::new(),
            volumes: Volumes::new(),
            steps: Steps::new(),
            work: Work::default(),
        }
    }

    /// Draws all passes of a tile into [`Self::colors`].
    pub fn draw(&mut self, scene: &Scene, tile: &Tile) {
        self.faces.clear();
        self.paints.clear();
        self.has_apart = false;
        self.effort = scene.effort_per_tile;
        let reader = Reader {
            scene,
            x: (tile.x * SIDE as u32) as f32,
            y: (tile.y * SIDE as u32) as f32,
            base: scene.registers.get(reg::PARAMETERS) & 0x00F0_0000,
            is_darker: scene.registers.get(reg::SHADOW) >> 8 & 1 != 0,
        };
        let back_depth = f32::from_bits(scene.registers.get(reg::BACK_DEPTH) & !15);
        for (number, pass) in scene.passes[tile.passes.clone()].iter().enumerate() {
            if !pass.keeps_depth {
                self.depth.fill([back_depth; LANES]);
            }
            let first = self.faces.len();
            let background = if number == 0 {
                let tag = scene.registers.get(reg::BACK);
                self.faces.push(reader.background(tag, back_depth));
                0
            } else {
                NOBODY
            };
            self.owner.fill([background; LANES]);
            self.is_first = number == 0;
            self.draw_pass(&reader, pass, first);
        }
        self.work.faces += self.faces.len() as u64;
        self.work.effort += u64::from(scene.effort_per_tile - self.effort);
    }

    /// The faces of the pass are those from `first` on, with the background.
    fn draw_pass(&mut self, reader: &Reader<'_>, pass: &Pass, first: usize) {
        let mut effort = self.effort;
        if let Some(list) = pass.lists[0] {
            for_each_face(reader, list, &mut effort, |effort, _, face| {
                let Some((face, outlines)) = face else {
                    return;
                };
                let number = self.faces.len() as u32;
                for outline in outlines.iter().flatten() {
                    spend(effort, outline.groups());
                    self.put_in_front(&face, outline, number);
                }
                self.faces.push(face);
            });
        }
        if let Some(list) = pass.lists[4] {
            for_each_face(reader, list, &mut effort, |effort, _, face| {
                let Some((face, outlines)) = face else {
                    return;
                };
                let number = self.faces.len() as u32;
                self.faces.push(face);
                for outline in outlines.iter().flatten() {
                    spend(effort, outline.groups());
                    self.put_with_holes(reader.scene, &face, outline, number, effort);
                }
            });
        }
        self.effort = effort;
        self.read_volumes(reader, pass.lists[1], first);
        self.color_owners(reader.scene);
        if let Some(list) = pass.lists[2] {
            self.chains.fill(EMPTY);
            self.pieces.clear();
            self.front.copy_from_slice(&*self.depth);
            let first = self.faces.len();
            self.read_translucent(reader, list, pass.is_sorted);
            // The chip has no volumes for what the program has sorted.
            let volumes = pass.lists[3].filter(|_| !pass.is_sorted);
            self.read_volumes(reader, volumes, first);
            for block in 0..BLOCKS {
                if self.chains[block].first != LAST {
                    self.blend_block(reader.scene, block);
                }
            }
        }
    }

    /// Prepares the volumes of a list, if they matter for a face from `first` on.
    fn read_volumes(&mut self, reader: &Reader<'_>, list: Option<u32>, first: usize) {
        self.volumes.clear();
        let is_shaded = |face: &Face| face.inside != Inside::Same;
        let Some(list) = list.filter(|_| self.faces[first..].iter().any(is_shaded)) else {
            return;
        };
        let mut effort = self.effort;
        for_each_face(reader, list, &mut effort, |effort, first_word, side| {
            if let Some((_, outlines)) = &side {
                let groups = outlines.iter().flatten().map(Outline::groups);
                spend(effort, groups.sum());
            }
            self.volumes.push(first_word, side, &self.steps);
        });
        self.effort = effort;
    }

    /// Finds out where translucent triangles can be seen. If the chip has to sort them, the
    /// farthest come first: then most dots are in order right away.
    fn read_translucent(&mut self, reader: &Reader<'_>, list: u32, is_sorted: bool) {
        let first = self.faces.len() as u32;
        let mut outlines = std::mem::take(&mut self.outlines);
        let mut order = std::mem::take(&mut self.order);
        outlines.clear();
        order.clear();
        let mut effort = self.effort;
        for_each_face(reader, list, &mut effort, |_, _, face| {
            let Some((face, new)) = face else {
                return;
            };
            order.push(self.faces.len() as u32);
            self.faces.push(face);
            outlines.push(new);
        });
        self.effort = effort;
        if !is_sorted {
            order.sort_by(|a, b| {
                let [a, b] = [a, b].map(|number| self.faces[*number as usize].middle);
                a.total_cmp(&b)
            });
        }
        for &number in &order {
            let face = self.faces[number as usize];
            for outline in outlines[(number - first) as usize].iter().flatten() {
                if spend(&mut self.effort, outline.groups()) {
                    self.collect(&face, outline, number, is_sorted);
                }
            }
        }
        (self.outlines, self.order) = (outlines, order);
    }

    #[inline(always)]
    fn put_in_front(&mut self, face: &Face, outline: &Outline, number: u32) {
        let steps = self.steps;
        let how = face.words[0] >> 29;
        let keeps_depth = face.words[0] >> 26 & 1 != 0;
        // The usual one gets a loop of its own.
        if how == 6 && !keeps_depth {
            outline.for_each(&steps, |block, outside| {
                self.own(&face.depth, &steps, (6, false), block, outside, number);
            });
        } else {
            outline.for_each(&steps, |block, outside| {
                self.own(
                    &face.depth,
                    &steps,
                    (how, keeps_depth),
                    block,
                    outside,
                    number,
                );
            });
        }
    }

    #[inline(always)]
    fn own(
        &mut self,
        plane: &Plane,
        steps: &Steps,
        (how, keeps_depth): (u32, bool),
        block: usize,
        outside: &[i32; LANES],
        number: u32,
    ) {
        let new = plane.lanes(block, steps);
        let (depth, owner) = (&mut self.depth[block], &mut self.owner[block]);
        let mask = compare(how, &new, depth, outside);
        for lane in 0..LANES {
            owner[lane] = number & mask[lane] | owner[lane] & !mask[lane];
        }
        if !keeps_depth {
            replace(depth, &new, &mask);
        }
    }

    /// The paint of a face, prepared when it is needed first.
    #[inline(always)]
    fn paint(&mut self, scene: &Scene, number: u32, is_inside: bool) -> usize {
        let paint = self.faces[number as usize].paints[usize::from(is_inside)];
        if paint == NO_PAINT {
            self.prepare_paint(scene, number, is_inside)
        } else {
            paint as usize
        }
    }

    #[inline(never)]
    fn prepare_paint(&mut self, scene: &Scene, number: u32, is_inside: bool) -> usize {
        let place = self.paints.len();
        let face = &mut self.faces[number as usize];
        face.paints[usize::from(is_inside)] = place as u32;
        self.paints
            .push(Paint::new(face, is_inside, scene, &mut self.shelf));
        place
    }

    /// Triangles whose texture has holes: dots without alpha are not there at all.
    fn put_with_holes(
        &mut self,
        scene: &Scene,
        face: &Face,
        outline: &Outline,
        number: u32,
        effort: &mut u32,
    ) {
        let steps = self.steps;
        let how = face.words[0] >> 29;
        let keeps_depth = face.words[0] >> 26 & 1 != 0;
        let limit = (scene.registers.get(reg::ALPHA_LIMIT) & 0xFF) as u16;
        let paint = self.paint(scene, number, false);
        outline.for_each(&steps, |block, outside| {
            let new = face.depth.lanes(block, &steps);
            let mut mask = compare(how, &new, &self.depth[block], outside);
            if !any(&mask) || !spend(effort, cost::PIECE) {
                return;
            }
            let alpha = self.paints[paint].colors(block, &self.steps, &scene.registers)[0];
            self.work.groups += 1;
            for lane in 0..LANES {
                if alpha[lane] < limit {
                    mask[lane] = 0;
                }
                if mask[lane] != 0 {
                    self.owner[block][lane] = number;
                    if !keeps_depth {
                        self.depth[block][lane] = new[lane];
                    }
                }
            }
        });
    }

    /// Colours for all dots that somebody owns.
    fn color_owners(&mut self, scene: &Scene) {
        for block in 0..BLOCKS {
            let owners = self.owner[block];
            let inside = if self.volumes.is_empty() {
                0
            } else {
                self.volumes.inside(block, &self.depth[block])
            };
            let mut left = 0xFF_u32;
            while left != 0 {
                let lane = left.trailing_zeros();
                let number = owners[lane as usize];
                let mut same = [0; LANES];
                for lane in 0..LANES {
                    same[lane] = u32::from(owners[lane] == number).wrapping_neg();
                }
                let mut covered = bits(&same);
                let mut is_inside = false;
                if inside != 0
                    && number != NOBODY
                    && self.faces[number as usize].inside != Inside::Same
                {
                    is_inside = inside >> lane & 1 != 0;
                    covered &= if is_inside { inside } else { !inside };
                }
                left &= !covered;
                if number == NOBODY {
                    continue;
                }
                let paint = self.paint(scene, number, is_inside);
                let colors = self.paints[paint].colors(block, &self.steps, &scene.registers);
                self.work.groups += 1;
                self.work.opaque += u64::from(covered.count_ones());
                if self.paints[paint].mode >> 24 & 3 != 0 {
                    self.own_apart(self.paints[paint].mode, block, colors, covered);
                    continue;
                }
                if covered == 0xFF {
                    self.colors[block] = colors;
                    continue;
                }
                let mask = halves(covered);
                for (channel, new) in self.colors[block].iter_mut().zip(&colors) {
                    for lane in 0..LANES {
                        channel[lane] = new[lane] & mask[lane] | channel[lane] & !mask[lane];
                    }
                }
            }
        }
    }

    /// Notes where a translucent triangle can be seen.
    #[inline(always)]
    fn collect(&mut self, face: &Face, outline: &Outline, number: u32, is_sorted: bool) {
        let steps = self.steps;
        // Without the program's own order, only what is in front of the opaque ones counts.
        let how = if is_sorted { face.words[0] >> 29 } else { 6 };
        let keeps_depth = !is_sorted || face.words[0] >> 26 & 1 != 0;
        outline.for_each(&steps, |block, outside| {
            let new = face.depth.lanes(block, &steps);
            let mask = compare(how, &new, &self.depth[block], outside);
            if !any(&mask) || self.pieces.len() == MOST_PIECES {
                return;
            }
            let chain = &mut self.chains[block];
            if !keeps_depth {
                replace(&mut self.depth[block], &new, &mask);
            }
            if !is_sorted {
                let front = &mut self.front[block];
                // With the same depth, the order of the list counts.
                let is_earlier = chain.first != LAST && number < chain.last_face;
                let mut is_behind = 0;
                for lane in 0..LANES {
                    let same = u32::from(is_earlier & (new[lane] == front[lane]));
                    is_behind |= (u32::from(new[lane] < front[lane]) | same) & mask[lane];
                }
                replace(front, &new, &mask);
                chain.is_ordered &= is_behind == 0;
            }
            let place = self.pieces.len() as u32;
            if chain.first == LAST {
                chain.first = place;
            } else {
                self.pieces[chain.last as usize].next = place;
            }
            chain.last = place;
            chain.last_face = number;
            self.pieces.push(Piece {
                face: number,
                mask: bits(&mask),
                next: LAST,
                depth: new,
            });
        });
    }

    #[inline(always)]
    fn blend_piece(&mut self, scene: &Scene, block: usize, piece: u32, mask: u32) {
        if !spend(&mut self.effort, cost::PIECE) {
            return;
        }
        let Piece { face, depth, .. } = &self.pieces[piece as usize];
        let face = *face;
        let mut inside = 0;
        if !self.volumes.is_empty()
            && self.faces[face as usize].inside != Inside::Same
            && spend(&mut self.effort, self.volumes.count(block) * cost::CUT)
        {
            inside = self.volumes.inside(block, depth) & mask;
            if inside != 0 {
                self.blend_area(scene, block, (face, true), inside);
            }
        }
        if mask != inside {
            self.blend_area(scene, block, (face, false), mask & !inside);
        }
    }

    #[inline(always)]
    fn blend_area(
        &mut self,
        scene: &Scene,
        block: usize,
        (face, is_inside): (u32, bool),
        mask: u32,
    ) {
        let paint = self.paint(scene, face, is_inside);
        let paint = &self.paints[paint];
        let colors = paint.colors(block, &self.steps, &scene.registers);
        self.work.groups += 1;
        self.work.translucent += u64::from(mask.count_ones());
        if paint.mode >> 24 & 3 != 0 {
            let mode = paint.mode;
            return self.blend_apart(mode, block, colors, mask);
        }
        blend(paint.mode, &colors, &mut self.colors[block], &halves(mask));
    }

    /// Blends with the second buffer: into it, or what is there instead of the triangle's own
    /// colours.
    #[inline(never)]
    fn blend_apart(&mut self, mode: u32, block: usize, mut colors: Colors, mask: u32) {
        self.prepare_apart();
        if mode >> 25 & 1 != 0 {
            colors = self.apart[block];
        }
        let under = if mode >> 24 & 1 != 0 {
            &mut self.apart[block]
        } else {
            &mut self.colors[block]
        };
        blend(mode, &colors, under, &halves(mask));
    }

    /// The same for dots that an opaque triangle owns: it replaces what is there.
    #[inline(never)]
    fn own_apart(&mut self, mode: u32, block: usize, mut colors: Colors, mask: u32) {
        self.prepare_apart();
        if mode >> 25 & 1 != 0 {
            colors = self.apart[block];
        }
        let mask = halves(mask);
        let put = |under: &mut Colors, new: &Colors| {
            for (channel, new) in under.iter_mut().zip(new) {
                for lane in 0..LANES {
                    channel[lane] = new[lane] & mask[lane] | channel[lane] & !mask[lane];
                }
            }
        };
        if mode >> 24 & 1 != 0 {
            put(&mut self.apart[block], &colors);
            // Nobody else has drawn there. Another tile's colours must not be seen.
            if self.is_first {
                put(&mut self.colors[block], &[[0; LANES]; 4]);
            }
        } else {
            put(&mut self.colors[block], &colors);
        }
    }

    fn prepare_apart(&mut self) {
        if !self.has_apart {
            self.apart.fill([[0; LANES]; 4]);
            self.has_apart = true;
        }
    }

    fn blend_block(&mut self, scene: &Scene, block: usize) {
        let chain = self.chains[block];
        if !chain.is_ordered {
            return self.blend_unordered(scene, block);
        }
        let mut next = chain.first;
        while next != LAST {
            let (mask, following) = (
                self.pieces[next as usize].mask,
                self.pieces[next as usize].next,
            );
            self.blend_piece(scene, block, next, mask);
            next = following;
        }
    }

    /// Pieces that lie before and behind each other: each dot has an order of its own.
    #[inline(never)]
    fn blend_unordered(&mut self, scene: &Scene, block: usize) {
        let mut order = std::mem::take(&mut self.order);
        order.clear();
        let mut next = self.chains[block].first;
        while next != LAST {
            order.push(next);
            next = self.pieces[next as usize].next;
        }
        order.sort_unstable_by_key(|&number| self.pieces[number as usize].face);
        self.blend_by_dot(scene, block, &order);
        self.order = order;
    }

    /// Takes the farthest piece of every dot, again and again.
    fn blend_by_dot(&mut self, scene: &Scene, block: usize, pieces: &[u32]) {
        let mut left: Vec<u32> = pieces
            .iter()
            .map(|&number| self.pieces[number as usize].mask)
            .collect();
        while spend(&mut self.effort, pieces.len() as u32 * cost::LOOK) {
            let mut farthest: [Option<(usize, f32)>; LANES] = [None; LANES];
            for (i, (&number, mask)) in pieces.iter().zip(&left).enumerate() {
                let depth = &self.pieces[number as usize].depth;
                for lane in (0..LANES).filter(|lane| mask >> lane & 1 != 0) {
                    if farthest[lane].is_none_or(|(_, least)| depth[lane] < least) {
                        farthest[lane] = Some((i, depth[lane]));
                    }
                }
            }
            let mut done = 0_u32;
            for lane in 0..LANES {
                let Some((i, _)) = farthest[lane].filter(|_| done >> lane & 1 == 0) else {
                    continue;
                };
                let mask = (0..LANES)
                    .filter(|&lane| farthest[lane].is_some_and(|(other, _)| other == i))
                    .fold(0, |mask, lane| mask | 1 << lane);
                done |= mask;
                left[i] &= !mask;
                self.blend_piece(scene, block, pieces[i], mask);
            }
            if done == 0 {
                return;
            }
        }
    }
}

/// Goes through a list of a tile and calls `draw` for every triangle or quad, with its first
/// word, and `None` if no dot of the tile can see it.
#[inline(always)]
fn for_each_face(
    reader: &Reader<'_>,
    list: u32,
    effort: &mut u32,
    mut draw: impl FnMut(&mut u32, u32, Option<(Face, Outlines)>),
) {
    let vram = &reader.scene.vram;
    let mut at = list & 0x00FF_FFFC;
    while spend(effort, cost::ENTRY) {
        let entry = word(vram, at);
        at = at.wrapping_add(4);
        if entry >> 29 == 7 {
            if entry >> 28 & 1 != 0 {
                return;
            }
            at = entry & 0x00FF_FFFC;
            continue;
        }
        let start = reader.base.wrapping_add((entry & 0x1F_FFFF) * 4);
        let (is_shaded, skip) = (entry >> 24 & 1 != 0, entry >> 21 & 7);
        let (head, stride, inside) = reader.layout(start, is_shaded, skip);
        if entry >> 31 == 0 {
            // A strip of up to six triangles.
            let words = reader.words(start);
            for i in (0..6).filter(|i| entry >> (30 - i) & 1 != 0) {
                if !spend(effort, cost::TRIANGLE) {
                    return;
                }
                let corner = |k: u32| start + head + (i + k) * stride;
                let corners = if i % 2 == 0 {
                    [corner(0), corner(1), corner(2)]
                } else {
                    [corner(1), corner(0), corner(2)]
                };
                let face = reader.read(words, corners).map(|(mut face, outline)| {
                    face.inside = inside;
                    (face, [Some(outline), None])
                });
                draw(effort, words[0], face);
            }
            continue;
        }
        let is_quad = entry >> 29 == 5;
        let count = (entry >> 25 & 15) + 1;
        let size = head + if is_quad { 4 } else { 3 } * stride;
        for i in 0..count {
            if !spend(effort, cost::TRIANGLE) {
                return;
            }
            let start = start + i * size;
            let first = start + head;
            let corners = [first, first + stride, first + 2 * stride];
            let words = reader.words(start);
            let inside = reader.layout(start, is_shaded, skip).2;
            let face = if is_quad {
                reader.quad(words, corners, stride)
            } else {
                let face = reader.read(words, corners);
                face.map(|(face, outline)| (face, [Some(outline), None]))
            };
            let face = face.map(|(face, outlines)| (Face { inside, ..face }, outlines));
            draw(effort, words[0], face);
        }
    }
}
