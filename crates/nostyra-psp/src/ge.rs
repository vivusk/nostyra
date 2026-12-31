//! The graphics engine as the machine sees it: goes through lists of commands and gives the
//! drawings to the renderer.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use nostyra_core_kit::StateCodec;

use crate::curves::Surface;
use crate::ge_state::{cmd, float, State};
use crate::geometry::{join, project, skin, Draw, Setup, BAND, BANDS};
use crate::memory::{in_ram, plain, Memory, RAM};
use crate::quick_hash::Quick;
use crate::renderer::{read_texture, Renderer};
use crate::style::{clip, Style};
use crate::target::{pages, Target};
use crate::texture::{colors, format, Key, Level, Texture, MOST_LEVELS, PALETTE};
use crate::vertex::{Layout, Vertex};
use crate::vram::{in_vram, pages_around, pages_of, place_of, Changes, Pages, PAGES, VRAM};

/// Ticks of the clock (`clock.rs`) that commands and vertices take. Dots take none, as in
/// PPSSPP, where 2000 sprites are done after the same time whether they have one dot or fill
/// the picture. The engine fills up to 664 million dots a second, says its maker, so half a
/// million of them in a picture are three quarters of a millisecond. To count them here, the
/// program would have to wait for the threads that find out where the faces are.
const COMMAND: u64 = 8;
const VERTEX: u64 = 64;
/// Lists that jump in circles have to end somewhere: after this many ticks, which is far more
/// than the time of a picture.
const MOST_TIME: u64 = crate::clock::SECOND / 2;
/// Texels that take a tick. A guess: neither a document nor a measurement says how long the
/// real engine takes, but textures that cost nothing would let a list hold up the program.
const TEXELS: usize = 16;
/// Vertices, or indices, after which a pass ends, so that it does not need more and more
/// memory.
const MOST_VERTICES: usize = 100_000;
/// The same for texels, which are four bytes each.
const MOST_TEXELS: usize = 16 << 20;
/// Texels of the textures that are kept.
const MOST_KEPT: usize = 32 << 20;
/// Pictures after which a texture is forgotten that nobody uses.
const PATIENCE: u32 = 30;

/// A list of commands on its way.
#[derive(Clone, Copy, Default, Debug)]
pub struct List {
    pub at: u32,
    /// Where the program still writes, or 0.
    pub stall: u32,
    pub offset: u32,
    pub stack: [[u32; 2]; 32],
    pub depth: u32,
}

/// Why the engine stops.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    Stall,
    /// The program gets a message, by its kind and number.
    Signal(u32, u32),
    /// With the number of the message.
    Finish(u32),
    End,
    /// There are no commands there.
    Lost,
}

/// What the renderer has to keep until it is drawn. It is counted by what a list says, never by
/// what is known already: that depends on who has looked at the picture, and on states.
#[derive(Clone, Copy, Default)]
struct Load {
    vertices: usize,
    texels: usize,
}

impl Load {
    fn is_much(self) -> bool {
        self.vertices > MOST_VERTICES || self.texels > MOST_TEXELS
    }

    fn add(&mut self, vertices: usize, texels: usize) {
        self.vertices += vertices;
        self.texels += texels;
    }
}

struct Cached {
    texture: Arc<Texture>,
    /// On the clocks for changes, when it was right for the last time.
    ram_time: u32,
    vram_time: u32,
    used: u32,
}

pub struct Ge {
    pub state: State,
    palette: Box<[u8; PALETTE]>,
    /// The colours of the palette for the last texture, and a number for them.
    colors: Vec<u32>,
    colors_hash: u64,
    colors_of: Option<(u32, u32)>,
    is_hidden: bool,
    vertices: u32,
    indices: u32,
    setup: Option<Arc<Setup>>,
    /// Registers have changed, or the memory that they name may have.
    is_dirty: bool,
    /// Only the pass is over. That depends on who has looked at the picture, so no time may
    /// depend on it.
    is_over: bool,
    pages: Pages,
    changes: Changes,
    /// The last pass that draws on a page, and the last one that needs it.
    drawn: Vec<u64>,
    needed: Vec<u64>,
    target: Option<(Target, [i32; 4], bool)>,
    pub renderer: Renderer,
    textures: HashMap<Key, Cached, Quick>,
    /// Texels of all that are kept.
    kept: usize,
    /// The last texture since the list went on.
    last_key: Option<Key>,
    /// What came since a pass has ended for having too much: in all lists, and since this one
    /// went on. The first one counts only between lists.
    load: Load,
    list_load: Load,
    pub picture: u32,
}

