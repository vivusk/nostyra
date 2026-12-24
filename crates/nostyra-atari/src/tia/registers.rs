//! What the program writes.

use super::object::{Shape, IDLE};
use super::{Tia, BALL, BLANK, LINE, M0, M1, P0, P1, REFLECT};
use crate::tia::line_bits::{LineBits, WIDTH};

/// Colour clocks until a write shows, counted from the end of the processor's cycle.
mod delay {
    pub const BLANKING: i32 = 1;
    pub const FIELD: i32 = 2;
    pub const GRAPHICS: i32 = 1;
    pub const MOTION: i32 = 2;
    pub const HMOVE: i32 = 6;
    pub const BALL_SIZE: i32 = 1;
    pub const SIZE: i32 = 2;
}

/// The bits of a playfield pixel's quarter: every pixel of the field is four wide.
fn widen(field: u32) -> u128 {
    (0..20).fold(0, |bits, i| {
        bits | (u128::from(field >> i & 1) * 0xF) << (4 * i)
    })
}

impl Tia {
    pub fn write(&mut self, register: u16, value: u8, time: i32) {
        match register & 0x3F {
            0x00 => self.write_vsync(value, time),
            0x01 => {
                let x = self.run_to(time + delay::BLANKING);
                if (self.vblank ^ value) & 2 != 0 {
                    self.compose_before(x);
                }
                self.vblank = value;
                self.screen.blank = value & 2 != 0;
            }
            0x03 => {
                // The line's counter starts again.
                self.run_to(time);
                self.finish_line();
                self.line_start = time + 3;
            }
            0x04 | 0x05 => self.write_size(usize::from(register & 1), value, time),
            0x06..=0x09 => {
                let color = usize::from(register & 0x3F) - 6;
                if self.colors[color] != value & 0xFE {
                    let x = self.run_to(time);
                    if self.screen.wants(self.line) {
                        self.compose_before(x);
                    }
                    self.colors[color] = value & 0xFE;
                }
            }
            0x0A => {
                let x = self.run_to(time);
                self.compose_before(x);
                let old = std::mem::replace(&mut self.control, value);
                // The right half's order is settled when it begins.
                if (old ^ value) & REFLECT != 0 && x <= WIDTH as u32 / 2 {
                    self.reflected = value & REFLECT != 0;
                    self.change_field(x);
                }
                let x = self.run_to(time + delay::BALL_SIZE);
                self.shape_ball(x);
            }
            0x0B | 0x0C => {
                let player = usize::from(register & 0x3F) - 0x0B;
                let x = self.run_to(time + delay::GRAPHICS);
                self.players[player].mirrored = value & 8 != 0;
                self.shape_player(player, x);
            }
            register @ 0x0D..=0x0F => {
                let x = self.run_to(time + delay::FIELD);
                let field = &mut self.field[usize::from(register) - 0x0D];
                if std::mem::replace(field, value) != value {
                    self.change_field(x);
                }
            }
            0x10 => self.reset_object(P0, time),
            0x11 => self.reset_object(P1, time),
            0x12 => self.reset_object(M0, time),
            0x13 => self.reset_object(M1, time),
            0x14 => self.reset_object(BALL, time),
            register @ 0x15..=0x1A => {
                self.run_to(time);
                self.audio.run_to(self.line, self.at);
                self.audio.write(usize::from(register) - 0x15, value);
            }
            0x1B => {
                let x = self.run_to(time + delay::GRAPHICS);
                self.players[0].new = value;
                self.players[1].old = self.players[1].new;
                self.shape_player(0, x);
                self.shape_player(1, x);
            }
            0x1C => {
                let x = self.run_to(time + delay::GRAPHICS);
                self.players[1].new = value;
                self.players[0].old = self.players[0].new;
                self.ball_old = self.ball_new;
                self.shape_player(0, x);
                self.shape_player(1, x);
                self.shape_ball(x);
            }
            register @ (0x1D | 0x1E) => {
                let missile = usize::from(register) - 0x1D;
                let x = self.run_to(time + delay::GRAPHICS);
                self.missiles_on[missile] = value & 2 != 0;
                self.shape_missile(missile, x);
            }
            0x1F => {
                let x = self.run_to(time + delay::GRAPHICS);
                self.ball_new = value & 2 != 0;
                self.shape_ball(x);
            }
            register @ 0x20..=0x24 => {
                // The order here is that of the objects' motion: P0, P1, M0, M1, ball.
                let object = [P0, P1, M0, M1, BALL][usize::from(register) - 0x20];
                let clocks = value >> 4 ^ 8;
                if self.motion.clocks[object] != clocks {
                    self.run_to(time + delay::MOTION);
                    self.motion.clocks[object] = clocks;
                }
            }
            0x25 | 0x26 => {
                let player = usize::from(register & 0x3F) - 0x25;
                let x = self.run_to(time);
                self.players[player].delayed = value & 1 != 0;
                self.shape_player(player, x);
            }
            0x27 => {
                let x = self.run_to(time);
                self.ball_delayed = value & 1 != 0;
                self.shape_ball(x);
            }
            0x28 | 0x29 => {
                let missile = usize::from(register & 1);
                self.write_missile_lock(missile, value & 2 != 0, time);
            }
            0x2A => {
                self.run_to(time + delay::HMOVE);
                self.motion.strobed = self.at > 0 && self.at < BLANK;
                self.motion.start();
            }
            0x2B => {
                self.run_to(time + delay::MOTION);
                self.motion.clocks = [8; 5];
            }
            0x2C => {
                let x = self.run_to(time);
                self.compose_before(x);
                self.collisions = 0;
            }
            _ => {}
        }
    }

