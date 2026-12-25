//! The RDP: its registers, the stream of commands and the settings they change.
//!
//! Commands are carried out as soon as they arrive, because the picture has to be in RAM
//! when the game looks at it. The time they would take is added up for the interrupt at the
//! end of the list.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::console::{interrupt, Console, Event, NEVER};
use crate::memory::Ram;
use crate::profile::Unit;
use crate::rdp_combine::{Combiner, Constants};
use crate::rdp_modes::Modes;
use crate::rdp_pixel::Batch;
use crate::rdp_texture::{Textures, Tile};
use crate::save_state::fields;

/// Words of the longest command, a triangle with everything.
const LONGEST: usize = 22;

mod dpc_status {
    pub const FROM_DMEM: u32 = 1;
    pub const FROZEN: u32 = 1 << 1;
    pub const PIPE_BUSY: u32 = 1 << 5;
    pub const COMMAND_BUSY: u32 = 1 << 6;
    pub const READY: u32 = 1 << 7;
}
use dpc_status::*;

/// A picture in RAM: where, how wide and with how many bits per pixel (as 4 << size).
#[derive(Clone, Copy, Default)]
pub struct Image {
    pub address: u32,
    pub width: u32,
    pub size: u32,
}

impl Image {
    fn from_command(word: u64) -> Self {
        Self {
            address: word as u32 & 0x00FF_FFFF,
            width: (word >> 32 & 0x3FF) as u32 + 1,
            size: (word >> 51 & 3) as u32,
        }
    }
}

/// Borders in quarters of a pixel.
#[derive(Clone, Copy, Default)]
pub struct Scissor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub interlaced: bool,
    pub odd: bool,
}

pub struct Rdp {
    start: u32,
    end: u32,
    current: u32,
    status: u32,
    /// The beginning of a command whose rest has not arrived yet.
    waiting: [u64; LONGEST],
    waiting_length: usize,
    /// When it is done with all commands so far.
    busy_until: u64,
    /// Work since the last look, in cycles of the RCP.
    pub work: u64,

    pub image: Image,
    pub depth_address: u32,
    pub texture_image: Image,
    pub scissor: Scissor,
    pub fill_colour: u32,
    pub depth: i32,
    pub depth_slope: u32,
    pub modes: Modes,
    pub combiner: Combiner,
    pub constants: Constants,
    pub textures: Textures,
    pub noise: u32,
    /// Pixels and shapes drawn since the last look, for measurements.
    pub drawn: (u64, u64),
    pub(crate) batch: Box<Batch>,
}

impl Rdp {
    pub fn new() -> Self {
        Self {
            start: 0,
            end: 0,
            current: 0,
            status: READY,
            waiting: [0; LONGEST],
            waiting_length: 0,
            busy_until: 0,
            work: 0,
            image: Image::default(),
            depth_address: 0,
            texture_image: Image::default(),
            scissor: Scissor::default(),
            fill_colour: 0,
            depth: 0,
            depth_slope: 1,
            modes: Modes::new(0),
            combiner: Combiner::new(0),
            constants: Constants::new(),
            textures: Textures::new(),
            noise: 1,
            drawn: (0, 0),
            batch: Box::new(Batch::new()),
        }
    }

    /// Carries a whole command out. Says whether it was the last one of a list.
    fn command(&mut self, words: &[u64; LONGEST], ram: &mut Ram) -> bool {
        let word = words[0];
        let low = word as u32;
        let high = (word >> 32) as u32;
        self.work += 1;
        match high >> 24 & 0x3F {
            code @ 0x08..=0x0F => self.triangle(code, words, ram),
            code @ (0x24 | 0x25) => self.texture_rectangle(word, words[1], code == 0x25, ram),
            0x26 => self.work += 25,
            0x27 => self.work += 50,
            0x28 => self.work += 33,
            0x29 => return true,
            0x2A => {
                self.constants.set_key(1, low >> 24, low >> 16);
                self.constants.set_key(2, low >> 8, low);
            }
            0x2B => self.constants.set_key(0, low >> 8, low),
            0x2C => self.constants.set_convert(low >> 9 & 0x1FF, low & 0x1FF),
            0x2D => {
                self.scissor = Scissor {
                    left: (high >> 12 & 0xFFF) as i32,
                    top: (high & 0xFFF) as i32,
                    right: (low >> 12 & 0xFFF) as i32,
                    bottom: (low & 0xFFF) as i32,
                    interlaced: low >> 25 & 1 != 0,
                    odd: low >> 24 & 1 != 0,
                }
            }
            0x2E => {
                self.depth = ((low >> 16 & 0x7FFF) << 3) as i32;
                self.depth_slope = low & 0xFFFF;
            }
            0x2F => {
                self.modes = Modes::new(word);
                self.textures
                    .set_palettes(word >> 47 & 1 != 0, word >> 46 & 1 != 0);
            }
            0x30 => {
                self.textures.load_palette(word, &self.texture_image, ram);
                self.work += u64::from((low >> 12 & 0xFFF).saturating_sub(high >> 12 & 0xFFF)) / 4;
            }
            0x32 => self.textures.set_size(word),
            0x33 => {
                self.work += self.textures.load_block(word, &self.texture_image, ram);
            }
            0x34 => {
                self.work += self.textures.load_tile(word, &self.texture_image, ram);
            }
            0x35 => self
                .textures
                .set_tile((low >> 24 & 7) as usize, Tile::from_command(word)),
            0x36 => self.fill_rectangle(word, ram),
            0x37 => self.fill_colour = low,
            0x38 => self.constants.set_fog(low),
            0x39 => self.constants.set_blend(low),
            0x3A => self.constants.set_primitive(low, high & 0xFF),
            0x3B => self.constants.set_environment(low),
            0x3C => self.combiner = Combiner::new(word),
            0x3D => self.texture_image = Image::from_command(word),
            0x3E => self.depth_address = low & 0x00FF_FFFF,
            0x3F => self.image = Image::from_command(word),
            _ => {}
        }
        false
    }
}