fn hash(words: &[u32]) -> u64 {
    words.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &word| {
        (hash ^ u64::from(word)).wrapping_mul(0x0000_0100_0000_01B3_u64 | 1 << 47) ^ hash >> 31
    })
}

impl Ge {
    pub fn new() -> Self {
        let pages = Pages::new();
        Self {
            state: State::new(),
            palette: Box::new([0; PALETTE]),
            colors: Vec::new(),
            colors_hash: 0,
            colors_of: None,
            is_hidden: false,
            vertices: 0,
            indices: 0,
            setup: None,
            is_dirty: true,
            is_over: false,
            renderer: Renderer::new(pages.clone()),
            pages,
            changes: Changes::new(),
            drawn: vec![0; PAGES],
            needed: vec![0; PAGES],
            target: None,
            textures: HashMap::default(),
            kept: 0,
            last_key: None,
            load: Load::default(),
            list_load: Load::default(),
            picture: 0,
        }
    }

    /// Where the next vertices and indices are.
    pub fn cursors(&self) -> [u32; 2] {
        [self.vertices, self.indices]
    }

    /// To be called when registers were changed from outside, too.
    pub fn set_cursors(&mut self, cursors: [u32; 2]) {
        [self.vertices, self.indices] = cursors;
        self.is_dirty = true;
    }

    fn wait_for(&mut self, pages: Range<usize>, writes: bool) {
        let numbers = if writes { &self.needed } else { &self.drawn };
        let last = numbers[pages].iter().copied().max().unwrap_or(0);
        if self.renderer.is_pending(last) {
            self.renderer.wait(last);
            self.close();
        }
    }

    /// The pass that was open may be over.
    fn close(&mut self) {
        if self.renderer.open().is_none() {
            self.target = None;
            self.is_over = true;
        }
    }

    pub fn load(&mut self, place: usize, size: u32) -> u32 {
        let page = place / crate::vram::PAGE;
        if self.renderer.is_pending(self.drawn[page]) {
            self.wait_for(page..page + 1, false);
        }
        self.pages.load(place, size)
    }

    pub fn store(&mut self, place: usize, size: u32, value: u32) {
        let page = place / crate::vram::PAGE;
        if self.renderer.is_pending(self.needed[page]) {
            self.wait_for(page..page + 1, true);
        }
        self.changes.touch(page..page + 1);
        self.pages.store(place, size, value);
    }

    pub fn read(&mut self, place: usize, into: &mut [u8]) {
        self.wait_for(pages_of(place, into.len()), false);
        self.pages.read(place, into);
    }

    pub fn write(&mut self, place: usize, data: &[u8]) {
        let pages = pages_of(place, data.len());
        self.wait_for(pages.clone(), true);
        self.changes.touch(pages);
        self.pages.write(place, data);
    }

    /// The list has ended: other threads can draw all of it while the program goes on.
    pub fn end_pass(&mut self) {
        self.renderer.end();
        self.close();
    }

    /// Everything is drawn.
    pub fn finish(&mut self) {
        self.renderer.finish();
        self.close();
    }

    /// Rows of a picture, for the screen.
    pub fn show(&mut self, target: &Target, wide: usize, rows: usize, into: &mut [u32]) {
        for pages in pages(&target.color_bytes(0..rows, wide)) {
            self.wait_for(pages, false);
        }
        for (row, line) in into.chunks_exact_mut(wide).enumerate().take(rows) {
            target.load_row(&self.pages, row, line);
        }
    }

    /// Time goes on for the textures, whether anybody looks at pictures or not.
    pub fn next_picture(&mut self) {
        self.picture = self.picture.wrapping_add(1);
        if self.picture.is_multiple_of(PATIENCE) {
            let now = self.picture;
            self.textures
                .retain(|_, texture| now.wrapping_sub(texture.used) < PATIENCE);
            self.kept = self.textures.keys().map(Key::texels).sum();
        }
    }

    /// Everything as it is when the console is turned on.
    pub fn reset(&mut self) {
        self.finish();
        for page in 0..PAGES {
            self.pages.page(page).fill(0);
        }
        self.palette.fill(0);
        self.is_hidden = false;
        (self.vertices, self.indices) = (0, 0);
        self.state = State::new();
        self.forget();
    }