    /// Settles what is left of `x` before something changes that all of the line shares.
    fn compose_before(&mut self, x: u32) {
        if self.at >= BLANK {
            self.compose(x);
        }
    }

    fn write_vsync(&mut self, value: u8, time: i32) {
        self.run_to(time);
        let on = value & 2 != 0;
        if on && !self.vsync {
            self.frame_over = true;
        }
        self.vsync = on;
    }

    /// The colour clock at which a frame that is over ends.
    pub fn frame_end(&self) -> i32 {
        self.line_start + LINE
    }

    fn reset_object(&mut self, object: usize, time: i32) {
        let x = self.run_to(time);
        self.objects[object].reset(x, x as i32 - (self.at - BLANK));
    }

    fn write_size(&mut self, player: usize, value: u8, time: i32) {
        let old = std::mem::replace(&mut self.players[player].size, value);
        if old == value {
            return;
        }
        // Which copies start changes at once, how wide they are a little later.
        let x = self.run_to(time);
        let [copies, wide] = [value & 7, old & 7].map(width_of);
        if copies != wide {
            let object = &mut self.objects[[P0, P1][player]];
            let shape = Shape {
                copies: value & 7,
                ..object.shape
            };
            object.reshape(x, shape);
        }
        self.shape_missile(player, x);
        let x = if copies == wide {
            x
        } else {
            self.run_to(time + delay::SIZE)
        };
        self.shape_player(player, x);
    }

    /// RESMP: the missile hides in the middle of its player, and stays there when let go.
    fn write_missile_lock(&mut self, missile: usize, hidden: bool, time: i32) {
        let x = self.run_to(time);
        if std::mem::replace(&mut self.missiles_hidden[missile], hidden) == hidden {
            return;
        }
        if !hidden {
            let player = &mut self.objects[[P0, P1][missile]];
            player.show_until(x);
            // Missiles show one count sooner than players.
            let ahead = WIDTH as u8 - player.shape.middle() - 1;
            let count = ((u32::from(player.place.count) + u32::from(ahead)) % WIDTH as u32) as u8;
            let missile = &mut self.objects[[M0, M1][missile]];
            missile.show_until(x);
            missile.place.count = count;
            missile.place.scan = IDLE;
        }
        self.shape_missile(missile, x);
    }

    fn shape_player(&mut self, index: usize, x: u32) {
        let player = &self.players[index];
        let graphics = if player.delayed {
            player.old
        } else {
            player.new
        };
        // The leftmost pixel is the lowest bit of the shape.
        let bits = if player.mirrored {
            graphics
        } else {
            graphics.reverse_bits()
        };
        let copies = player.size & 7;
        let width = width_of(copies);
        let mut pixels = u64::from(bits);
        if width > 1 {
            pixels = (0..8).fold(0, |pixels, i| {
                let pixel = (pixels_of(bits, i)) * ((1 << width) - 1);
                pixels | pixel << (width * i + 1)
            });
        }
        let shape = Shape {
            pixels,
            // Wide players begin a pixel later.
            length: 8 * width + u8::from(width > 1),
            delay: 5,
            copies,
            width,
        };
        self.objects[[P0, P1][index]].reshape(x, shape);
    }

    fn shape_missile(&mut self, index: usize, x: u32) {
        let size = self.players[index].size;
        let shows = self.missiles_on[index] && !self.missiles_hidden[index];
        self.objects[[M0, M1][index]].reshape(x, stick(shows, size >> 4 & 3, size & 7));
    }

    fn shape_ball(&mut self, x: u32) {
        let shows = if self.ball_delayed {
            self.ball_old
        } else {
            self.ball_new
        };
        self.objects[BALL].reshape(x, stick(shows, self.control >> 4 & 3, 0));
    }

    pub(super) fn shape_all(&mut self) {
        for index in 0..2 {
            self.shape_player(index, 0);
            self.shape_missile(index, 0);
        }
        self.shape_ball(0);
        self.field_bits = self.field_pixels();
    }

    /// The playfield looks different from pixel `x` on. Its pixels are four wide, and one
    /// that has begun stays as it is.
    fn change_field(&mut self, x: u32) {
        let from = if self.at < BLANK {
            0
        } else {
            x.next_multiple_of(4)
        };
        let kept = LineBits::range(0, from);
        self.field_bits = self
            .field_bits
            .and(kept)
            .or(self.field_pixels().without(kept));
    }

    pub(super) fn field_pixels(&self) -> LineBits {
        let [first, second, third] = self.field.map(u32::from);
        let left = first >> 4 | u32::from((second as u8).reverse_bits()) << 4 | third << 12;
        let right = if self.reflected {
            left.reverse_bits() >> 12
        } else {
            left
        };
        let (left, right) = (widen(left), widen(right));
        LineBits([
            left as u64,
            (left >> 64 | right << 16) as u64,
            (right >> 48) as u64,
        ])
    }
}

/// Clocks for each bit of a player with this NUSIZ setting.
fn width_of(copies: u8) -> u8 {
    match copies {
        5 => 2,
        7 => 4,
        _ => 1,
    }
}

fn pixels_of(bits: u8, i: u8) -> u64 {
    u64::from(bits >> i & 1)
}

/// A missile or the ball, 1 to 8 pixels wide.
fn stick(shows: bool, size: u8, copies: u8) -> Shape {
    let length = 1 << size;
    Shape {
        pixels: if shows { (1 << length) - 1 } else { 0 },
        length,
        delay: 4,
        copies,
        width: 1,
    }
}
