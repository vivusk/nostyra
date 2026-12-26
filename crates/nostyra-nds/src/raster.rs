//! The rendering engine: from lists of polygons to a picture. [`Band`] does the drawing.

use std::sync::Arc;

use nostyra_core_kit::state_fields;

use crate::gx_polygon::{List, Lists, Polygon, Vertex};
use crate::memory::Memory;
use crate::raster_band::Band;
use crate::raster_helper::Helper;
use crate::raster_shadow;
use crate::raster_span::{Pixel, FOG};
use crate::textures::{widen, Texture, Textures};
use crate::video::{SCREEN, WIDTH};
use crate::vram::{read_banks, Vram};

/// Lines per band if a helper draws, too.
const BAND: usize = 32;

const PIXELS: usize = WIDTH * SCREEN;

/// Bits of DISP3DCNT.
const TEXTURES: u32 = 1;
const HAS_REAR_PICTURE: u32 = 1 << 14;

/// Bits of SWAP_BUFFERS.
const UNSORTED: u32 = 1;
const DEPTH_BY_W: u32 = 2;

#[derive(Clone, PartialEq, Debug)]
pub struct Registers {
    /// DISP3DCNT.
    pub control: u32,
    /// 0x04000330 to 0x040003BF: edge colours, alpha test, clear values, fog and toon.
    table: [u32; 36],
}

impl Default for Registers {
    fn default() -> Self {
        Self {
            control: 0,
            table: [0; 36],
        }
    }
}

state_fields!(Registers: control, table);

/// 15 bits of depth to 24.
fn deepen(depth: u32) -> u32 {
    let depth = depth & 0x7FFF;
    depth * 0x200 + (depth + 1) / 0x8000 * 0x1FF
}

impl Registers {
    pub fn write(&mut self, offset: u32, value: u32, mask: u32) {
        let target = match offset {
            0x060 => {
                self.control = self.control & !(mask & 0x4FFF) | value & mask & 0x4FFF;
                return;
            }
            _ => &mut self.table[(offset.wrapping_sub(0x330) >> 2) as usize % 36],
        };
        *target = *target & !mask | value & mask;
    }

    pub fn at(&self, offset: u32) -> u32 {
        self.table[((offset - 0x330) >> 2) as usize % 36]
    }

    fn toon(&self) -> [u32; 32] {
        std::array::from_fn(|i| {
            let pair = self.at(0x380 + 2 * i as u32);
            widen((pair >> (16 * (i & 1))) as u16)
        })
    }

    /// How far away everything is that no polygon covers.
    pub fn clear_depth(&self) -> u32 {
        deepen(self.at(0x354))
    }

    /// What is there before the first polygon, without a picture.
    pub fn clear_pixel(&self) -> Pixel {
        let color = self.at(0x350);
        let fog = if color >> 15 & 1 != 0 { FOG } else { 0 };
        Pixel {
            color: widen(color as u16) & 0xFF_FFFF | (color >> 16 & 31) << 24,
            depth: self.clear_depth(),
            mark: color >> 24 & 63 | fog,
        }
    }

    /// The rear plane from two pictures of 256 by 256 in texture memory: colours, and depths
    /// with a bit for fog.
    fn rear_picture(&self, memory: &Memory, vram: &Vram, pixels: &mut Vec<Pixel>) {
        let offset = self.at(0x354) >> 16;
        let [colors, depths] = [2, 3].map(|slot| vram.regions.textures[slot]);
        let number = self.at(0x350) >> 24 & 63;
        pixels.extend((0..PIXELS).map(|at| {
            let x = ((at % WIDTH) as u32 + offset) & 0xFF;
            let y = ((at / WIDTH) as u32 + (offset >> 8)) & 0xFF;
            let address = 2 * (y << 8 | x);
            let color = read_banks(memory, colors, address);
            let depth = u32::from(read_banks(memory, depths, address));
            let alpha = if color >> 15 != 0 { 31 << 24 } else { 0 };
            Pixel {
                color: widen(color) & 0xFF_FFFF | alpha,
                depth: deepen(depth),
                mark: number | if depth >> 15 != 0 { FOG } else { 0 },
            }
        }));
    }
}

