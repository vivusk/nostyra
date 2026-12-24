//! What the CPU sees of the PPU: eight registers. `at` is always the dot of the access; the
//! console has advanced the PPU to it, except before reading the status, which would cut
//! the picture into pieces for games that wait for a flag.

use crate::ppu::*;
use crate::ppu_sprites::Fetched;

/// When something about the flags changes.
enum Hit {
    At(i32),
    Never,
    /// The line is half drawn, or the board interferes: only drawing it tells.
    Unknown,
    /// As above, but not at this dot or earlier.
    After(i32),
}

impl Ppu {
    pub fn read_status(&mut self, at: i32) -> u8 {
        // Far enough to have the flags of the last frame cleared.
        self.advance(at.min(self.pre_render + 2));
        if at == self.vblank_at {
            // Reading the flag in the very moment it goes up keeps it down.
            self.suppress_vblank = true;
        }
        let hit = self.sprite_hit || self.hits_before(at);
        let overflow = self.sprite_overflow || self.overflows_before(at);
        let flags = u8::from(self.vblank) << 7 | u8::from(hit) << 6 | u8::from(overflow) << 5;
        self.bus = flags | self.bus & 0x1F;
        self.vblank = false;
        self.second_write = false;
        self.bus
    }

    fn hits_before(&mut self, at: i32) -> bool {
        if at <= self.pre_render || self.mask & RENDERING != RENDERING {
            return false;
        }
        match self.next_hit() {
            Hit::At(dot) => at > dot,
            Hit::Never => false,
            Hit::After(dot) if at <= dot => false,
            Hit::Unknown | Hit::After(_) => {
                // The console has been there already if that can happen.
                let shortened = self.advance(at);
                debug_assert!(!shortened);
                self.sprite_hit
            }
        }
    }

    fn overflows_before(&mut self, at: i32) -> bool {
        at > self.pre_render && self.rendering() && self.next_overflow().is_some_and(|dot| dot < at)
    }

    /// The first dot after `at` at which the status may read differently.
    pub fn status_changes_after(&mut self, at: i32) -> i32 {
        let mut next = match at {
            at if at <= self.vblank_at => return self.vblank_at,
            _ if at < self.pre_render + 2 => return self.pre_render + 2,
            _ => self.frame_dots,
        };
        if !self.rendering() {
            return next;
        }
        if !self.sprite_hit && self.mask & RENDERING == RENDERING {
            match self.next_hit() {
                Hit::At(dot) if dot >= at => next = next.min(dot + 1),
                Hit::Unknown => return at + 1,
                Hit::After(dot) => next = next.min(dot.max(at) + 1),
                _ => {}
            }
        }
        if self.sprite_overflow {
            return next;
        }
        match self.next_overflow() {
            Some(dot) if dot >= at => next.min(dot + 1),
            _ => next,
        }
    }

    fn next_hit(&mut self) -> Hit {
        const NEVER: i32 = i32::MAX;
        let known = |dot| {
            if dot == NEVER {
                Hit::Never
            } else {
                Hit::At(dot)
            }
        };
        if let Some(dot) = self.next_hit {
            return known(dot);
        }
        let hit = self.find_hit();
        match hit {
            Hit::At(dot) => self.next_hit = Some(dot),
            Hit::Never => self.next_hit = Some(NEVER),
            Hit::Unknown | Hit::After(_) => {}
        }
        hit
    }

    fn find_hit(&self) -> Hit {
        let height = if self.control & TALL_SPRITES != 0 {
            16
        } else {
            8
        };
        let top = i32::from(self.oam[0]) + 1;
        let bottom = (top + height).min(HEIGHT as i32);
        let line = (self.line_start - self.pre_render) / LINE - 1;
        // The next line to be drawn from its start, and where it starts.
        let dot = self.pos - self.line_start;
        let (first, v) = match dot {
            // Which tiles there are only shows when they are fetched.
            _ if !self.source.simple() => {
                return match line {
                    _ if self.sprites.zero => Hit::Unknown,
                    _ if line >= bottom => Hit::Never,
                    _ => Hit::After(self.pre_render + (line.max(top - 1) + 1) * LINE),
                };
            }
            _ if self.pos <= self.pre_render + 280 => (0, self.t),
            0 | 337.. => match self.line_v {
                Some(v) => (line + i32::from(self.pos != self.line_start), v),
                None => return Hit::Unknown,
            },
            1..257 if (top..bottom).contains(&line) => return Hit::Unknown,
            1..257 => (line + 1, copy_x(step_y(self.v), self.t)),
            257 => (line + 1, copy_x(self.v, self.t)),
            258..=321 if line >= 0 => (line + 1, self.v),
            _ => return Hit::Unknown,
        };
        let from = first.max(top);
        let mut v = (first..from).fold(v, |v, _| step_y(v));
        // From dot 257 on the PPU has chosen the sprites of the next line, and fetches them.
        let chosen = self.pos > self.pre_render + 280 && !(1..=257).contains(&dot);
        for line in from..bottom {
            let sprite = match self.sprites.slots[0] {
                _ if !chosen || line != first => self.sprite_zero(line as usize),
                _ if !self.sprites.zero => Fetched::default(),
                fetched if self.sprites.fetched > 0 => fetched,
                _ => self.sprite_zero(line as usize),
            };
            if let Some(column) = self.hit_column(sprite, |x| self.background_shape(v, x)) {
                let start = self.pre_render + (line + 1) * LINE;
                return Hit::At(start + i32::from(column) + 1);
            }
            v = step_y(v);
        }
        Hit::Never
    }

