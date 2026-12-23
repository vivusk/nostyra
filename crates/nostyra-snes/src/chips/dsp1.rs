//! DSP-1 (and 1A, 1B): the maths chip behind Mode 7 racing and flying games.
//!
//! The chip is a mask-programmed signal processor. Its program is Nintendo's, so instead
//! of running it this module computes what its commands are documented to do, in the same
//! 16-bit fixed-point steps. All tables come from formulas.

use crate::chips::dsp1_math::{mul, normalize, normalize_long, saturate, wide, Tables};
use crate::chips::dsp1_projection::Projection;
use crate::state_codec::{state_fields, StateCodec, StateItem};

type Matrix = [[i16; 3]; 3];

/// Commands leave the port in this state while the chip waits for the next one.
const IDLE: u8 = 0x80;
const MAX_WORDS: usize = 8;
/// Words of the chip's data ROM, readable through command $1F.
const ROM_WORDS: u16 = 1024;

pub struct Dsp1 {
    pub(super) tables: Tables,
    state: State,
    pub(super) projection: Projection,
}

#[derive(Default)]
struct State {
    command: u8,
    /// Bytes still to come in, and bytes received.
    wanted: u8,
    received: u8,
    input: [u8; MAX_WORDS * 2],
    /// Bytes still to be read, and the next one.
    pending: u16,
    sent: u8,
    output: [u8; MAX_WORDS * 2],
    matrices: [Matrix; 3],
}

state_fields!(State: command, wanted, received, input, pending, sent, output, matrices);

impl Dsp1 {
    pub fn new() -> Box<Self> {
        Box::new(Self {
            tables: Tables::new(),
            state: State {
                command: IDLE,
                ..State::default()
            },
            projection: Projection::default(),
        })
    }

    pub fn reset(&mut self) {
        self.state = State {
            command: IDLE,
            ..State::default()
        };
        self.projection = Projection::default();
    }

    pub fn write(&mut self, value: u8) {
        let state = &mut self.state;
        if state.pending > 0 && state.command & 0x0F == 0x0A {
            // The raster command keeps computing lines; any access steps through them.
            state.pending -= 1;
            state.sent = (state.sent + 1) % 8;
            return;
        }
        if state.wanted == 0 {
            state.command = value;
            state.received = 0;
            state.pending = 0;
            state.wanted = input_words(value) * 2;
            return;
        }
        state.input[usize::from(state.received) % (MAX_WORDS * 2)] = value;
        state.received += 1;
        state.wanted -= 1;
        if state.wanted == 0 {
            let words = std::array::from_fn(|i| {
                i16::from_le_bytes([state.input[i * 2], state.input[i * 2 + 1]])
            });
            self.run(words);
        }
    }

    pub fn read(&mut self) -> u8 {
        if self.state.pending == 0 {
            return 0xFF;
        }
        let state = &mut self.state;
        let value = state.output[usize::from(state.sent) % (MAX_WORDS * 2)];
        state.sent = state.sent.wrapping_add(1);
        state.pending -= 1;
        if state.pending == 0 && state.command & 0x0F == 0x0A {
            self.projection.next_line();
            self.send_raster();
        }
        value
    }

