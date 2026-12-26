//! The part of the graphics chip that takes polygons and sorts them into tiles of 32x32 dots.
//!
//! As on the console, everything it makes lies in video memory: the polygons, and for each
//! tile a list of those that touch it. So a program can look at them, and a state needs
//! nothing more.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::asic::normal;
use crate::fpu;
use crate::pvr::{reg, Registers};
use crate::renderer::Renderer;
use crate::vram::{Vram, VRAM};

/// Bits of an object list's entry.
const LINK: u32 = 0xE000_0000;
const END: u32 = 0xF000_0000;
const TRIANGLES: u32 = 0x8000_0000;
const QUADS: u32 = 0xA000_0000;
/// Volumes matter for this polygon.
const SHADOW: u32 = 1 << 24;

/// Where a polygon counts: inside of the clip's tiles only, or outside.
const INSIDE: u32 = 2;
const OUTSIDE: u32 = 3;

/// Kinds of lists: opaque, its volumes, translucent, its volumes, punch-through.
const LISTS: u32 = 5;
const NO_LIST: u32 = 7;
/// Blocks of 32 bytes that wait before they are worked on.
const MOST_WAITING: usize = 2048;

/// Input that has arrived but is not sorted yet. Nobody can tell from outside.
#[derive(Default)]
struct Queue {
    blocks: Vec<[u32; 8]>,
    /// What has to be known to find the end of a list.
    list: u32,
    has_long_corners: bool,
    is_second_half: bool,
}
state_fields!(Queue: list, has_long_corners, is_second_half);

/// How the corners of the current polygon arrive and go to memory.
#[derive(Default, Clone, Copy)]
struct Shape {
    /// The control word, and the three words that go in front of each strip.
    control: u32,
    words: [u32; 3],
    /// Words of a corner behind its position.
    extra: u32,
    /// Triangles that share an entry.
    strip: u32,
    base: [f32; 4],
    offset: [f32; 4],
    is_quad: bool,
    is_volume: bool,
    /// Colour and texture word for what is inside of volumes.
    inside_words: [u32; 2],
}

impl Shape {
    /// Whether there are second colours and places in the texture, for what is inside.
    fn has_two_volumes(&self) -> bool {
        self.control & 0x40 != 0 && !self.is_quad && !self.is_volume
    }
}

impl StateItem for Shape {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for word in [&mut self.control, &mut self.extra, &mut self.strip] {
            codec.item(word);
        }
        codec.item(&mut self.words);
        for color in self.base.iter_mut().chain(&mut self.offset) {
            let mut bits = color.to_bits();
            codec.item(&mut bits);
            *color = f32::from_bits(bits);
        }
        codec.item(&mut self.is_quad);
        codec.item(&mut self.is_volume);
        codec.item(&mut self.inside_words);
        self.extra = self.extra.min(4);
        self.strip = self.strip.clamp(1, 6);
    }
}

#[derive(Default, Clone, Copy)]
struct Corner {
    x: u32,
    y: u32,
    z: u32,
    extra: [u32; 4],
}
state_fields!(Corner: x, y, z, extra);

pub struct Tiles {
    queue: Queue,
    /// Lists that have ended since somebody asked, as bits of their interrupts.
    pub finished: u32,
    /// The list that is open.
    list: u32,
    shape: Shape,
    first_half: [u32; 8],
    has_first_half: bool,
    corners: [Corner; 8],
    /// Their second colours and places in the texture, if there are any.
    inside: [[u32; 4]; 8],
    count: u32,
    /// The strip goes on from an odd number of triangles.
    is_odd: bool,
    /// Tiles in which polygons count: left, top, right, bottom.
    clip: [u32; 4],
    /// The tiles that the triangles of the current volume span so far.
    volume: [i32; 4],
}
state_fields!(Tiles: queue, finished, list, shape, first_half, has_first_half, corners, inside,
    count, is_odd, clip, volume);

/// Spans nothing: left, top, right, bottom.
const NO_TILES: [i32; 4] = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];

