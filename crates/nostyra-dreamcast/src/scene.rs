//! Everything a picture is drawn from: a copy, so that the machine can go on.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::memory::zeroed;
use crate::pvr::{reg, Registers, REGISTERS};
use crate::texture::Textures;
use crate::vram::{word, Vram, PAGE, PAGES, VRAM};

/// One passage over a tile.
#[derive(Clone, Copy, Debug)]
pub struct Pass {
    /// Lists: opaque, its volumes, translucent, its volumes, punch-through. `None` if empty.
    pub lists: [Option<u32>; 5],
    pub keeps_depth: bool,
    pub is_sorted: bool,
}

#[derive(Clone, Debug)]
pub struct Tile {
    pub x: u32,
    pub y: u32,
    /// Its passes among all.
    pub passes: std::ops::Range<usize>,
}

/// Where the picture goes, and in which form.
#[derive(Clone, Copy, Default, Debug)]
pub struct Target {
    pub address: u32,
    pub stride: u32,
    pub control: u32,
    /// Dots that may be written: left, right, top, bottom, with the last one.
    pub clip: [u32; 4],
    /// From one line that is kept to the next, and the first, in 1024ths of a line.
    pub step: u32,
    pub first: u32,
    /// Two dots become one.
    pub is_narrowed: bool,
    /// One half of the lines is for the beam now, and the other never.
    pub is_half: bool,
}

impl Target {
    pub fn bytes_per_dot(&self) -> u32 {
        match self.control & 7 {
            4 => 3,
            5.. => 4,
            _ => 2,
        }
    }
}

pub struct Scene {
    pub vram: Box<[u8; VRAM]>,
    changes: Box<[u32; PAGES]>,
    /// The time of this picture on the clock of [`Vram`].
    pub time: u32,
    pub registers: Registers,
    /// A number for the colours of each 16 entries.
    pub palettes: [u64; 64],
    pub has_fog_table: bool,
    pub tiles: Vec<Tile>,
    pub passes: Vec<Pass>,
    /// What a tile may cost. See [`MOST_EFFORT`].
    pub effort_per_tile: u32,
    pub target: Target,
    pub textures: Textures,
    /// The next tile that nobody has begun.
    next: AtomicUsize,
}

/// What a whole picture may cost, in steps of about a nanosecond. The heaviest
/// tiles of games take a tenth of their share. The limit keeps lists without an end, and heaps
/// of shapes in the same place, from taking minutes. Tiles share it evenly, so that it does not matter who draws which.
const MOST_EFFORT: u32 = 1 << 31;

/// Tiles that one thread takes at a time.
const SHARE: usize = 5;

impl Scene {
    pub fn new() -> Self {
        Self {
            vram: zeroed!(u8, VRAM),
            changes: zeroed!(u32, PAGES),
            time: 0,
            registers: Registers([0; REGISTERS]),
            palettes: [0; 64],
            has_fog_table: false,
            tiles: Vec::new(),
            passes: Vec::new(),
            effort_per_tile: 0,
            target: Target::default(),
            textures: Textures::default(),
            next: AtomicUsize::new(0),
        }
    }

    /// Takes over what the machine has now.
    pub fn set(&mut self, registers: &Registers, vram: &mut Vram) {
        self.registers.0.copy_from_slice(&registers.0);
        vram.update(&mut self.vram, &mut self.changes, self.time);
        self.time = vram.next_time();
        self.textures.clean_up(self.time);
        let palette = reg::PALETTE as usize / 4;
        let form = u64::from(registers.get(reg::PALETTE_FORMAT));
        for (number, colors) in self
            .palettes
            .iter_mut()
            .zip(registers.0[palette..].as_chunks::<16>().0)
        {
            *number = colors.iter().fold(form, |number, color| {
                (number ^ u64::from(*color)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            });
        }
        self.has_fog_table = crate::fog::is_in_table(registers);
        self.read_regions();
        let (x, y) = (registers.get(reg::CLIP_X), registers.get(reg::CLIP_Y));
        let scaler = registers.get(reg::SCALER);
        let step = match scaler & 0xFFFF {
            0 => 0x400,
            step => step.max(0x100),
        };
        let takes_turns = scaler >> 17 & 1 != 0;
        self.target = Target {
            address: registers.get(reg::DRAW_1),
            stride: (registers.get(reg::DRAW_STRIDE) & 0x1FF) * 8,
            control: registers.get(reg::DRAW_CONTROL),
            clip: [x & 0x7FF, x >> 16 & 0x7FF, y & 0x3FF, y >> 16 & 0x3FF],
            step,
            first: if takes_turns && scaler >> 18 & 1 != 0 {
                step / 2
            } else {
                0
            },
            is_narrowed: scaler >> 16 & 1 != 0,
            is_half: takes_turns && step == 0x800 && registers.is_interlaced(),
        };
        self.next.store(0, Ordering::Relaxed);
    }

    /// Goes through the table of tiles that the program has made.
    fn read_regions(&mut self) {
        let has_long_entries = self.registers.get(reg::FORMAT) >> 21 & 1 != 0;
        let mut at = self.registers.get(reg::REGIONS) & 0x00FF_FFFC;
        self.tiles.clear();
        self.passes.clear();
        // More than any picture needs.
        while self.passes.len() < 4096 {
            let mut next = || {
                let value = word(&self.vram, at);
                at = at.wrapping_add(4);
                value
            };
            let control = next();
            let mut list = || Some(next()).filter(|list| list >> 31 == 0);
            let lists = [
                list(),
                list(),
                list(),
                list(),
                if has_long_entries { list() } else { None },
            ];
            let (x, y) = (control >> 2 & 63, control >> 8 & 63);
            let is_same = self
                .tiles
                .last()
                .is_some_and(|tile| (tile.x, tile.y) == (x, y));
            let pass = self.passes.len();
            self.passes.push(Pass {
                lists,
                keeps_depth: control >> 30 & 1 != 0 && is_same,
                is_sorted: if has_long_entries {
                    control >> 29 & 1 != 0
                } else {
                    self.registers.get(reg::FEED) & 1 != 0
                },
            });
            match self.tiles.last_mut() {
                Some(tile) if is_same => tile.passes.end = pass + 1,
                _ => self.tiles.push(Tile {
                    x,
                    y,
                    passes: pass..pass + 1,
                }),
            }
            if control >> 31 != 0 {
                break;
            }
        }
        self.effort_per_tile = MOST_EFFORT / self.tiles.len() as u32;
    }

    /// Some tiles that nobody has begun, or an empty range.
    pub fn take(&self) -> std::ops::Range<usize> {
        let count = self.tiles.len();
        let first = self.next.fetch_add(SHARE, Ordering::Relaxed).min(count);
        first..(first + SHARE).min(count)
    }

    pub fn changed_at(&self, from: usize, to: usize) -> u32 {
        let pages = from / PAGE..=(to.min(VRAM) - 1) / PAGE;
        self.changes[pages].iter().copied().max().unwrap_or(0)
    }

    /// Forgets which parts of memory it has already.
    pub fn forget(&mut self) {
        self.time = 0;
        self.textures.clear();
    }
}