    fn send(&mut self, words: &[i16]) {
        for (bytes, word) in self
            .state
            .output
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(words)
        {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        (self.state.pending, self.state.sent) = (words.len() as u16 * 2, 0);
    }

    fn send_raster(&mut self) {
        let words = self.projection.raster(&self.tables);
        self.send(&words);
    }

    fn run(&mut self, p: [i16; MAX_WORDS]) {
        let tables = &self.tables;
        let group = usize::from(self.state.command >> 4 & 3) % 3;
        match self.state.command & 0x3F {
            0x00 => self.send(&[mul(p[0], p[1])]),
            0x20 => self.send(&[mul(p[0], p[1]) | 1]),
            0x10 | 0x30 => {
                let (mantissa, exponent) = tables.inverse(p[0], p[1]);
                self.send(&[mantissa, exponent]);
            }
            0x04 | 0x24 => {
                let words = [mul(tables.sin(p[0]), p[1]), mul(tables.cos(p[0]), p[1])];
                self.send(&words);
            }
            0x08 => {
                let size = square_sum(p[0], p[1], p[2]).wrapping_shl(1);
                self.send(&[size as i16, (size >> 16) as i16]);
            }
            command @ (0x18 | 0x38) => {
                let size = square_sum(p[0], p[1], p[2]).wrapping_sub(wide(p[3], p[3]));
                let extra = i16::from(command == 0x38);
                self.send(&[((size >> 15) as i16).wrapping_add(extra)]);
            }
            0x28 => {
                let distance = tables.root(square_sum(p[0], p[1], p[2]));
                self.send(&[distance]);
            }
            0x0C | 0x2C => {
                let (x, y) = rotate(tables, p[0], p[1], p[2]);
                self.send(&[x, y]);
            }
            0x1C | 0x3C => {
                let (x, y) = rotate(tables, p[0], p[3], p[4]);
                let (z, x) = rotate(tables, p[1], p[5], x);
                let (y, z) = rotate(tables, p[2], y, z);
                self.send(&[x, y, z]);
            }
            0x02 | 0x12 | 0x22 | 0x32 => {
                let words = self.projection.set_up(tables, p);
                self.send(&words);
            }
            0x0A | 0x1A | 0x2A | 0x3A => {
                self.projection.line = p[0];
                self.send_raster();
            }
            0x06 | 0x16 | 0x26 | 0x36 => {
                let words = self.projection.project(tables, [p[0], p[1], p[2]]);
                self.send(&words);
            }
            0x0E | 0x1E | 0x2E | 0x3E => {
                let words = self.projection.target(tables, p[0], p[1]);
                self.send(&words);
            }
            0x01 | 0x05 | 0x31 | 0x35 | 0x11 | 0x15 | 0x21 | 0x25 => {
                self.state.matrices[group] = attitude(tables, p);
            }
            0x0D | 0x09 | 0x39 | 0x3D | 0x1D | 0x19 | 0x2D | 0x29 => {
                let m = &self.state.matrices[group];
                let words = [0, 1, 2].map(|row| sum(&m[row], &p));
                self.send(&words);
            }
            0x03 | 0x33 | 0x13 | 0x23 => {
                let m = &self.state.matrices[group];
                let words = [0, 1, 2].map(|i| sum(&[m[0][i], m[1][i], m[2][i]], &p));
                self.send(&words);
            }
            0x0B | 0x3B | 0x1B | 0x2B => {
                let row = &self.state.matrices[group][0];
                let total = (0..3).fold(0i32, |total, i| total.wrapping_add(wide(row[i], p[i])));
                self.send(&[(total >> 15) as i16]);
            }
            0x14 | 0x34 => {
                let words = gyrate(tables, p);
                self.send(&words);
            }
            0x0F | 0x07 => self.send(&[0]),
            0x2F | 0x27 => self.send(&[0x0100]),
            0x1F | 0x17 | 0x37 | 0x3F => {
                self.send(&[0; MAX_WORDS]);
                self.state.pending = ROM_WORDS * 2;
            }
            _ => {}
        }
    }

    pub fn sync_state(&mut self, codec: &mut StateCodec<'_>) {
        self.state.sync(codec);
        self.projection.sync(codec);
    }
}

fn input_words(command: u8) -> u8 {
    match command {
        0x00 | 0x20 | 0x10 | 0x30 | 0x04 | 0x24 | 0x0E | 0x1E | 0x2E | 0x3E => 2,
        0x08 | 0x28 | 0x0C | 0x2C | 0x06 | 0x16 | 0x26 | 0x36 => 3,
        0x0D | 0x09 | 0x39 | 0x3D | 0x1D | 0x19 | 0x2D | 0x29 => 3,
        0x03 | 0x33 | 0x13 | 0x23 | 0x0B | 0x3B | 0x1B | 0x2B => 3,
        0x18 | 0x38 | 0x01 | 0x05 | 0x31 | 0x35 | 0x11 | 0x15 | 0x21 | 0x25 => 4,
        0x1C | 0x3C | 0x14 | 0x34 => 6,
        0x02 | 0x12 | 0x22 | 0x32 => 7,
        0x0A | 0x1A | 0x2A | 0x3A => 1,
        0x0F | 0x07 | 0x2F | 0x27 | 0x1F | 0x17 | 0x37 | 0x3F => 1,
        _ => 0,
    }
}

fn square_sum(x: i16, y: i16, z: i16) -> i32 {
    wide(x, x).wrapping_add(wide(y, y)).wrapping_add(wide(z, z))
}

fn sum(row: &[i16; 3], vector: &[i16]) -> i16 {
    (0..3).fold(0i16, |total, i| total.wrapping_add(mul(row[i], vector[i])))
}

fn rotate(tables: &Tables, angle: i16, x: i16, y: i16) -> (i16, i16) {
    let (sin, cos) = (tables.sin(angle), tables.cos(angle));
    (
        mul(y, sin).wrapping_add(mul(x, cos)),
        mul(y, cos).wrapping_sub(mul(x, sin)),
    )
}

/// Rotation matrix from a scale and three angles.
fn attitude(tables: &Tables, p: [i16; MAX_WORDS]) -> Matrix {
    let scale = p[0] >> 1;
    let [(sin_z, cos_z), (sin_y, cos_y), (sin_x, cos_x)] =
        [p[1], p[2], p[3]].map(|angle| (tables.sin(angle), tables.cos(angle)));
    let (cz, sz) = (mul(scale, cos_z), mul(scale, sin_z));
    [
        [
            mul(cz, cos_y),
            mul(sz, cos_y).wrapping_neg(),
            mul(scale, sin_y),
        ],
        [
            mul(sz, cos_x).wrapping_add(mul(mul(cz, sin_x), sin_y)),
            mul(cz, cos_x).wrapping_sub(mul(mul(sz, sin_x), sin_y)),
            mul(mul(scale, sin_x), cos_y).wrapping_neg(),
        ],
        [
            mul(sz, sin_x).wrapping_sub(mul(mul(cz, cos_x), sin_y)),
            mul(cz, sin_x).wrapping_add(mul(mul(sz, cos_x), sin_y)),
            mul(mul(scale, cos_x), cos_y),
        ],
    ]
}

/// New attitude angles after turning by small angles in the body's own axes.
fn gyrate(tables: &Tables, p: [i16; MAX_WORDS]) -> [i16; 3] {
    let [z, x, y, u, f, l, ..] = p;
    let (sin_y, cos_y) = (tables.sin(y), tables.cos(y));
    let (secant, secant_exponent) = tables.inverse(tables.cos(x), 0);

    let (c, e) = normalize_long(wide(u, cos_y).wrapping_sub(wide(f, sin_y)));
    let (c, e) = normalize(mul(c, secant), secant_exponent - e);
    let new_z = z.wrapping_add(saturate(c, e));

    let new_x = x.wrapping_add(mul(u, sin_y)).wrapping_add(mul(f, cos_y));

    let (c, e) = normalize_long(wide(u, cos_y).wrapping_add(wide(f, sin_y)));
    let (sin_x, e) = normalize(tables.sin(x), secant_exponent - e);
    let (c, e) = normalize(mul(c, mul(secant, sin_x)).wrapping_neg(), e);
    let new_y = y.wrapping_add(saturate(c, e)).wrapping_add(l);
    [new_z, new_x, new_y]
}