fn unite(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn interrupt_of(list: u32) -> u32 {
    1 << if list == 4 {
        normal::LIST_PUNCH_THROUGH
    } else {
        normal::LIST_OPAQUE + list
    }
}

/// Whether the corners after a control word have 64 bytes.
fn has_long_corners(control: u32) -> bool {
    let has_texture = control & 8 != 0;
    let has_two_volumes = control & 0x40 != 0;
    let is_float = control >> 4 & 3 == 1;
    has_texture && (is_float || has_two_volumes)
}

fn is_volume_list(list: u32) -> bool {
    list == 1 || list == 3
}

impl Queue {
    /// Takes a block; gives the interrupt of a list that ends with it.
    #[inline(always)]
    fn push(&mut self, block: [u32; 8]) -> u32 {
        self.blocks.push(block);
        if self.is_second_half {
            self.is_second_half = false;
            return 0;
        }
        let control = block[0];
        match control >> 29 {
            7 => self.is_second_half = self.has_long_corners,
            0 => {
                let list = std::mem::replace(&mut self.list, NO_LIST);
                if list < LISTS {
                    return interrupt_of(list);
                }
            }
            4 | 5 => {
                if self.list == NO_LIST {
                    self.list = control >> 24 & 7;
                }
                let is_volume = is_volume_list(self.list);
                self.has_long_corners =
                    control >> 29 == 5 || is_volume || has_long_corners(control);
                self.is_second_half = !is_volume && has_long_head(control);
            }
            _ => {}
        }
        0
    }
}

/// Whether a polygon's own data has 64 bytes: two colours for all of its corners.
fn has_long_head(control: u32) -> bool {
    let has_colors = control >> 29 == 4 && control >> 4 & 3 == 2;
    let has_offset = control & 0xC == 0xC;
    let has_two_volumes = control & 0x40 != 0;
    has_colors && (has_offset || has_two_volumes)
}

/// A colour of four numbers from 0 to 1 (alpha first) in 32 bits.
fn pack(color: [f32; 4]) -> u32 {
    color.iter().fold(0, |packed, &part| {
        // Not a number becomes 0.
        packed << 8 | (part.clamp(0.0, 1.0) * 255.0) as u32
    })
}

fn floats(words: &[u32]) -> [f32; 4] {
    std::array::from_fn(|i| f32::from_bits(words[i]))
}

/// A colour with its brightness. The chip limits both before it multiplies them, and programs
/// do give colours that are brighter than white.
fn lit(color: [f32; 4], light: u32) -> u32 {
    let limit = |part: f32| if part > 0.0 { part.min(1.0) } else { 0.0 };
    let light = limit(f32::from_bits(light));
    let [alpha, red, green, blue] = color.map(limit);
    pack([alpha, red * light, green * light, blue * light])
}

/// The upper halves of two numbers.
fn halves(u: u32, v: u32) -> u32 {
    u & 0xFFFF_0000 | v >> 16
}

impl Tiles {
    pub fn new() -> Self {
        Self {
            queue: Queue {
                list: NO_LIST,
                ..Queue::default()
            },
            finished: 0,
            list: NO_LIST,
            shape: Shape::default(),
            first_half: [0; 8],
            has_first_half: false,
            corners: [Corner::default(); 8],
            inside: [[0; 4]; 8],
            count: 0,
            is_odd: false,
            clip: [0, 0, 63, 15],
            volume: NO_TILES,
        }
    }

    #[inline(always)]
    pub fn push(&mut self, block: [u32; 8]) {
        self.finished |= self.queue.push(block);
    }

    pub fn is_full(&self) -> bool {
        self.queue.blocks.len() >= MOST_WAITING
    }

    /// Repairs what a damaged state may have put here.
    pub fn after_loading(&mut self) {
        self.queue.blocks.clear();
        // More corners never wait: then a piece is complete.
        self.count = self.count.min(self.shape.strip + 1);
        self.list &= 7;
    }

    pub fn is_idle(&self) -> bool {
        self.queue.blocks.is_empty()
    }

    /// The parts of video memory that work on what waits, or a new start, may write to, apart
    /// from more blocks for lists: start and size as the processor sees them.
    pub fn areas(&self, registers: &Registers) -> [(u32, u32); 3] {
        // A block becomes a triangle with three corners of seven words, at most. Only the first
        // one may end a whole strip whose other corners came earlier: eight of them, with two
        // sets of colours.
        const MOST_DATA: u32 = 4 * (3 + 3 * 7);
        const FIRST_DATA: u32 = 4 * (5 + 8 * 11);
        let get = |register| registers.get(register) & 0x00FF_FFFC;
        let data = self.queue.blocks.len() as u32 * MOST_DATA + FIRST_DATA;
        let first = list_base(registers, 0);
        // The open list has its places from when it began.
        let pointers = (0..tile_count(registers)).map(|i| get(reg::TILE_POINTERS + i * 4));
        let (low, high) =
            pointers.fold((u32::MAX, 0), |(low, high), at| (low.min(at), high.max(at)));
        [
            (get(reg::DATA_NEXT), data),
            (first, list_base(registers, LISTS) - first),
            (low, high - low + 32 * 4),
        ]
        .map(|(start, size)| (as_seen(start), size))
    }

    /// Throws everything away and begins anew.
    pub fn start(&mut self, registers: &mut Registers, vram: &mut Vram) {
        registers.set(reg::LISTS_NEXT, registers.get(reg::LISTS_FIRST));
        registers.set(reg::DATA_NEXT, registers.get(reg::DATA_BASE));
        self.go_on(registers, vram);
    }

    /// Begins new lists behind the old ones.
    pub fn go_on(&mut self, registers: &mut Registers, vram: &mut Vram) {
        *self = Self::new();
        // All lists are empty until something comes.
        for list in 0..LISTS {
            let size = block_size(registers, list);
            if size > 0 {
                let base = list_base(registers, list);
                for tile in 0..tile_count(registers) {
                    vram.write32(base + tile * size * 4, END);
                }
            }
        }
    }

    pub fn work(&mut self, registers: &mut Registers, vram: &mut Vram, renderer: &mut Renderer) {
        if self.queue.blocks.is_empty() {
            return;
        }
        let mut blocks = std::mem::take(&mut self.queue.blocks);
        // Programs often give lists all memory up to their next picture. Only when more of it
        // is really used does it matter whether a picture is on its way there.
        let mut checked = None;
        for block in &blocks {
            let next = registers.get(reg::LISTS_NEXT);
            if checked != Some(next) {
                checked = Some(next);
                // The next triangle makes a new block in each tile, at most.
                let most = tile_count(registers) * MOST_WORDS * 4;
                let start = as_seen(next.wrapping_sub(most));
                renderer.make_way(start, 2 * most, vram);
            }
            self.take(block, registers, vram);
        }
        blocks.clear();
        self.queue.blocks = blocks;
    }

    #[inline(always)]
    fn take(&mut self, block: &[u32; 8], registers: &mut Registers, vram: &mut Vram) {
        if self.has_first_half {
            self.has_first_half = false;
            let first = self.first_half;
            if first[0] >> 29 == 7 {
                self.take_corner(&first, block, registers, vram);
            } else {
                self.shape.base = floats(&block[..4]);
                self.shape.offset = floats(&block[4..]);
            }
            return;
        }
        match block[0] >> 29 {
            7 => {
                let control = self.shape.control;
                if self.shape.is_quad || self.shape.is_volume || has_long_corners(control) {
                    self.first_half = *block;
                    self.has_first_half = true;
                } else {
                    self.take_corner(block, &[0; 8], registers, vram);
                }
            }
            0 => {
                self.close(registers, vram);
            }
            1 => self.clip = std::array::from_fn(|i| block[i + 4] & 63),
            4 | 5 => self.take_head(block, registers),
            _ => {}
        }
    }

    fn close(&mut self, registers: &mut Registers, vram: &mut Vram) {
        if self.list < LISTS && block_size(registers, self.list) > 0 {
            for tile in 0..tile_count(registers) {
                let pointer = registers.get(reg::TILE_POINTERS + tile * 4);
                vram.write32(pointer & 0x00FF_FFFC, END);
            }
        }
        self.list = NO_LIST;
        self.count = 0;
    }

    fn take_head(&mut self, block: &[u32; 8], registers: &mut Registers) {
        let control = block[0];
        if self.list == NO_LIST {
            self.list = control >> 24 & 7;
            if self.list < LISTS {
                let (size, base) = (
                    block_size(registers, self.list),
                    list_base(registers, self.list),
                );
                for tile in 0..tile_count(registers) {
                    let pointer = base + tile * size * 4;
                    registers.set(reg::TILE_POINTERS + tile * 4, pointer & 0x00FF_FFFC);
                }
            }
        }
        self.count = 0;
        self.is_odd = false;
        let is_quad = control >> 29 == 5;
        let is_volume = is_volume_list(self.list);
        let has_texture = control & 8 != 0;
        let has_offset = control & 4 != 0 && has_texture;
        let has_short_uv = control & 1 != 0 && has_texture;
        let mut extra = 1 + u32::from(has_offset);
        if has_texture {
            extra += if has_short_uv { 1 } else { 2 };
        }
        // These come from the control word, whatever the other says.
        let mut first = block[1] & 0xFC3F_FFFF | (control & 15) << 22;
        if is_quad {
            first |= 1 << 22;
            first &= !(1 << 23);
            extra = 1 + u32::from(has_offset) + u32::from(has_texture);
        }
        let shape = &mut self.shape;
        let strip = if control >> 23 & 1 != 0 {
            [1, 2, 4, 6][control as usize >> 18 & 3]
        } else {
            shape.strip.max(1)
        };
        let is_long = !is_volume && has_long_head(control);
        *shape = Shape {
            control,
            words: [first, block[2], block[3]],
            extra: if is_volume { 0 } else { extra },
            strip,
            is_quad,
            is_volume,
            inside_words: [block[4], block[5]],
            ..*shape
        };
        if is_long {
            self.first_half = *block;
            self.has_first_half = true;
        } else if is_quad || control >> 4 & 3 == 2 {
            shape.base = floats(&block[4..]);
        }
    }

    #[inline(always)]
    fn take_corner(
        &mut self,
        first: &[u32; 8],
        second: &[u32; 8],
        registers: &mut Registers,
        vram: &mut Vram,
    ) {
        let shape = &self.shape;
        if shape.is_volume {
            return self.take_volume(first, second, registers, vram);
        }
        if shape.is_quad {
            return self.take_quad(first, second, registers, vram);
        }
        let control = shape.control;
        let has_texture = control & 8 != 0;
        let has_offset = control & 4 != 0;
        let has_short_uv = control & 1 != 0;
        if shape.has_two_volumes() {
            return self.take_double_corner(first, second, registers, vram);
        }
        let (base, offset) = match control >> 4 & 3 {
            0 => (first[6], first[7]),
            1 if has_texture => (pack(floats(&second[..4])), pack(floats(&second[4..]))),
            1 => (pack(floats(&first[4..])), 0),
            _ => (lit(shape.base, first[6]), lit(shape.offset, first[7])),
        };
        let mut corner = Corner {
            x: first[1],
            y: first[2],
            z: first[3],
            extra: [base, 0, 0, 0],
        };
        if has_texture {
            corner.extra = match (has_short_uv, has_offset) {
                (false, _) => [first[4], first[5], base, offset],
                (true, _) => [first[4], base, offset, 0],
            };
        }
        self.corners[self.count as usize & 7] = corner;
        self.count_corner(first[0] >> 28 & 1 != 0, registers, vram);
    }

    /// A corner with colours and places in the texture for outside and inside of volumes.
    #[inline(never)]
    fn take_double_corner(
        &mut self,
        first: &[u32; 8],
        second: &[u32; 8],
        registers: &mut Registers,
        vram: &mut Vram,
    ) {
        let shape = &self.shape;
        let control = shape.control;
        // The polygon's own two colours are for outside and inside here.
        let color = |own: [f32; 4], word: u32| match control >> 4 & 3 {
            2 | 3 => lit(own, word),
            _ => word,
        };
        let extra = |own: [f32; 4], words: [u32; 4]| {
            let [u, v, base, offset] = words;
            let (base, offset) = (color(own, base), color(own, offset));
            if control & 1 != 0 {
                [u, base, offset, 0]
            } else {
                [u, v, base, offset]
            }
        };
        let [outside, inside] = if control & 8 != 0 {
            [
                extra(shape.base, [first[4], first[5], first[6], first[7]]),
                extra(shape.offset, [second[0], second[1], second[2], second[3]]),
            ]
        } else {
            [
                [color(shape.base, first[4]), 0, 0, 0],
                [color(shape.offset, first[5]), 0, 0, 0],
            ]
        };
        let place = self.count as usize & 7;
        self.corners[place] = Corner {
            x: first[1],
            y: first[2],
            z: first[3],
            extra: outside,
        };
        self.inside[place] = inside;
        self.count_corner(first[0] >> 28 & 1 != 0, registers, vram);
    }

    /// One more corner is there. Writes the triangles once enough are.
    #[inline(always)]
    fn count_corner(&mut self, ends: bool, registers: &mut Registers, vram: &mut Vram) {
        self.count += 1;
        if self.count == self.shape.strip + 2 || ends {
            self.finish_piece(registers, vram);
            if ends {
                self.count = 0;
                self.is_odd = false;
            } else {
                // The strip goes on with the last two corners.
                let last = self.count as usize;
                self.corners[0] = self.corners[last - 2];
                self.corners[1] = self.corners[last - 1];
                if self.shape.has_two_volumes() {
                    self.inside[0] = self.inside[last - 2];
                    self.inside[1] = self.inside[last - 1];
                }
                self.is_odd ^= self.shape.strip % 2 == 1;
                self.count = 2;
            }
        }
    }

    /// Writes the triangles that are there, and puts them into lists.
    #[inline(always)]
    fn finish_piece(&mut self, registers: &mut Registers, vram: &mut Vram) {
        let count = self.count as usize;
        if count < 3 {
            return;
        }
        let mut corners = self.corners;
        if self.is_odd {
            // Only with one triangle per piece: this keeps its front in front.
            corners.swap(0, 1);
        }
        let corners = &corners[..count];
        let mut boxes = [[0; 4]; 6];
        let mut all = NO_TILES;
        for (rect, three) in boxes.iter_mut().zip(corners.windows(3)) {
            *rect = box_of(three);
            all = unite(all, *rect);
        }
        let Some([left, top, right, bottom]) = self.limit(all, registers) else {
            return;
        };
        // The strip goes on with these corners, so they have to go back.
        if self.is_odd {
            self.inside.swap(0, 1);
        }
        let data = self.write_piece(corners, registers, vram);
        if self.is_odd {
            self.inside.swap(0, 1);
        }
        let entry = self.shadow_bit() | self.shape.extra << 21 | data;
        if left == right && top == bottom {
            let mask = ((1 << (count - 2)) - 1) << (6 - (count - 2));
            self.enter(left as u32, top as u32, entry | mask << 25, registers, vram);
            return;
        }
        for y in top..=bottom {
            for x in left..=right {
                let mut mask = 0;
                for (i, rect) in boxes[..count - 2].iter().enumerate() {
                    let touches = rect[0] <= x && x <= rect[2] && rect[1] <= y && y <= rect[3];
                    mask |= u32::from(touches) << (30 - i);
                }
                if mask != 0 {
                    self.enter(x as u32, y as u32, entry | mask, registers, vram);
                }
            }
        }
    }

    /// The tiles of a box that count. `None` if there are none.
    fn limit(&self, rect: [i32; 4], registers: &Registers) -> Option<[i32; 4]> {
        let clip = registers.get(reg::TILE_CLIP);
        let mut limits = [0, 0, (clip & 63) as i32, (clip >> 16 & 15) as i32];
        // The chip looks at these bits of every head, whether bit 23 is set or not: number 27
        // in the manual's table 9-4.
        if self.shape.control >> 16 & 3 == INSIDE {
            let clip = self.clip.map(|tile| tile as i32);
            limits = [
                limits[0].max(clip[0]),
                limits[1].max(clip[1]),
                limits[2].min(clip[2]),
                limits[3].min(clip[3]),
            ];
        }
        let rect = [
            rect[0].max(limits[0]),
            rect[1].max(limits[1]),
            rect[2].min(limits[2]),
            rect[3].min(limits[3]),
        ];
        let [first, last] = [[rect[0], rect[1]], [rect[2], rect[3]]];
        let is_away = self.is_cut_out(first) && self.is_cut_out(last);
        (first[0] <= last[0] && first[1] <= last[1] && !is_away).then_some(rect)
    }

    /// Whether polygons only count around the tiles of the clip, and this is one of those.
    #[inline(always)]
    fn is_cut_out(&self, tile: [i32; 2]) -> bool {
        let [x, y] = tile.map(|tile| tile as u32);
        let [left, top, right, bottom] = self.clip;
        self.shape.control >> 16 & 3 == OUTSIDE
            && (left..=right).contains(&x)
            && (top..=bottom).contains(&y)
    }

    fn shadow_bit(&self) -> u32 {
        (self.shape.control >> 7 & 1) * SHADOW
    }

    /// Writes a head and corners. Gives the number for the lists.
    fn write_piece(&self, corners: &[Corner], registers: &mut Registers, vram: &mut Vram) -> u32 {
        let start = registers.get(reg::DATA_NEXT) & 0x00FF_FFFC;
        let mut at = start;
        let mut put = |word: u32| {
            vram.write32(at, word);
            at += 4;
        };
        self.shape.words.into_iter().for_each(&mut put);
        let is_double = self.shape.has_two_volumes();
        if is_double {
            self.shape.inside_words.into_iter().for_each(&mut put);
        }
        for (corner, inside) in corners.iter().zip(&self.inside) {
            [corner.x, corner.y, corner.z]
                .into_iter()
                .for_each(&mut put);
            corner.extra[..self.shape.extra as usize]
                .iter()
                .copied()
                .for_each(&mut put);
            if is_double {
                inside[..self.shape.extra as usize]
                    .iter()
                    .copied()
                    .for_each(&mut put);
            }
        }
        // Behind the limit everything lands on the same spot.
        let limit = registers.get(reg::DATA_LIMIT) & 0x00FF_FFFC;
        if at <= limit || limit == 0 {
            registers.set(reg::DATA_NEXT, at);
        }
        let base = registers.get(reg::DATA_BASE) & 0x00F0_0000;
        start.wrapping_sub(base) >> 2 & 0x1F_FFFF
    }

    /// Adds an entry to the list of a tile.
    #[inline(always)]
    fn enter(&self, x: u32, y: u32, entry: u32, registers: &mut Registers, vram: &mut Vram) {
        if self.list >= LISTS || self.is_cut_out([x as i32, y as i32]) {
            return;
        }
        let size = block_size(registers, self.list);
        if size == 0 {
            return;
        }
        let wide = (registers.get(reg::TILE_CLIP) & 63) + 1;
        let place = reg::TILE_POINTERS + (y * wide + x) * 4;
        let pointer = registers.get(place);
        // Entries used so far in this block, and where the next one goes.
        let (mut used, mut at) = (pointer >> 24, pointer & 0x00FF_FFFC);
        if used == size - 1 {
            let next = registers.get(reg::LISTS_NEXT) & 0x00FF_FFFC;
            let grows_down = registers.get(reg::LISTS_CONTROL) >> 20 & 1 != 0;
            let limit = registers.get(reg::LISTS_LIMIT) & 0x00FF_FFFC;
            let (block, rest) = if grows_down {
                let block = next.wrapping_sub(size * 4) & 0x00FF_FFFC;
                (block, block)
            } else {
                (next, next + size * 4)
            };
            let is_full = if grows_down {
                block < limit
            } else {
                rest > limit
            };
            if is_full && limit != 0 {
                return;
            }
            registers.set(reg::LISTS_NEXT, rest);
            vram.write32(at, LINK | block);
            (used, at) = (0, block);
        }
        vram.write32(at, entry);
        registers.set(place, (used + 1) << 24 | (at + 4) & 0x00FF_FFFC);
    }

    /// Four corners, of which the last has only a place on the screen.
    fn take_quad(
        &mut self,
        first: &[u32; 8],
        second: &[u32; 8],
        registers: &mut Registers,
        vram: &mut Vram,
    ) {
        let f = f32::from_bits;
        let [ax, ay, az, bx, by, bz, cx] = std::array::from_fn(|i| f(first[i + 1]));
        let [cy, cz, dx, dy] = std::array::from_fn(|i| f(second[i]));
        let uv = [second[5], second[6], second[7]];
        // D lies in the plane of the others.
        let (ux, uy, vx, vy) = (ax - bx, ay - by, cx - bx, cy - by);
        let area = ux * vy - uy * vx;
        let plane = |a: f32, b: f32, c: f32| {
            let (px, py) = (dx - bx, dy - by);
            let along = (px * vy - py * vx) / area;
            let across = (ux * py - uy * px) / area;
            let value = b + (a - b) * along + (c - b) * across;
            // Computers do not agree on the bits of what is no number.
            if value.is_nan() {
                fpu::NAN
            } else {
                value.to_bits()
            }
        };
        let [u, v] = [16, 0].map(|at| uv.map(|uv| f(uv >> at << 16)));
        let last_uv = halves(plane(u[0], u[1], u[2]), plane(v[0], v[1], v[2]));
        let [base, offset] = [self.shape.base[0], self.shape.base[1]].map(f32::to_bits);
        let has_texture = self.shape.control & 8 != 0;
        let corner = |x: u32, y: u32, z: u32, uv: u32| Corner {
            x,
            y,
            z,
            extra: if has_texture {
                [uv, base, offset, 0]
            } else {
                [base, 0, 0, 0]
            },
        };
        let corners = [
            corner(first[1], first[2], first[3], uv[0]),
            corner(first[4], first[5], first[6], uv[1]),
            corner(first[7], second[0], second[1], uv[2]),
            corner(second[2], second[3], plane(az, bz, cz), last_uv),
        ];
        let Some([left, top, right, bottom]) = self.limit(box_of(&corners), registers) else {
            return;
        };
        let data = self.write_piece(&corners, registers, vram);
        let entry = QUADS | self.shadow_bit() | self.shape.extra << 21 | data;
        for y in top..=bottom {
            for x in left..=right {
                self.enter(x as u32, y as u32, entry, registers, vram);
            }
        }
    }

    fn take_volume(
        &mut self,
        first: &[u32; 8],
        second: &[u32; 8],
        registers: &mut Registers,
        vram: &mut Vram,
    ) {
        let corner = |x: u32, y: u32, z: u32| Corner {
            x,
            y,
            z,
            extra: [0; 4],
        };
        let corners = [
            corner(first[1], first[2], first[3]),
            corner(first[4], first[5], first[6]),
            corner(first[7], second[0], second[1]),
        ];
        let mut tiles = box_of(&corners);
        self.volume = unite(self.volume, tiles);
        // The last triangle of a volume tells every tile of it that the volume is complete.
        if self.shape.control & 0x40 != 0 {
            tiles = std::mem::replace(&mut self.volume, NO_TILES);
        }
        let Some([left, top, right, bottom]) = self.limit(tiles, registers) else {
            return;
        };
        let data = self.write_piece(&corners, registers, vram);
        for y in top..=bottom {
            for x in left..=right {
                self.enter(x as u32, y as u32, TRIANGLES | data, registers, vram);
            }
        }
    }
}

/// The tiles that corners span: left, top, right, bottom.
#[inline(always)]
fn box_of(corners: &[Corner]) -> [i32; 4] {
    let (mut left, mut top) = (f32::MAX, f32::MAX);
    let (mut right, mut bottom) = (f32::MIN, f32::MIN);
    for corner in corners {
        let (x, y) = (f32::from_bits(corner.x), f32::from_bits(corner.y));
        left = if x < left { x } else { left };
        right = if x > right { x } else { right };
        top = if y < top { y } else { top };
        bottom = if y > bottom { y } else { bottom };
    }
    [left, top, right, bottom].map(|edge| (edge as i32) >> 5)
}

/// Lists are in the 32-bit view.
fn as_seen(place: u32) -> u32 {
    place & (VRAM as u32 - 4) | 1 << 24
}

/// Words in the largest blocks of a list.
const MOST_WORDS: u32 = 32;

/// Words per block of a list, or 0 without the list.
fn block_size(registers: &Registers, list: u32) -> u32 {
    [0, 8, 16, 32][registers.get(reg::LISTS_CONTROL) as usize >> (4 * list) & 3]
}

fn tile_count(registers: &Registers) -> u32 {
    let clip = registers.get(reg::TILE_CLIP);
    (((clip & 63) + 1) * ((clip >> 16 & 15) + 1)).min(600)
}

/// Where the first blocks of a list are, one per tile.
fn list_base(registers: &Registers, list: u32) -> u32 {
    let before: u32 = (0..list).map(|list| block_size(registers, list)).sum();
    (registers.get(reg::LISTS_BASE) & 0x00FF_FFE0) + before * 4 * tile_count(registers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_dims_a_colour_that_is_too_bright() {
        let half = 0.5_f32.to_bits();
        assert_eq!(lit([1.0, 2.0, 1.0, 0.5], half), 0xFF7F_7F3F);
        assert_eq!(
            lit([1.0, 2.0, -1.0, f32::NAN], 3.0_f32.to_bits()),
            0xFFFF_0000
        );
        assert_eq!(lit([0.5; 4], f32::NAN.to_bits()), 0x7F00_0000);
    }

    /// The processor waits for what is not yet worked on only where that may write to. The most
    /// that one block can make is a strip of six triangles with textures inside and outside.
    #[test]
    fn what_waits_writes_only_where_it_says() {
        for strip in 0..4 {
            let mut registers = Registers([0; crate::pvr::REGISTERS]);
            registers.set(reg::TILE_CLIP, 14 << 16 | 19);
            registers.set(reg::DATA_NEXT, 0x1000);
            let mut vram = Vram::new();
            let mut renderer = Renderer::new();
            let mut tiles = Tiles::new();
            // Two volumes, a texture, and colours of their own for all corners.
            tiles.push([0x8080_004C | strip << 18, 0, 0, 0, 0, 0, 0, 0]);
            let blocks = (0..24).flat_map(|i| {
                let last = u32::from(i == 23) << 28;
                [[7 << 29 | last, 0, 0, 0, 1, 1, 1, 1], [1; 8]]
            });
            for block in blocks {
                tiles.push(block);
                let [(start, size), ..] = tiles.areas(&registers);
                let start = start & 0x00FF_FFFF;
                assert_eq!(start, registers.get(reg::DATA_NEXT));
                tiles.work(&mut registers, &mut vram, &mut renderer);
                let end = registers.get(reg::DATA_NEXT);
                assert!(end <= start + size, "{strip}: {} of {size}", end - start);
            }
            assert!(registers.get(reg::DATA_NEXT) > 0x1000 + 8 * 11 * 4);
        }
    }

    /// A damaged state may say that more corners wait than a strip can have.
    #[test]
    fn any_number_of_corners_may_wait() {
        let mut registers = Registers([0; crate::pvr::REGISTERS]);
        registers.set(reg::TILE_CLIP, 14 << 16 | 19);
        let mut vram = Vram::new();
        for (strip, count) in (0..8).flat_map(|strip| (0..20).map(move |count| (strip, count))) {
            for count in [count, u32::MAX - count] {
                let mut tiles = Tiles::new();
                (tiles.shape.strip, tiles.count) = (strip, count);
                let mut size = StateCodec::measure(0, 1);
                tiles.sync(&mut size);
                let mut bytes = vec![0; size.position()];
                tiles.sync(&mut StateCodec::save(&mut bytes, 0, 1));
                tiles.sync(&mut StateCodec::load(&bytes, 0, 1));
                tiles.after_loading();
                for i in 0..10 {
                    tiles.take_corner(
                        &[7 << 29 | u32::from(i == 9) << 28, 0, 0, 0, 0, 0, 0, 0],
                        &[0; 8],
                        &mut registers,
                        &mut vram,
                    );
                }
            }
        }
    }
}