/// A polygon to be drawn, with its texture if it has one.
pub struct Job {
    pub polygon: u16,
    pub texture: Option<Texture>,
}

/// Everything a picture is made from. It does not change while somebody draws.
#[derive(Default)]
pub struct Scene {
    pub registers: Registers,
    pub toon: [u32; 32],
    pub by_w: bool,
    /// Only if the rear plane is a picture.
    pub rear: Vec<Pixel>,
    pub vertices: Vec<Vertex>,
    pub polygons: Vec<Polygon>,
    pub texels: Vec<u32>,
    /// In the order of drawing.
    pub jobs: Vec<Job>,
}

pub struct Raster {
    pub registers: Registers,
    pub textures: Textures,
    scene: Arc<Scene>,
    /// From the top to the bottom. The helper has those that are `None`.
    bands: Vec<Option<Band>>,
    helper: Option<Helper>,
    /// What was last asked for: there may be no helper all the same.
    wants_helper: bool,
    order: Vec<(u32, u16)>,
    /// What the picture was made from: list, video memory and registers.
    made_from: Option<(u32, u64, Registers)>,
}

impl Raster {
    pub fn new() -> Self {
        Self {
            registers: Registers::default(),
            textures: Textures::new(),
            scene: Arc::default(),
            bands: vec![Some(Band::new(0..SCREEN))],
            helper: None,
            wants_helper: false,
            order: Vec::new(),
            made_from: None,
        }
    }

    /// After loading a state.
    pub fn forget(&mut self) {
        self.textures.clear();
        self.made_from = None;
    }

    /// With `wanted`, a second thread draws, too, if there is a processor for it.
    pub fn draw_on_a_thread(&mut self, wanted: bool) {
        if wanted == self.wants_helper {
            return;
        }
        self.wants_helper = wanted;
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        self.use_helper(if wanted && processors > 1 {
            Helper::start()
        } else {
            None
        });
    }

    pub fn use_helper(&mut self, helper: Option<Helper>) {
        let lines = if helper.is_some() { BAND } else { SCREEN };
        let firsts = (0..SCREEN).step_by(lines);
        self.bands = firsts
            .map(|first| Some(Band::new(first..(first + lines).min(SCREEN))))
            .collect();
        self.helper = helper;
        self.made_from = None;
    }

    #[cfg(test)]
    pub fn draws_on_a_thread(&self) -> bool {
        self.helper.is_some()
    }

    pub fn wants_thread(&self) -> bool {
        self.wants_helper
    }

    /// Sees to it that a line of the picture is ready.
    pub fn finish_line(&mut self, line: usize) {
        let index = line / BAND;
        while let Some(None) = self.bands.get(index) {
            match self
                .helper
                .as_ref()
                .and_then(|helper| helper.next_for(line))
            {
                Some(band) => self.put(band),
                None => return,
            }
        }
    }

    fn put(&mut self, band: Band) {
        let index = band.shown.start / BAND;
        if let Some(place) = self.bands.get_mut(index) {
            *place = Some(band);
        }
    }

    /// A line that is ready: 6 bits per colour from bits 0, 8 and 16 on, 5 bits of alpha from
    /// 24.
    pub fn line(&self, line: usize) -> &[u32; WIDTH] {
        const EMPTY: &[u32; WIDTH] = &[0; WIDTH];
        let mut bands = self.bands.iter().flatten();
        bands.find_map(|band| band.line(line)).unwrap_or(EMPTY)
    }

    /// Nobody draws any more.
    fn recall(&mut self) {
        let bands = self.helper.as_ref().map(Helper::recall);
        for band in bands.into_iter().flatten() {
            self.put(band);
        }
    }

    #[cfg(test)]
    pub fn texel_count(&self) -> usize {
        self.scene.texels.len()
    }