nostyra_core_kit::state_fields!(Image: address, width, size);
nostyra_core_kit::state_fields!(Scissor: left, top, right, bottom, interlaced, odd);

impl StateItem for Rdp {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        let mut waiting_length = self.waiting_length as u32;
        codec.field("waiting length", &mut waiting_length);
        self.waiting_length = (waiting_length as usize).min(LONGEST - 1);
        fields!(codec, self, start, end, current, status, waiting, busy_until);
        fields!(
            codec,
            self,
            image,
            depth_address,
            texture_image,
            scissor,
            fill_colour
        );
        fields!(codec, self, depth, depth_slope, constants, textures, noise);
        let (mut modes, mut combiner) = (self.modes.raw, self.combiner.raw);
        codec.field("modes", &mut modes);
        codec.field("combiner", &mut combiner);
        if codec.is_loading() {
            self.modes = Modes::new(modes);
            self.combiner = Combiner::new(combiner);
        }
    }
}

/// Words of a command, by its first one.
fn length(word: u64) -> usize {
    match word >> 56 & 0x3F {
        code @ 0x08..=0x0F => {
            let has = |bit: u64| usize::from(code >> bit & 1 != 0);
            4 + 8 * has(2) + 8 * has(1) + 2 * has(0)
        }
        0x24 | 0x25 => 2,
        _ => 1,
    }
}

impl Console {
    fn run_rdp(&mut self, now: u64) {
        if self.rdp.status & FROZEN != 0 {
            return;
        }
        self.profile.enter(Unit::Rdp);
        let from_dmem = self.rdp.status & FROM_DMEM != 0;
        while self.rdp.current < self.rdp.end {
            let at = self.rdp.current;
            self.rdp.current += 8;
            let word = if from_dmem {
                let high = self.rsp.read_memory(at & 0xFF8);
                u64::from(high) << 32 | u64::from(self.rsp.read_memory(at & 0xFF8 | 4))
            } else {
                self.ram.read64(at)
            };
            let count = self.rdp.waiting_length;
            self.rdp.waiting[count] = word;
            self.rdp.waiting_length = count + 1;
            if count + 1 < length(self.rdp.waiting[0]) {
                continue;
            }
            self.rdp.waiting_length = 0;
            let words = self.rdp.waiting;
            if self.rdp.command(&words, &mut self.ram) {
                self.finish_rdp_work(now);
                self.schedule(Event::Dp, self.rdp.busy_until);
            }
        }
        self.finish_rdp_work(now);
        self.profile
            .count_drawn(std::mem::take(&mut self.rdp.drawn));
        self.profile.leave();
    }

    fn finish_rdp_work(&mut self, now: u64) {
        // 62.5 MHz against the 93.75 MHz of the CPU.
        let work = std::mem::take(&mut self.rdp.work) * 3 / 2;
        self.rdp.busy_until = self.rdp.busy_until.max(now) + work;
        self.profile.count_rdp_cycles(work);
        if self.times[Event::Dp as usize] != NEVER {
            self.schedule(Event::Dp, self.rdp.busy_until);
        }
    }

    pub(crate) fn read_dpc(&mut self, register: u32, now: u64) -> u32 {
        match register {
            0 => self.rdp.start,
            1 => self.rdp.end,
            2 => self.rdp.current,
            3 if self.rdp.busy_until > now => self.rdp.status | PIPE_BUSY | COMMAND_BUSY,
            3 => self.rdp.status,
            4 => (now * 2 / 3) as u32 & 0x00FF_FFFF,
            _ => 0,
        }
    }

    pub(crate) fn write_dpc(&mut self, register: u32, value: u32, now: u64) {
        match register {
            0 => {
                self.rdp.start = value & 0x00FF_FFF8;
                self.rdp.current = self.rdp.start;
                self.rdp.end = self.rdp.start;
            }
            1 => {
                self.rdp.end = value & 0x00FF_FFF8;
                self.run_rdp(now);
            }
            3 => {
                for (off, bit) in [(0, FROM_DMEM), (2, FROZEN)] {
                    match value >> off & 3 {
                        1 => self.rdp.status &= !bit,
                        2 => self.rdp.status |= bit,
                        _ => {}
                    }
                }
                if value & 1 << 2 != 0 {
                    self.run_rdp(now);
                }
            }
            _ => {}
        }
    }

    /// The game has dealt with the interrupt of the RDP.
    pub(crate) fn clear_dp_interrupt(&mut self) {
        self.mi_interrupts &= !interrupt::DP;
        self.next_event = 0;
    }
}
