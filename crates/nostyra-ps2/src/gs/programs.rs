//! The drawing programs that exist, and those in the making. A program for just what a
//! pass needs takes far less time on small graphics cards, but making one takes a tenth of
//! a second there. That happens on a thread of its own; meanwhile the program that can do
//! everything draws the same picture.

use std::collections::HashMap;

use super::shader::{self, Kind};

/// Programs for less than everything. A game has a few dozen; no end of them may pile up.
#[cfg(not(target_arch = "wasm32"))]
const MOST: usize = 256;

pub(super) struct Programs {
    /// None while it is made.
    known: HashMap<Kind, Option<wgpu::ComputePipeline>>,
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    #[cfg(not(target_arch = "wasm32"))]
    maker: Option<Maker>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Maker {
    orders: std::sync::mpsc::Sender<Kind>,
    made: std::sync::mpsc::Receiver<(Kind, wgpu::ComputePipeline)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Maker {
    fn new(device: wgpu::Device, layout: wgpu::BindGroupLayout) -> Option<Self> {
        let (orders, ordered) = std::sync::mpsc::channel();
        let (done, made) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("ps2 programs".into())
            .spawn(move || {
                for kind in ordered {
                    if done.send((kind, make(&device, &layout, kind))).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { orders, made })
    }
}

fn make(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    kind: Kind,
) -> wgpu::ComputePipeline {
    super::gpu::pipeline(device, &shader::draw(kind), layout, "draw")
}

impl Programs {
    pub fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        Self {
            known: HashMap::new(),
            device: device.clone(),
            layout: layout.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            maker: Maker::new(device.clone(), layout.clone()),
        }
    }

    /// Takes over what was made in the meantime.
    pub fn collect(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(maker) = &self.maker {
            for (kind, program) in maker.made.try_iter() {
                self.known.insert(kind, Some(program));
            }
        }
    }

    /// The kind to draw with now: the wanted one if its program is there, or else the one
    /// that can do everything.
    pub fn pick(&mut self, wanted: Kind) -> Kind {
        match self.known.get(&wanted) {
            Some(Some(_)) => return wanted,
            Some(None) => {}
            None => self.order(wanted),
        }
        let all = wanted.for_everything();
        if self.get(all).is_none() {
            let program = make(&self.device, &self.layout, all);
            self.known.insert(all, Some(program));
        }
        all
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn order(&mut self, kind: Kind) {
        if self.known.len() >= MOST || kind == kind.for_everything() {
            return;
        }
        if let Some(maker) = &self.maker {
            if maker.orders.send(kind).is_ok() {
                self.known.insert(kind, None);
            }
        }
    }

    /// A page has no threads, and making programs there would hold up the picture.
    #[cfg(target_arch = "wasm32")]
    fn order(&mut self, _: Kind) {}

    pub fn get(&self, kind: Kind) -> Option<&wgpu::ComputePipeline> {
        self.known.get(&kind)?.as_ref()
    }
}

// A page gives nobody a graphics card without waiting.
#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use super::super::gpu::Gpu;
    use super::super::memory::Pages;
    use super::super::scene::{Corner, Look, Pass, Run, Scene, Shape, Target, Upload, Work};
    use super::super::Chip;

    /// Numbers that are the same in every run.
    struct Chance(u64);

    impl Chance {
        fn next(&mut self, below: u32) -> u32 {
            self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (self.0 >> 33) as u32 % below
        }

        fn corner(&mut self) -> Corner {
            Corner {
                x: self.next(256 * 16) as i32,
                y: self.next(256 * 16) as i32,
                z: self.next(1 << 16),
                rgba: self.next(u32::MAX),
                s: self.next(1000) as f32 / 300.0,
                t: self.next(1000) as f32 / 300.0,
                q: self.next(1000) as f32 / 500.0 + 0.1,
                fog: self.next(256) as f32,
            }
        }

        /// A look with some of everything, as far as `may` has its bit.
        fn look(&mut self, may: u32) -> Look {
            let on = |bit: u32, value: u32| if may >> bit & 1 != 0 { value } else { 0 };
            let flags = on(0, 1 << 3) | on(1, 1 << 4) | on(2, 1 << 5) | on(3, 1 << 6);
            let test = on(4, 1 | 5 << 1 | 60 << 4) | on(5, 1 << 14) | 1 << 16 | 2 << 17;
            let filter = on(6, 1 << 5 | 1 << 6) | on(7, 4 << 6 | 1 << 2);
            let clamp = [
                on(8, 2 | 3 << 2 | 8 << 4 | 40 << 14 | 7 << 24),
                on(8, 5 << 2),
            ];
            Look {
                flags: flags | 1 << 16,
                test,
                alpha: 0x44,
                texture: 0x2000 | 2 << 14,
                format: [0x00, 0x02, 0x13, 0x14][self.next(4) as usize],
                size: 6 | 6 << 4 | 1 << 8 | self.next(4) << 9,
                clamp,
                texa: 0x80_40,
                fogcol: 0x20_40_60,
                filter,
                lod: self.next(64),
                mips: [0x2400 | 1 << 14; 6],
                ..Look::default()
            }
        }
    }

    /// Fills the memory, then draws shapes that need what `may` says.
    fn scene(may: u32, buffers: usize, shapes: &[Shape]) -> Scene {
        let mut chance = Chance(u64::from(may) + 1);
        let upload = Upload {
            blocks: (0..0x4000).collect(),
            words: (0..0x4000 * 64).map(|_| chance.next(u32::MAX)).collect(),
            ..Upload::default()
        };
        let target = Target {
            width: 4,
            format: [0, 1, 2][buffers % 3],
            depth: 128,
            depth_format: [0x30, 0x31, 0x3A][buffers / 3 % 3],
            depth_written: true,
            depth_used: true,
            ..Target::default()
        };
        let mut scene = Scene {
            palettes: (0..256).map(|_| chance.next(u32::MAX)).collect(),
            ..Scene::default()
        };
        let mut pass = Pass {
            target,
            ..Pass::default()
        };
        for look in 0..6 {
            scene.looks.push(chance.look(may));
            pass.runs.push(Run {
                shape: shapes[look as usize % shapes.len()],
                look,
                first: scene.corners.len() as u32,
                count: 6,
                scissor: [0, 0, 255, 255],
            });
            let texel_for_pixel = look % 2 == 0;
            scene.corners.extend((0..18).map(|_| {
                let corner = chance.corner();
                if !texel_for_pixel {
                    return corner;
                }
                // Here the smallest difference in rounding takes another texel.
                Corner {
                    s: corner.x as f32 / 1024.0,
                    t: corner.y as f32 / 1024.0,
                    q: 1.0,
                    ..corner
                }
            }));
        }
        scene.work = vec![Work::Upload(upload), Work::Pass(pass)];
        scene
    }

    /// Every program draws exactly what the one for everything draws, or a picture would
    /// depend on how fast programs are made.
    #[test]
    fn programs_for_less_draw_the_same() {
        let Ok(mut gpu) = Gpu::new() else {
            return;
        };
        let mut all = Pages::default();
        (0..512).for_each(|page| all.add(page));
        let every = [Shape::Triangle, Shape::Sprite, Shape::Line];
        let looks = [
            0, 1, 2, 9, 66, 67, 83, 91, 130, 258, 283, 341, 347, 454, 511,
        ];
        for (i, may) in looks.into_iter().enumerate() {
            for shapes in [&every[..1], &every[1..2], &every[..]] {
                gpu.draw(scene(may, i, shapes));
                let first = gpu.read(&all);
                gpu.programs.wait();
                gpu.draw(scene(may, i, shapes));
                assert!(gpu.read(&all) == first, "{may} {shapes:?}");
            }
        }
        assert!(gpu.programs.less_used() >= 30);
    }

    impl super::Programs {
        fn wait(&mut self) {
            while self.known.values().any(Option::is_none) {
                let (kind, program) = self.maker.as_ref().unwrap().made.recv().unwrap();
                self.known.insert(kind, Some(program));
            }
        }

        fn less_used(&self) -> usize {
            let less = |kind: &&super::Kind| **kind != kind.for_everything();
            self.known.keys().filter(less).count()
        }
    }
}