    pub fn render(&mut self, lists: &Lists, memory: &mut Memory, vram: &Vram) {
        let clock = self.textures.clock;
        let is_same = self
            .made_from
            .as_ref()
            .is_some_and(|(serial, then, registers)| {
                *serial == lists.serial && *then == clock && *registers == self.registers
            });
        let has_picture = self.registers.control & HAS_REAR_PICTURE != 0;
        if is_same && !has_picture && !self.textures.layout_changed(vram) {
            return;
        }
        self.recall();
        let list = lists.drawn();
        self.sort(list, lists.flags & UNSORTED == 0);
        let is_drawn = self.fill_scene(lists, memory, vram);
        if let Some(helper) = self.helper.as_ref().filter(|_| !is_drawn) {
            let bands = self.bands.iter_mut().rev().filter_map(Option::take);
            helper.draw(&self.scene, bands);
        } else if !is_drawn {
            for band in self.bands.iter_mut().flatten() {
                band.draw_all(&self.scene);
            }
        }
        let registers = self.registers.clone();
        self.made_from = Some((lists.serial, self.textures.clock, registers));
    }

    /// Collects what is to be drawn. If there is not enough room for all of the textures at
    /// once, it is drawn here in several parts, and the answer is true.
    fn fill_scene(&mut self, lists: &Lists, memory: &mut Memory, vram: &Vram) -> bool {
        // Nobody else has it after `recall`.
        let Some(scene) = Arc::get_mut(&mut self.scene) else {
            return true;
        };
        let list = lists.drawn();
        let control = self.registers.control;
        scene.registers.clone_from(&self.registers);
        scene.toon = self.registers.toon();
        scene.by_w = lists.flags & DEPTH_BY_W != 0;
        scene.rear.clear();
        if control & HAS_REAR_PICTURE != 0 {
            self.registers.rear_picture(memory, vram, &mut scene.rear);
        }
        scene.vertices.clear();
        scene.vertices.extend_from_slice(list.vertices());
        scene.polygons.clear();
        scene.polygons.extend_from_slice(list.polygons());
        scene.jobs.clear();
        self.textures.begin(vram, &mut scene.texels);
        let mut parts = 0;
        for &(_, index) in &self.order {
            let polygon = &scene.polygons[usize::from(index)];
            let (image, palette) = (polygon.texture, polygon.palette);
            let has_texture = control & TEXTURES != 0 && image >> 26 & 7 != 0;
            if has_texture && self.textures.is_full(&scene.texels) {
                for band in self.bands.iter_mut().flatten() {
                    if parts == 0 {
                        band.begin(scene);
                    }
                    band.draw(scene);
                }
                parts += 1;
                scene.jobs.clear();
                self.textures.clear();
                self.textures.begin(vram, &mut scene.texels);
            }
            let texels = &mut scene.texels;
            scene.jobs.push(Job {
                polygon: index,
                texture: has_texture.then(|| self.textures.find(memory, texels, image, palette)),
            });
        }
        if parts != 0 {
            for band in self.bands.iter_mut().flatten() {
                band.draw(scene);
                band.finish(scene);
            }
        }
        parts != 0
    }

    /// Opaque polygons first. By their last line, then by their first one; translucent ones
    /// only if the program wants it.
    fn sort(&mut self, list: &List, sorts_all: bool) {
        self.order.clear();
        for (i, polygon) in list.polygons().iter().enumerate() {
            let is_late = polygon.is_translucent();
            let by_line = (polygon.bottom.max(0) as u32) << 8 | polygon.top.max(0) as u32;
            let by_line = if is_late && !sorts_all { 0 } else { by_line };
            self.order
                .push((u32::from(is_late) << 24 | by_line, i as u16));
        }
        self.order.sort_unstable();
        if list.polygons().iter().any(raster_shadow::is_shadow) {
            raster_shadow::put_behind_masks(&mut self.order, list.polygons());
        }
    }
}