    /// What a save state has of it. Nothing may be on its way.
    pub fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for page in 0..PAGES {
            for word in self.pages.page(page).iter_mut() {
                codec.item(word);
            }
        }
        codec.bytes(&mut self.palette[..]);
        codec.field("is hidden", &mut self.is_hidden);
        codec.field("vertices", &mut self.vertices);
        codec.field("indices", &mut self.indices);
        self.state.sync(codec);
    }

    /// Memory has changed as a whole.
    pub fn forget(&mut self) {
        self.finish();
        self.changes.forget_everything();
        self.textures.clear();
        self.kept = 0;
        self.colors_of = None;
        self.is_dirty = true;
    }

    /// Copies a block from anywhere.
    fn copy(&mut self, memory: &Memory<'_>, address: u32, into: &mut [u8]) {
        if let Some(place) = in_ram(address, into.len()) {
            into.copy_from_slice(&memory.ram[place..place + into.len()]);
        } else if let Some(place) = in_vram(address, into.len()) {
            self.read(place, into);
        }
    }

    /// A command. Lists can be in video memory, too.
    fn opcode(&mut self, memory: &Memory<'_>, address: u32) -> Option<u32> {
        if let Some(place) = in_ram(address, 4) {
            return Some(memory.opcode(place / 4));
        }
        in_vram(address, 4).map(|place| self.load(place, 4))
    }

    fn set_number(&mut self, command: usize, value: u32) {
        self.state.regs[command] = value;
    }

    /// Puts a number into a matrix. Its place goes on by itself.
    fn matrix(&mut self, number: usize, limit: u32, value: u32) {
        let at = self.state.regs[number];
        self.state.regs[number] = (at + 1) & 0xFF_FFFF;
        if at >= limit {
            return;
        }
        let state = &mut self.state;
        let at = at as usize;
        let place = match number {
            cmd::BONE_NUMBER => &mut state.bones[at / 12][at % 12],
            cmd::WORLD_NUMBER => &mut state.world[at],
            cmd::VIEW_NUMBER => &mut state.view[at],
            cmd::PROJECTION_NUMBER => &mut state.projection[at],
            _ => &mut state.texture[at],
        };
        let value = float(value);
        if place.to_bits() != value.to_bits() {
            *place = value;
            self.is_dirty = true;
        }
    }

    fn target_of(&self) -> Target {
        let state = &self.state;
        Target {
            place: state.get(cmd::FRAME) as usize & (VRAM - 1) & !15,
            stride: state.get(cmd::FRAME_STRIDE) as usize & 0x7FC,
            format: state.get(cmd::FRAME_FORMAT) & 3,
            depth_place: state.get(cmd::DEPTH) as usize & (VRAM - 1) & !15,
            depth_stride: state.get(cmd::DEPTH_STRIDE) as usize & 0x7FC,
        }
    }

    /// Sees to it that a pass for the registers' target is open, and that it has the right
    /// pages.
    fn open_pass(&mut self, has_depth: bool) {
        let target = self.target_of();
        let clip = clip(&self.state);
        if self.renderer.open().is_some() && self.target == Some((target, clip, has_depth)) {
            return;
        }
        let is_same = self.target.is_some_and(|(old, ..)| {
            let depth = (old.depth_place, old.depth_stride);
            old.place == target.place
                && old.stride == target.stride
                && old.format == target.format
                && depth == (target.depth_place, target.depth_stride)
        });
        let rows = (clip[3] as usize).min(BANDS * BAND);
        let wide = (clip[2] as usize).min(target.stride.max(8));
        if !is_same || self.renderer.open().is_none() {
            self.renderer.begin(target, rows, wide);
        }
        let number = self.renderer.open().unwrap_or(0);
        self.renderer.grow(rows, wide, has_depth);
        // Whole rows are written, from the first one of the pass on.
        let mut blocks = [target.color_bytes(0..rows, wide), 0..0];
        if has_depth {
            blocks[1] = target.depth_bytes(0..rows, wide);
        }
        for pages in blocks.iter().flat_map(pages) {
            self.changes.touch(pages.clone());
            self.drawn[pages.clone()].fill(number);
            self.needed[pages].fill(number);
        }
        self.target = Some((target, clip, has_depth));
    }

    fn key(&mut self) -> Key {
        let state = &self.state;
        let mode = state.get(cmd::TEXTURE_MODE);
        let format = state.get(cmd::TEXTURE_FORMAT) & 15;
        let count = (mode as usize >> 16 & 7) + 1;
        let mut levels = [Level::default(); MOST_LEVELS];
        for (i, level) in levels.iter_mut().enumerate().take(count) {
            let stride = state.get(cmd::TEXTURE_STRIDE + i);
            let size = state.get(cmd::TEXTURE_SIZE + i);
            *level = Level {
                address: plain(state.get(cmd::TEXTURE_AT + i) | (stride & 0xF_0000) << 8) & !15,
                stride: stride & 0x7FF,
                wide_bits: (size & 15).min(9),
                high_bits: (size >> 8 & 15).min(9),
            };
        }
        let palette_mode = state.get(cmd::PALETTE_MODE);
        let mut key = Key {
            format,
            is_swizzled: mode & 1 != 0,
            levels,
            count,
            palette_mode: 0,
            palette: 0,
        };
        if (format::INDEX4..=format::INDEX32).contains(&format) {
            if self.colors_of != Some((format, palette_mode)) {
                self.colors = colors(&self.palette, format, palette_mode);
                self.colors_hash = hash(&self.colors);
                self.colors_of = Some((format, palette_mode));
            }
            key.palette_mode = palette_mode;
            key.palette = self.colors_hash;
        }
        key
    }

    /// The texture that the registers name. It is copied only if it is not known.
    fn texture(&mut self, memory: &mut Memory<'_>, has_depth: bool) -> Option<Arc<Texture>> {
        if !self.state.has_texture() {
            self.open_pass(has_depth);
            return None;
        }
        let key = self.key();
        let mut in_video = [const { [0..0, 0..0] }; MOST_LEVELS];
        let mut in_main = [(0, 0); MOST_LEVELS];
        for (i, level) in key.levels.iter().enumerate().take(key.count) {
            let size = level.bytes(key.format, key.is_swizzled).max(1);
            if let Some(place) = in_ram(level.address, 1) {
                // There may be less than the whole.
                in_main[i] = (place, size.min(RAM - place));
            } else if let Some(place) = place_of(level.address) {
                in_video[i] = pages_around(place, size);
            }
        }
        let video = || in_video.iter().take(key.count).flatten().cloned();
        // In video memory it may be another picture each time.
        let is_video = video().any(|pages| !pages.is_empty());
        if (self.is_dirty && is_video) || self.last_key != Some(key) {
            self.list_load.add(0, key.texels());
            self.load.add(0, key.texels());
            self.last_key = Some(key);
        }
        self.open_pass(has_depth);
        // A pass cannot read what it draws itself.
        let own = self.renderer.open().unwrap_or(0);
        if video().any(|pages| self.drawn[pages].contains(&own)) {
            self.renderer.end();
            self.target = None;
            self.open_pass(has_depth);
        }
        let number = self.renderer.open().unwrap_or(0);
        for pages in video() {
            self.needed[pages].fill(number);
        }
        let ram_time = memory.now();
        let vram_time = self.changes.now();
        let picture = self.picture;
        if let Some(cached) = self.textures.get_mut(&key) {
            let is_same = (cached.ram_time == ram_time
                || in_main
                    .iter()
                    .filter(|(_, size)| *size > 0)
                    .all(|&(place, size)| memory.changed_at(place, size) <= cached.ram_time))
                && (cached.vram_time == vram_time
                    || video().all(|pages| self.changes.last(pages) <= cached.vram_time));
            if is_same {
                cached.ram_time = ram_time;
                cached.vram_time = vram_time;
                cached.used = picture;
                return Some(Arc::clone(&cached.texture));
            }
        }
        let last = video()
            .flat_map(|pages| self.drawn[pages].iter().copied())
            .max()
            .unwrap_or(0);
        for pages in video() {
            self.changes.watch(pages);
        }
        let mut source = Vec::with_capacity(key.count);
        for (level, &(place, size)) in key.levels.iter().zip(&in_main).take(key.count) {
            let mut bytes = vec![0; level.bytes(key.format, key.is_swizzled)];
            if size > 0 {
                memory.watch(place, size);
                let size = size.min(bytes.len());
                bytes[..size].copy_from_slice(&memory.ram[place..place + size]);
            }
            source.push(bytes);
        }
        let texture = Arc::new(Texture::new(key, self.colors.clone(), source));
        if video().any(|pages| !pages.is_empty()) {
            if self.renderer.is_pending(last) {
                self.renderer.needs(Arc::clone(&texture));
            } else {
                texture.complete(read_texture(&self.pages, &texture));
            }
        }
        if video().any(|pages| self.drawn[pages].contains(&number)) {
            // This pass will change what was copied.
            return Some(texture);
        }
        let cached = Cached {
            texture: Arc::clone(&texture),
            ram_time: memory.now(),
            vram_time: self.changes.now(),
            used: picture,
        };
        if self.textures.insert(key, cached).is_none() {
            self.kept += key.texels();
        }
        if self.kept > MOST_KEPT {
            // A program that has so many hardly needs the old ones again.
            self.textures.clear();
            self.kept = 0;
        }
        Some(texture)
    }

    fn set_up(&mut self, memory: &mut Memory<'_>) -> Arc<Setup> {
        if let (Some(setup), false) = (&self.setup, self.is_dirty || self.is_over) {
            return Arc::clone(setup);
        }
        let has_depth = Style::new(&self.state, None).needs_depth();
        let texture = self.texture(memory, has_depth);
        let setup = Arc::new(Setup {
            style: Style::new(&self.state, texture),
            layout: Layout::new(self.state.get(cmd::VERTEX_TYPE)),
            state: self.state.clone(),
        });
        self.setup = Some(Arc::clone(&setup));
        (self.is_dirty, self.is_over) = (false, false);
        setup
    }

    /// The first and last vertex that some indices name, and the indices themselves.
    fn indices(&mut self, memory: &Memory<'_>, count: usize) -> Option<(Vec<u16>, u32)> {
        let size = match self.state.get(cmd::VERTEX_TYPE) >> 11 & 3 {
            0 => return None,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        let mut bytes = vec![0; count * size];
        self.copy(memory, self.indices, &mut bytes);
        self.indices = self.indices.wrapping_add((count * size) as u32);
        let indices = bytes
            .chunks_exact(size)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes.get(1).copied().unwrap_or(0)]));
        Some((indices.collect(), size as u32))
    }

    fn draw(&mut self, memory: &mut Memory<'_>, value: u32) -> u64 {
        let count = value as usize & 0xFFFF;
        let primitive = (value >> 16 & 7) as u8;
        let layout = Layout::new(self.state.get(cmd::VERTEX_TYPE));
        if count == 0 || primitive > 6 {
            return 0;
        }
        let indices = self.indices(memory, count);
        let (mut first, mut vertex_count) = (0, count);
        if let Some((indices, _)) = &indices {
            let least = indices.iter().copied().min().unwrap_or(0);
            let most = indices.iter().copied().max().unwrap_or(0);
            first = usize::from(least);
            vertex_count = usize::from(most - least) + 1;
        }
        let address = self.vertices.wrapping_add((first * layout.stride) as u32);
        let size = vertex_count * layout.stride;
        if indices.is_none() {
            self.vertices = self.vertices.wrapping_add(size as u32);
        }
        // Indices may name few vertices that are far from each other.
        let time = count.max(vertex_count / 4) as u64 * VERTEX;
        let is_there = in_ram(address, size).is_some() || in_vram(address, size).is_some();
        let area = clip(&self.state);
        if !is_there || layout.stride == 0 || area[0] >= area[2] || area[1] >= area[3] {
            return time;
        }
        let before = self.list_load.texels;
        let setup = self.set_up(memory);
        if in_vram(address, size).is_some() {
            // It may be necessary to wait, and then the pass is over.
            let mut bytes = vec![0; size];
            self.copy(memory, address, &mut bytes);
            let setup = self.set_up(memory);
            self.add(
                setup,
                primitive,
                count,
                vertex_count,
                first,
                indices,
                |data| {
                    data.extend_from_slice(&bytes);
                },
            );
        } else {
            let place = in_ram(address, size);
            self.add(
                setup,
                primitive,
                count,
                vertex_count,
                first,
                indices,
                |data| match place {
                    Some(place) => data.extend_from_slice(&memory.ram[place..place + size]),
                    None => data.resize(data.len() + size, 0),
                },
            );
        }
        let texels = self.list_load.texels - before;
        self.count_vertices(vertex_count.max(count));
        time + (texels / TEXELS) as u64
    }

    /// Draws a curved surface as strips of flat pieces.
    fn draw_curve(&mut self, memory: &mut Memory<'_>, value: u32, is_spline: bool) -> u64 {
        let count = Surface::points(value);
        let kind = self.state.get(cmd::VERTEX_TYPE);
        let layout = Layout::new(kind);
        let indices = self.indices(memory, count);
        let Some(surface) = Surface::new(&self.state, value, is_spline) else {
            return count as u64 * VERTEX;
        };
        let (least, most) = match &indices {
            Some((indices, _)) => {
                let numbers = || indices.iter().copied();
                let least = numbers().min().unwrap_or(0);
                (least.into(), numbers().max().unwrap_or(0).into())
            }
            None => (0, count - 1),
        };
        let start = self.vertices.wrapping_add((least * layout.stride) as u32);
        let span = most - least + 1;
        let mut bytes = vec![0; span * layout.stride];
        self.copy(memory, start, &mut bytes);
        if indices.is_none() {
            self.vertices = self.vertices.wrapping_add(bytes.len() as u32);
        }
        let time = count.max(span / 4) as u64 * VERTEX;
        let area = clip(&self.state);
        if layout.stride == 0 || area[0] >= area[2] || area[1] >= area[3] {
            return time;
        }
        let state = &self.state;
        let factors = std::array::from_fn(|i| state.float(cmd::MORPH_WEIGHT + i));
        let points: Vec<Vertex> = (0..count)
            .map(|i| {
                let i = indices.as_ref().map_or(i, |(all, _)| all[i].into()) - least;
                let mut point = layout.read(&bytes[i * layout.stride..], &factors);
                if layout.weights > 0 {
                    skin(state, &layout, &mut point);
                }
                point
            })
            .collect();
        let fine = surface.cut(&points, layout.is_flat);
        // The finer grid has vertices of its own kind.
        self.state.regs[cmd::VERTEX_TYPE] = fine.kind;
        self.is_dirty = true;
        let before = self.list_load.texels;
        let setup = self.set_up(memory);
        let texels = self.list_load.texels - before;
        self.state.regs[cmd::VERTEX_TYPE] = kind;
        self.is_dirty = true;
        for strip in fine.data.chunks_exact(fine.strip.max(1)) {
            let (primitive, count) = (fine.primitive, fine.count);
            let setup = Arc::clone(&setup);
            self.add(setup, primitive, count, count, 0, None, |data| {
                data.extend_from_slice(strip);
            });
        }
        let made = fine.data.len() / fine.strip.max(1) * fine.count;
        self.count_vertices(made);
        time + 4 * made as u64 * VERTEX + (texels / TEXELS) as u64
    }

    /// Ends the pass because of what it keeps. Of the others, only the last one may still be on
    /// its way.
    fn make_room(&mut self) {
        let last = self.renderer.open();
        self.end_pass();
        if let Some(last) = last {
            self.renderer.wait(last.saturating_sub(1));
        }
        self.load = Load::default();
    }

    /// After a drawing.
    fn count_vertices(&mut self, count: usize) {
        self.load.add(count, 0);
        self.list_load.add(count, 0);
        if self.list_load.is_much() {
            self.make_room();
            self.list_load = Load::default();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        setup: Arc<Setup>,
        primitive: u8,
        count: usize,
        vertex_count: usize,
        first: usize,
        indices: Option<(Vec<u16>, u32)>,
        fill: impl FnOnce(&mut Vec<u8>),
    ) {
        let chunk = self.renderer.chunk();
        let vertices = chunk.data.len();
        fill(&mut chunk.data);
        let indices = indices.map(|(indices, _)| {
            let at = chunk.indices.len();
            let first = first as u16;
            chunk
                .indices
                .extend(indices.iter().map(|index| index - first));
            at
        });
        chunk.draws.push(Draw {
            setup,
            primitive,
            count,
            vertices,
            vertex_count,
            indices,
        });
        chunk.vertices += vertex_count.max(count);
        self.renderer.added();
    }

    /// Whether a box is outside of the picture, so that the program can leave out what is in
    /// it.
    fn look_at_box(&mut self, memory: &Memory<'_>, count: usize) {
        let layout = Layout::new(self.state.get(cmd::VERTEX_TYPE));
        let mut bytes = vec![0; count * layout.stride];
        self.copy(memory, self.vertices, &mut bytes);
        self.vertices = self.vertices.wrapping_add(bytes.len() as u32);
        let state = &self.state;
        let view = join(&state.view, &state.world);
        // One bit for each side that a corner is beyond.
        let mut sides = 63;
        for vertex in bytes.chunks_exact(layout.stride.max(1)) {
            let vertex = layout.read(vertex, &[0.0; 8]);
            let [x, y, z] = vertex.position;
            let there = std::array::from_fn(|i| {
                view[i] * x + view[3 + i] * y + view[6 + i] * z + view[9 + i]
            });
            let [x, y, z, w] = project(&state.projection, there);
            let beyond = [x < -w, x > w, y < -w, y > w, z < -w, z > w];
            sides &= (0..6).map(|i| u32::from(beyond[i]) << i).sum::<u32>();
        }
        self.is_hidden = count > 0 && sides != 0;
    }

    fn load_palette(&mut self, memory: &Memory<'_>, blocks: u32) {
        let address = self.state.get(cmd::PALETTE) & 0xFF_FFF0
            | (self.state.get(cmd::PALETTE_HIGH) & 0xF_0000) << 8;
        let mut palette = [0; PALETTE];
        let size = ((blocks & 63) as usize * 32).min(PALETTE);
        palette[size..].copy_from_slice(&self.palette[size..]);
        self.copy(memory, address, &mut palette[..size]);
        if palette != *self.palette {
            *self.palette = palette;
            self.colors_of = None;
            self.is_dirty = true;
        }
    }

    /// Copies a rectangle from one place in memory to another.
    fn copy_block(&mut self, memory: &mut Memory<'_>, kick: u32) -> u64 {
        let state = &self.state;
        let dot = if kick & 1 != 0 { 4 } else { 2 };
        let side = |at: usize, stride: usize, place: usize| {
            let line = state.get(stride);
            let address = state.get(at) & 0xFF_FFF0 | (line & 0xFF_0000) << 8;
            let corner = state.get(place);
            let line = line & 0x7F8;
            let first = (corner >> 10 & 1023) * line + (corner & 1023);
            (address.wrapping_add(first * dot), line * dot)
        };
        let (from, from_line) = side(cmd::COPY_FROM, cmd::COPY_FROM_STRIDE, cmd::COPY_FROM_PLACE);
        let (to, to_line) = side(cmd::COPY_TO, cmd::COPY_TO_STRIDE, cmd::COPY_TO_PLACE);
        let size = state.get(cmd::COPY_SIZE);
        // It may go to a texture.
        self.is_dirty = true;
        self.last_key = None;
        let (wide, high) = ((size & 1023) + 1, (size >> 10 & 1023) + 1);
        let mut line = vec![0; (wide * dot) as usize];
        for row in 0..high {
            self.copy(memory, from.wrapping_add(row * from_line), &mut line);
            let to = to.wrapping_add(row * to_line);
            if let Some(place) = in_ram(to, line.len()) {
                memory.write(place, &line);
            } else if let Some(place) = in_vram(to, line.len()) {
                self.write(place, &line);
            }
        }
        u64::from(wide * high) * 4
    }

    /// Goes through a list until it ends or has to stop. Gives the time that this takes, too.
    pub fn run(&mut self, memory: &mut Memory<'_>, list: &mut List) -> (Stop, u64) {
        let mut time = 0;
        if self.load.is_much() {
            self.make_room();
        }
        self.list_load = Load::default();
        self.last_key = None;
        // Since the last time, memory may have changed. That must not depend on whether a
        // pass has ended because somebody looked at the picture.
        self.is_dirty = true;
        while time < MOST_TIME {
            let at = plain(list.at);
            if at == plain(list.stall) {
                return (Stop::Stall, time);
            }
            let Some(word) = self.opcode(memory, at & !3) else {
                return (Stop::Lost, time);
            };
            let (command, value) = ((word >> 24) as usize, word & 0xFF_FFFF);
            list.at = at + 4;
            time += COMMAND;
            let base = (self.state.get(cmd::BASE) & 0xF_0000) << 8;
            let target = plain((base | value).wrapping_add(list.offset));
            match command {
                cmd::VERTICES => self.vertices = target,
                cmd::INDICES => self.indices = target,
                cmd::PRIMITIVE => time += self.draw(memory, value),
                cmd::BOX => {
                    self.look_at_box(memory, value as usize & 0xFFFF);
                    time += u64::from(value & 0xFFFF) * VERTEX;
                }
                cmd::JUMP => list.at = target & !3,
                cmd::JUMP_IF_HIDDEN => {
                    if self.is_hidden {
                        list.at = target & !3;
                    }
                }
                cmd::CALL => {
                    if let Some(entry) = list.stack.get_mut(list.depth as usize) {
                        *entry = [list.at, list.offset];
                        list.depth += 1;
                        list.at = target & !3;
                    }
                }
                cmd::RETURN => {
                    if list.depth > 0 {
                        list.depth -= 1;
                        [list.at, list.offset] = list.stack[list.depth as usize % 32];
                    }
                }
                cmd::OFFSET => list.offset = value << 8,
                cmd::ORIGIN => list.offset = at,
                cmd::SIGNAL | cmd::FINISH => {
                    // The next command says that this one is the last.
                    self.set_number(command, value);
                }
                cmd::END => {
                    let before = self.opcode(memory, (at & !3).wrapping_sub(4)).unwrap_or(0);
                    let number = before & 0xFFFF;
                    match (before >> 24) as usize {
                        cmd::SIGNAL => {
                            let kind = before >> 16 & 0xFF;
                            let far = number << 16 | value & 0xFFFF;
                            match kind {
                                0x10 | 0x13 | 0x15 => list.at = signal_target(kind, far, at, list),
                                0x11 | 0x14 | 0x16 => {
                                    let to = signal_target(kind, far, at, list);
                                    if let Some(entry) = list.stack.get_mut(list.depth as usize) {
                                        *entry = [list.at, list.offset];
                                        list.depth += 1;
                                        list.at = to;
                                    }
                                }
                                0x12 => {
                                    if list.depth > 0 {
                                        list.depth -= 1;
                                        [list.at, list.offset] =
                                            list.stack[list.depth as usize % 32];
                                    }
                                }
                                _ => return (Stop::Signal(kind, number), time),
                            }
                        }
                        cmd::FINISH => return (Stop::Finish(number), time),
                        _ => return (Stop::End, time),
                    }
                }
                cmd::BONE => self.matrix(cmd::BONE_NUMBER, 96, value),
                cmd::WORLD => self.matrix(cmd::WORLD_NUMBER, 12, value),
                cmd::VIEW => self.matrix(cmd::VIEW_NUMBER, 12, value),
                cmd::PROJECTION => self.matrix(cmd::PROJECTION_NUMBER, 16, value),
                cmd::TEXTURE => self.matrix(cmd::TEXTURE_NUMBER, 12, value),
                cmd::BONE_NUMBER
                | cmd::WORLD_NUMBER
                | cmd::VIEW_NUMBER
                | cmd::PROJECTION_NUMBER
                | cmd::TEXTURE_NUMBER
                | cmd::BASE
                | cmd::PALETTE
                | cmd::PALETTE_HIGH
                | cmd::COPY_FROM..=cmd::COPY_TO_STRIDE
                | cmd::COPY_FROM_PLACE
                | cmd::COPY_TO_PLACE
                | cmd::COPY_SIZE => self.set_number(command, value),
                cmd::LOAD_PALETTE => self.load_palette(memory, value),
                cmd::COPY => time += self.copy_block(memory, value),
                cmd::FLUSH | cmd::SYNC => self.is_dirty = true,
                cmd::BEZIER | cmd::SPLINE => {
                    time += self.draw_curve(memory, value, command == cmd::SPLINE);
                }
                0 => {}
                _ => {
                    if self.state.regs[command] != value {
                        self.state.regs[command] = value;
                        self.is_dirty = true;
                    }
                }
            }
        }
        (Stop::Lost, time)
    }
}

impl Default for Ge {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a jump by message goes: to an address, or so far from here.
fn signal_target(kind: u32, far: u32, at: u32, list: &List) -> u32 {
    plain(match kind {
        0x10 | 0x11 => far,
        0x13 | 0x14 => at.wrapping_sub(4).wrapping_add(far),
        _ => list.offset.wrapping_add(far),
    }) & !3
}

#[cfg(test)]
#[path = "ge_tests.rs"]
#[allow(clippy::expect_used)]
mod tests;
