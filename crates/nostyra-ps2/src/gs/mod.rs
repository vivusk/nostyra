//! The graphics chip, up to where the graphics card takes over. Registers and corners
//! come in, scenes go out; what programs themselves put into the chip's memory is kept
//! here as well, as they may ask for it.

pub mod bins;
mod clut;
pub mod gpu;
mod kick;
mod look;
pub mod low;
pub mod memory;
mod programs;
mod reading;
pub mod registers;
pub mod scene;
pub mod shader;
pub mod show;
mod transfer;

use memory::{Pages, BLOCKS, WORDS};
use registers::{csr, number, Privileged, Registers};
use scene::{Corner, Counts, Pass, Scene, Touched, Work};
use transfer::Transfer;

/// The graphics card, wherever it runs.
pub trait Chip {
    /// Takes everything there is to draw.
    fn draw(&mut self, scene: Scene);
    /// Brings some pages of the chip's memory, one behind the other, after everything drawn
    /// so far. None if it cannot be waited for; then it can be asked.
    fn read(&mut self, pages: &Pages) -> Option<Vec<u8>>;
    fn ask(&mut self, pages: &Pages);
    /// Whatever it was asked for is not wanted any more.
    fn forget(&mut self) {}
    /// Pages that it was asked for, once they are there; without data if that failed.
    fn answer(&mut self) -> Option<(Pages, Option<Vec<u8>>)>;
}

pub struct Gs {
    pub reg: Registers,
    pub private: Privileged,
    /// The chip's memory, as far as programs filled it themselves.
    pub memory: Vec<u32>,
    /// Blocks that the graphics card has drawn to since: `memory` is out of date there.
    pub(crate) stale: Vec<u64>,
    /// Pages that the graphics card was asked for and has not drawn to since.
    asked: Pages,
    clut: Vec<u16>,
    clut_bases: [u32; 2],
    /// Goes up when the colours change.
    clut_version: u64,
    transfer: Transfer,
    /// Where each block is in the list of the transfer, if it is there.
    transfer_places: Vec<u16>,
    /// What a program reads back from the chip.
    outgoing: Vec<u8>,
    /// Answers that the graphics card has yet to give.
    unanswered: u32,
    /// A picture that goes to `outgoing` when the graphics card has answered.
    fetch: Option<transfer::Fetch>,

    corners: [Corner; 3],
    waiting: usize,
    /// q of the texture coordinates, which only counts with the next colour.
    pub(crate) next_q: f32,

    pub scene: Scene,
    open: Option<Pass>,
    touched: Touched,
    /// Pages of the last upload at the end of `scene.work`.
    uploaded: Pages,
    look_changed: bool,
    palette_known: Option<(look::PaletteKey, u32)>,
    pub chip: Option<Box<dyn Chip + Send>>,
    pub counts: Counts,
    pub low: low::Low,
    /// A program asked for an interrupt.
    pub interrupt: bool,
}

// Everything is handed over and brought back before a state is made, see `gather`: then
// nothing is on its way, and `memory` is all there is.
kept!(Gs {
    reg, private, memory, clut, clut_bases, transfer, outgoing, corners, waiting, next_q, interrupt
} but stale, asked, unanswered, fetch, clut_version, transfer_places, scene, open, touched, uploaded, look_changed,
    palette_known, chip, counts, low);

impl Default for Gs {
    fn default() -> Self {
        Self::new()
    }
}

impl Gs {
    pub fn new() -> Self {
        Self {
            reg: Registers {
                prmodecont: 1,
                colclamp: 1,
                ..Registers::default()
            },
            private: Privileged {
                imr: 0x7F00,
                ..Privileged::default()
            },
            memory: vec![0; WORDS],
            stale: vec![0; BLOCKS as usize / 64],
            asked: Pages::default(),
            clut: vec![0; 512],
            clut_bases: [0; 2],
            clut_version: 0,
            transfer: Transfer::default(),
            transfer_places: vec![0; BLOCKS as usize],
            outgoing: Vec::new(),
            unanswered: 0,
            fetch: None,
            corners: [Corner::default(); 3],
            waiting: 0,
            next_q: 1.0,
            scene: Scene::default(),
            open: None,
            touched: Touched::default(),
            uploaded: Pages::default(),
            look_changed: true,
            palette_known: None,
            chip: None,
            counts: Counts::default(),
            low: low::Low::default(),
            interrupt: false,
        }
    }

