//! How shapes look: the registers that count, put together for the shader.

use super::clut::few_colours;
use super::memory::{format_of, Pages, CT24, Z24};
use super::registers::bits;
use super::scene::{Look, Pass, Target};
use super::Gs;

/// Bits of `Look::flags` beyond those of PRIM.
pub mod flag {
    pub const CLAMPED: u32 = 1 << 16;
    pub const ALPHA_PER_PIXEL: u32 = 1 << 17;
    pub const DITHERED: u32 = 1 << 18;
    pub const ALPHA_SET: u32 = 1 << 19;
    pub const DEPTH_KEPT: u32 = 1 << 20;
}

/// What the colours of a texture depend on.
pub(super) type PaletteKey = (u64, u64, u64);

const TEXTURED: u32 = 1 << 4;

impl Gs {
    /// Makes the look for the shapes to come, and a pass if none is open for it.
    pub(super) fn prepare(&mut self) {
        let attributes = self.attributes();
        let context = self.reg.context[attributes as usize >> 9 & 1];
        if self.low.draws_to(bits(context.frame, 0, 9)) {
            self.close();
            self.look_changed = false;
            return;
        }
        let (frame, zbuf, test) = (context.frame, context.zbuf, context.test as u32);
        let mask = (frame >> 32) as u32;
        let depth_test = test >> 16 & 1 != 0 && test >> 17 & 3 != 1;
        let kept = bits(zbuf, 32, 1) != 0;
        let target = Target {
            frame: bits(frame, 0, 9),
            width: bits(frame, 16, 6),
            format: format_of(bits(frame, 24, 6)),
            depth: bits(zbuf, 0, 9),
            depth_format: format_of(bits(zbuf, 24, 4) | 0x30),
            depth_written: !kept,
            depth_used: depth_test || !kept,
        };
        let textured = attributes & TEXTURED != 0;
        let read = if textured {
            self.texture_pages(&context)
        } else {
            Pages::default()
        };
        let same = |pass: &Pass| {
            let old = &pass.target;
            // A pass that does not use the depth buffer takes over any.
            let depth = (old.depth, old.depth_format) == (target.depth, target.depth_format)
                || !old.depth_used
                || !target.depth_used;
            (old.frame, old.width, old.format) == (target.frame, target.width, target.format)
                && depth
        };
        let mut fits = self.open.as_ref().is_some_and(same);
        if let (Some(pass), true) = (&mut self.open, fits && target.depth_used) {
            let old = pass.target;
            pass.target.depth = target.depth;
            pass.target.depth_format = target.depth_format;
            pass.target.depth_used = true;
            pass.target.depth_written |= target.depth_written;
            if pass.target.depth_written && !old.depth_written {
                // Everything drawn to so far may now be written in the depth buffer too.
                let written = self.pages_of(self.touched.area);
                if written.meets(&self.touched.read) {
                    fits = false;
                    if let Some(pass) = &mut self.open {
                        pass.target = old;
                    }
                } else {
                    self.touched.written.join(&written);
                }
            }
        }
        if !fits || read.meets(&self.touched.written) {
            self.close();
            self.touched = Default::default();
            self.open = Some(Pass {
                target,
                runs: Vec::new(),
                own: Pages::default(),
            });
        }
        self.touched.read.join(&read);
        self.look_changed = false;

        let reg = &self.reg;
        let mut flags = attributes & 0x7F8;
        let mut set = |bit: u32, on: bool| flags |= if on { bit } else { 0 };
        set(flag::CLAMPED, reg.colclamp & 1 != 0);
        set(flag::ALPHA_PER_PIXEL, reg.pabe & 1 != 0);
        set(flag::DITHERED, reg.dthe & 1 != 0);
        set(flag::ALPHA_SET, context.fba & 1 != 0);
        set(flag::DEPTH_KEPT, kept);
        let mut look = Look {
            flags,
            test,
            alpha: context.alpha as u32 & 0xFF,
            fix: bits(context.alpha, 32, 8),
            mask: if target.format & 0xF == CT24 || target.format == Z24 {
                mask | 0xFF00_0000
            } else {
                mask
            },
            dimx: [reg.dimx as u32, (reg.dimx >> 32) as u32],
            ..Look::default()
        };
        if textured {
            let (tex0, tex1) = (context.tex0, context.tex1);
            look.texture = bits(tex0, 0, 20);
            look.format = format_of(bits(tex0, 20, 6));
            look.size = bits(tex0, 26, 4).min(10)
                | bits(tex0, 30, 4).min(10) << 4
                | bits(tex0, 34, 1) << 8
                | bits(tex0, 35, 2) << 9;
            look.clamp = [context.clamp as u32, (context.clamp >> 32) as u32];
            look.texa =
                bits(reg.texa, 0, 8) | bits(reg.texa, 32, 8) << 8 | bits(reg.texa, 15, 1) << 16;
            look.filter = tex1 as u32 & 0x18_03FF;
            look.lod = (bits(tex1, 32, 12) << 20) as i32 as u32 >> 20;
            let [a, b] = context.mips;
            look.mips = [
                bits(a, 0, 20),
                bits(a, 20, 20),
                bits(a, 40, 20),
                bits(b, 0, 20),
                bits(b, 20, 20),
                bits(b, 40, 20),
            ];
            look.palette = self.palette(tex0);
        }
        look.fogcol = self.reg.fogcol as u32 & 0xFF_FFFF;
        if self.scene.looks.last() != Some(&look) {
            self.scene.looks.push(look);
        }
    }