    /// Reads a register other than the status.
    pub fn read_register(&mut self, register: u16) -> u8 {
        match register & 7 {
            4 => self.bus = self.read_oam(),
            7 => self.bus = self.read_data(),
            _ => {}
        }
        self.bus
    }

    fn read_oam(&self) -> u8 {
        // While the PPU clears its list of sprites for the next line, it reads as empty.
        let clearing = (1..=64).contains(&(self.pos - self.line_start));
        if clearing && self.rendering() && self.pos >= self.pre_render + LINE {
            return 0xFF;
        }
        self.oam[usize::from(self.oam_address)]
    }

    fn read_data(&mut self) -> u8 {
        self.before_change();
        let address = self.v & 0x3FFF;
        let behind = self.byte(self.offset(if address >= 0x3F00 {
            address & 0x2FFF
        } else {
            address
        }));
        let value = if address >= 0x3F00 {
            let grey = if self.mask & GREY != 0 { 0x30 } else { 0x3F };
            self.palette[palette_entry(address)] & grey | self.bus & 0xC0
        } else {
            self.read_buffer
        };
        self.read_buffer = behind;
        self.step_address();
        value
    }

    pub fn write_register(&mut self, register: u16, value: u8) {
        self.bus = value;
        match register & 7 {
            0 => {
                self.before_change();
                self.control = value;
                self.rises.plan_again();
                self.t = self.t & !0x0C00 | u16::from(value & 3) << 10;
            }
            1 if self.mask != value => {
                self.before_change();
                let colors = (self.mask ^ value) & (0xE0 | GREY) != 0;
                self.mask = value;
                self.rises.plan_again();
                if colors {
                    self.cache.recolor(&self.palette, value);
                }
            }
            3 => self.oam_address = value,
            4 => {
                self.before_change();
                self.write_oam(value);
            }
            5 => self.write_scroll(value),
            6 => self.write_address(value),
            7 => self.write_data(value),
            _ => {}
        }
    }

    /// Bits 2 to 4 of a sprite's attributes do not exist.
    pub fn write_oam(&mut self, value: u8) {
        if self.rendering() && (self.pre_render..self.frame_dots).contains(&self.pos) {
            // The PPU is using the memory: all that happens is that the address goes to
            // the next sprite.
            self.oam_address = self.oam_address.wrapping_add(4);
            return;
        }
        let at = usize::from(self.oam_address);
        let value = if at % 4 == 2 { value & 0xE3 } else { value };
        if self.oam[at] != value {
            self.oam[at] = value;
            self.sprite_rows.invalidate();
            self.rises.plan_again();
        }
        self.oam_address = self.oam_address.wrapping_add(1);
    }

    fn write_scroll(&mut self, value: u8) {
        self.before_change();
        let value16 = u16::from(value);
        if self.second_write {
            self.t = self.t & 0x0C1F | (value16 & 0xF8) << 2 | (value16 & 7) << 12;
        } else {
            self.t = self.t & !0x1F | value16 >> 3;
            self.fine_x = value & 7;
        }
        self.second_write = !self.second_write;
    }

    fn write_address(&mut self, value: u8) {
        self.before_change();
        if self.second_write {
            self.t = self.t & 0xFF00 | u16::from(value);
            let before = std::mem::replace(&mut self.v, self.t);
            self.address_changed(before);
        } else {
            self.t = self.t & 0xFF | u16::from(value & 0x3F) << 8;
        }
        self.second_write = !self.second_write;
    }

    fn write_data(&mut self, value: u8) {
        self.before_change();
        let address = self.v & 0x3FFF;
        if address >= 0x3F00 {
            let entry = palette_entry(address);
            if self.palette[entry] != value & 0x3F {
                self.palette[entry] = value & 0x3F;
                if entry.is_multiple_of(4) {
                    // The first colour of a sprite palette is that of a background palette.
                    self.palette[entry | 0x10] = value & 0x3F;
                }
                self.cache.recolor(&self.palette, self.mask);
            }
        } else {
            self.write_memory(address, value);
        }
        self.step_address();
    }

    fn step_address(&mut self) {
        let before = self.v;
        self.v = if self.rendering() && self.pos >= self.pre_render {
            // The address is in use for fetching tiles: both of its steppers move.
            step_y(step_x(self.v, 1))
        } else {
            let step = if self.control & STEP_DOWN != 0 { 32 } else { 1 };
            (self.v + step) & 0x7FFF
        };
        self.address_changed(before);
    }
}

fn palette_entry(address: u16) -> usize {
    let entry = usize::from(address & 0x1F);
    if entry % 4 == 0 {
        entry & 0xF
    } else {
        entry
    }
}