    /// Writes one of the chip's registers.
    pub fn write(&mut self, register: u8, value: u64) {
        let reg = &mut self.reg;
        let context = &mut reg.context[register as usize & 1];
        let place = match register {
            number::PRIM => {
                self.waiting = 0;
                if reg.prim != value {
                    reg.prim = value;
                    self.look_changed = true;
                }
                return;
            }
            number::RGBAQ => {
                reg.rgbaq = value;
                return;
            }
            number::ST => {
                reg.st = value;
                return;
            }
            number::UV => {
                reg.uv = value;
                return;
            }
            number::XYZF2 | number::XYZF3 => {
                reg.fog = value >> 56 << 56;
                let [x, y] = [value as u32 & 0xFFFF, value as u32 >> 16];
                return self.corner(
                    x,
                    y,
                    (value >> 32) as u32 & 0xFF_FFFF,
                    register == number::XYZF2,
                );
            }
            number::XYZ2 | number::XYZ3 => {
                let [x, y] = [value as u32 & 0xFFFF, value as u32 >> 16];
                return self.corner(x, y, (value >> 32) as u32, register == number::XYZ2);
            }
            number::FOG => {
                reg.fog = value;
                return;
            }
            number::HWREG => return self.receive(&value.to_le_bytes()),
            0x06 | 0x07 => {
                context.tex0 = value;
                self.look_changed = true;
                return self.load_colours(value);
            }
            0x16 | 0x17 => {
                const KEPT: u64 = 0x0000_001F_FC0F_FFFF;
                context.tex0 = context.tex0 & KEPT | value & !KEPT;
                self.look_changed = true;
                return self.load_colours(value);
            }
            0x08 | 0x09 => &mut context.clamp,
            0x14 | 0x15 => &mut context.tex1,
            0x18 | 0x19 => {
                context.offset = value;
                return;
            }
            0x34 | 0x35 => &mut context.mips[0],
            0x36 | 0x37 => &mut context.mips[1],
            0x40 | 0x41 => &mut context.scissor,
            0x42 | 0x43 => &mut context.alpha,
            0x47 | 0x48 => &mut reg.context[register as usize - 0x47].test,
            0x4A | 0x4B => &mut context.fba,
            0x4C | 0x4D => &mut context.frame,
            0x4E | 0x4F => &mut context.zbuf,
            0x1A => &mut reg.prmodecont,
            0x1B => &mut reg.prmode,
            0x1C => &mut reg.texclut,
            0x22 => &mut reg.scanmsk,
            0x3B => &mut reg.texa,
            0x3D => &mut reg.fogcol,
            0x44 => &mut reg.dimx,
            0x45 => &mut reg.dthe,
            0x46 => &mut reg.colclamp,
            0x49 => &mut reg.pabe,
            0x50 => {
                reg.bitbltbuf = value;
                return;
            }
            0x51 => {
                reg.trxpos = value;
                return;
            }
            0x52 => {
                reg.trxreg = value;
                return;
            }
            0x53 => {
                reg.trxdir = value;
                return self.start_transfer();
            }
            0x60 => {
                let mask = value >> 32;
                let old = self.private.siglblid;
                self.private.siglblid = old & !mask | value & mask;
                return self.ask(csr::SIGNAL);
            }
            0x61 => return self.ask(csr::FINISH),
            0x62 => {
                let mask = value >> 32;
                let old = self.private.siglblid;
                self.private.siglblid = old & !(mask << 32) | (value & mask) << 32;
                return;
            }
            _ => return,
        };
        if *place != value {
            *place = value;
            self.look_changed = true;
        }
    }

    /// Whether this may have come out of a program: see `state`.
    pub fn is_possible(&self) -> bool {
        self.memory.len() == WORDS
            && self.clut.len() == 512
            && self.waiting <= 2
            && self.transfer.is_possible()
    }

    /// Raises one of the bits of the status register; the mask decides on the interrupt.
    pub fn ask(&mut self, bit: u64) {
        self.private.csr |= bit;
        if self.private.imr >> 8 & bit == 0 {
            self.interrupt = true;
        }
    }

    /// Ends the pass in the making.
    pub(crate) fn close(&mut self) {
        let Some(mut pass) = self.open.take() else {
            return;
        };
        self.look_changed = true;
        if pass.runs.is_empty() {
            return;
        }
        for page in 0..memory::PAGES as u32 {
            if self.touched.written.has(page) {
                self.stale[page as usize / 2] |= 0xFFFF_FFFF << (page % 2 * 32);
            }
        }
        self.asked.remove(&self.touched.written);
        // It reads nothing but the copy then, so that has to have everything.
        if self.touched.read.meets(&self.touched.written) {
            pass.own = self.touched.read;
        }
        self.counts.passes += 1;
        self.scene.work.push(Work::Pass(pass));
        self.uploaded = Pages::default();
        self.touched = Touched::default();
    }

    /// Hands over everything so far.
    pub fn flush(&mut self) {
        self.close();
        self.uploaded = Pages::default();
        self.palette_known = None;
        let scene = std::mem::take(&mut self.scene);
        if let (Some(chip), false) = (&mut self.chip, scene.work.is_empty()) {
            chip.draw(scene);
        }
    }

    pub(crate) fn is_stale(&self, block: u32) -> bool {
        let block = (block & (BLOCKS - 1)) as usize;
        self.stale[block / 64] >> (block % 64) & 1 != 0
    }

    pub(crate) fn made_fresh(&mut self, block: u32) {
        let block = (block & (BLOCKS - 1)) as usize;
        self.stale[block / 64] &= !(1 << (block % 64));
    }
}