    /// Where the colours of a texture are among those of the scene.
    fn palette(&mut self, tex0: u64) -> u32 {
        if few_colours(format_of(bits(tex0, 20, 6))).is_none() {
            return 0;
        }
        const COLOURS: u64 = 0x1FFF << 51 | 0x3F << 20;
        let key = (
            tex0 & COLOURS & !(7 << 61),
            self.reg.texa,
            self.clut_version,
        );
        if let Some((known, at)) = self.palette_known {
            if known == key {
                return at;
            }
        }
        let mut colours = std::mem::take(&mut self.scene.palettes);
        let at = colours.len() as u32;
        self.colours(tex0, &mut colours);
        self.scene.palettes = colours;
        self.counts.palettes += 1;
        self.palette_known = Some((key, at));
        at
    }

    fn texture_pages(&self, context: &super::registers::Context) -> Pages {
        let tex0 = context.tex0;
        let (mut left, mut top) = (0, 0);
        let mut right = 1 << bits(tex0, 26, 4).min(10);
        let mut bottom = 1 << bits(tex0, 30, 4).min(10);
        let clamp = context.clamp;
        if bits(clamp, 0, 2) == 2 {
            left = bits(clamp, 4, 10);
            right = bits(clamp, 14, 10) + 1;
        }
        if bits(clamp, 2, 2) == 2 {
            top = bits(clamp, 24, 10);
            bottom = bits(clamp, 34, 10) + 1;
        }
        let format = format_of(bits(tex0, 20, 6));
        let mut pages = Pages::of(
            format,
            bits(tex0, 0, 14),
            bits(tex0, 14, 6),
            [left, top, right, bottom],
        );
        let tex1 = context.tex1;
        if bits(tex1, 6, 3) >= 2 {
            let [a, b] = context.mips;
            let levels = [(a, 0), (a, 20), (a, 40), (b, 0), (b, 20), (b, 40)];
            for (i, (word, at)) in levels.iter().enumerate().take(bits(tex1, 2, 3) as usize) {
                let area = [0, 0, (right >> (i + 1)).max(1), (bottom >> (i + 1)).max(1)];
                pages.join(&Pages::of(
                    format,
                    bits(*word, *at, 14),
                    bits(*word, at + 14, 6),
                    area,
                ));
            }
        }
        pages
    }
}
