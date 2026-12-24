//! The geometry engine, coprocessor 2: registers and commands.

// The components of a vector have numbers in all of the formulas.
#![allow(clippy::needless_range_loop)]

use nostyra_core_kit::state_fields;

type Vector = [i16; 3];
type Matrix = [Vector; 3];

/// Bits of the flag register.
mod flag {
    pub const MAC_POSITIVE: u32 = 1 << 30;
    pub const MAC_NEGATIVE: u32 = 1 << 27;
    pub const IR: u32 = 1 << 24;
    pub const COLOR: u32 = 1 << 21;
    pub const DEPTH: u32 = 1 << 18;
    pub const DIVIDE: u32 = 1 << 17;
    pub const MAC0_POSITIVE: u32 = 1 << 16;
    pub const MAC0_NEGATIVE: u32 = 1 << 15;
    pub const SCREEN_X: u32 = 1 << 14;
    pub const SCREEN_Y: u32 = 1 << 13;
    pub const IR0: u32 = 1 << 12;
    /// The ones that count for bit 31.
    pub const ERRORS: u32 = 0x7F87_E000;
}

#[derive(Default)]
pub struct Gte {
    vectors: Matrix,
    color: u32,
    average_depth: u16,
    /// IR0 to IR3.
    ir: [i16; 4],
    /// Points on the screen, the latest one last.
    points: [[i16; 2]; 3],
    depths: [u16; 4],
    colors: [u32; 3],
    unused: u32,
    /// MAC0 to MAC3.
    mac: [i32; 4],
    leading: u32,
    /// Rotation, light and light colour.
    matrices: [Matrix; 3],
    /// Translation, background colour and far colour.
    offsets: [[i32; 3]; 3],
    screen_offset: [i32; 2],
    distance: u16,
    depth_factor: i16,
    depth_offset: i32,
    average_factors: [i16; 2],
    flags: u32,
}
state_fields!(Gte: vectors, color, average_depth, ir, points, depths, colors, unused, mac,
    leading, matrices, offsets, screen_offset, distance, depth_factor, depth_offset,
    average_factors, flags);

const TRANSLATION: usize = 0;
const BACKGROUND: usize = 1;
const FAR: usize = 2;

const ROTATION: usize = 0;
const LIGHT: usize = 1;
const LIGHT_COLOR: usize = 2;

/// First guesses for the division.
const RECIPROCALS: [u8; 257] = {
    let mut table = [0; 257];
    let mut i = 0;
    while i < 257 {
        let value = (0x4_0000 / (i as i32 + 0x100) + 1) / 2 - 0x101;
        table[i] = if value > 0 { value as u8 } else { 0 };
        i += 1;
    }
    table
};

fn pair(low: i16, high: i16) -> u32 {
    u32::from(low as u16) | u32::from(high as u16) << 16
}

fn unpair(value: u32) -> [i16; 2] {
    [value as i16, (value >> 16) as i16]
}

/// Which halves of the packed matrix registers hold what: (row, column).
fn matrix_place(index: usize) -> (usize, usize) {
    (index / 3, index % 3)
}

impl Gte {
    /// Reads a register; the control registers follow from 32 on.
    pub fn read(&self, register: u8) -> u32 {
        let at = usize::from(register & 63);
        match at {
            0 | 2 | 4 => pair(self.vectors[at / 2][0], self.vectors[at / 2][1]),
            1 | 3 | 5 => i32::from(self.vectors[at / 2][2]) as u32,
            6 => self.color,
            7 => self.average_depth.into(),
            8..=11 => i32::from(self.ir[at - 8]) as u32,
            12..=14 => pair(self.points[at - 12][0], self.points[at - 12][1]),
            15 => pair(self.points[2][0], self.points[2][1]),
            16..=19 => self.depths[at - 16].into(),
            20..=22 => self.colors[at - 20],
            23 => self.unused,
            24..=27 => self.mac[at - 24] as u32,
            28 | 29 => (0..3).fold(0, |color, i| {
                color | ((self.ir[i + 1] >> 7).clamp(0, 31) as u32) << (5 * i)
            }),
            30 => self.leading,
            31 => {
                let inverted = if self.leading >> 31 != 0 {
                    !self.leading
                } else {
                    self.leading
                };
                inverted.leading_zeros()
            }
            32..=55 => {
                let (group, index) = ((at - 32) / 8, (at - 32) % 8);
                match index {
                    0..=3 => {
                        let (row, column) = matrix_place(index * 2);
                        let (next_row, next_column) = matrix_place(index * 2 + 1);
                        pair(
                            self.matrices[group][row][column],
                            self.matrices[group][next_row][next_column],
                        )
                    }
                    4 => i32::from(self.matrices[group][2][2]) as u32,
                    _ => self.offsets[group][index - 5] as u32,
                }
            }
            56 | 57 => self.screen_offset[at - 56] as u32,
            // The hardware takes this one for a signed number.
            58 => i32::from(self.distance as i16) as u32,
            59 => i32::from(self.depth_factor) as u32,
            60 => self.depth_offset as u32,
            61 | 62 => i32::from(self.average_factors[at - 61]) as u32,
            _ => self.flags,
        }
    }

    pub fn write(&mut self, register: u8, value: u32) {
        let at = usize::from(register & 63);
        match at {
            0 | 2 | 4 => {
                let [x, y] = unpair(value);
                self.vectors[at / 2][0] = x;
                self.vectors[at / 2][1] = y;
            }
            1 | 3 | 5 => self.vectors[at / 2][2] = value as i16,
            6 => self.color = value,
            7 => self.average_depth = value as u16,
            8..=11 => self.ir[at - 8] = value as i16,
            12..=14 => self.points[at - 12] = unpair(value),
            15 => self.push_point(unpair(value)),
            16..=19 => self.depths[at - 16] = value as u16,
            20..=22 => self.colors[at - 20] = value,
            23 => self.unused = value,
            24..=27 => self.mac[at - 24] = value as i32,
            28 => {
                for i in 0..3 {
                    self.ir[i + 1] = ((value >> (5 * i) & 31) << 7) as i16;
                }
            }
            30 => self.leading = value,
            29 | 31 => {}
            32..=55 => {
                let (group, index) = ((at - 32) / 8, (at - 32) % 8);
                match index {
                    0..=3 => {
                        for (i, half) in unpair(value).into_iter().enumerate() {
                            let (row, column) = matrix_place(index * 2 + i);
                            self.matrices[group][row][column] = half;
                        }
                    }
                    4 => self.matrices[group][2][2] = value as i16,
                    _ => self.offsets[group][index - 5] = value as i32,
                }
            }
            56 | 57 => self.screen_offset[at - 56] = value as i32,
            58 => self.distance = value as u16,
            59 => self.depth_factor = value as i16,
            60 => self.depth_offset = value as i32,
            61 | 62 => self.average_factors[at - 61] = value as i16,
            _ => {
                self.flags = value & 0x7FFF_F000;
                self.finish_flags();
            }
        }
    }

    fn finish_flags(&mut self) {
        if self.flags & flag::ERRORS != 0 {
            self.flags |= 1 << 31;
        }
    }

    fn push_point(&mut self, point: [i16; 2]) {
        self.points = [self.points[1], self.points[2], point];
    }

    /// Runs a command and returns how long it takes.
    pub fn run(&mut self, command: u32) -> u64 {
        // What is behind the point counts 12 bits, or nothing.
        let shift = if command >> 19 & 1 != 0 { 12 } else { 0 };
        let unsigned = command >> 10 & 1 != 0;
        let job = Job { shift, unsigned };
        self.flags = 0;
        let time = match command & 63 {
            0x01 => {
                self.project(0, job, true);
                15
            }
            0x06 => {
                self.clip();
                8
            }
            0x0C => {
                self.cross(job);
                6
            }
            0x10 => {
                self.fade_color(self.color, job);
                8
            }
            0x11 => {
                let color = self.ir_vector().map(|ir| i64::from(ir) << 12);
                self.fade(color, job);
                self.push_color();
                8
            }
            0x12 => {
                self.multiply(command, job);
                8
            }
            0x13 => {
                self.light(0, job, Shade::Fade);
                19
            }
            0x14 => {
                self.shade(job, Shade::Fade);
                13
            }
            0x16 => {
                (0..3).for_each(|i| self.light(i, job, Shade::Fade));
                44
            }
            0x1B => {
                self.light(0, job, Shade::Color);
                17
            }
            0x1C => {
                self.shade(job, Shade::Color);
                11
            }
            0x1E => {
                self.light(0, job, Shade::Plain);
                14
            }
            0x20 => {
                (0..3).for_each(|i| self.light(i, job, Shade::Plain));
                30
            }
            0x28 => {
                for i in 1..4 {
                    let ir = i64::from(self.ir[i]);
                    self.set(i, ir * ir, job);
                }
                5
            }
            0x29 => {
                let color = self.tinted();
                self.fade(color, job);
                self.push_color();
                8
            }
            0x2A => {
                for _ in 0..3 {
                    self.fade_color(self.colors[0], job);
                }
                17
            }
            0x2D => {
                self.average(self.average_factors[0], 1);
                5
            }
            0x2E => {
                self.average(self.average_factors[1], 0);
                6
            }
            0x30 => {
                for i in 0..3 {
                    self.project(i, job, i == 2);
                }
                23
            }
            0x3D => {
                self.interpolate([0; 3], job);
                5
            }
            0x3E => {
                let base = [1, 2, 3].map(|i| i64::from(self.mac[i]) << shift);
                self.interpolate(base, job);
                5
            }
            0x3F => {
                (0..3).for_each(|i| self.light(i, job, Shade::Color));
                39
            }
            _ => 1,
        };
        self.finish_flags();
        time
    }

    fn ir_vector(&self) -> Vector {
        [self.ir[1], self.ir[2], self.ir[3]]
    }

    /// Keeps a sum of MAC1 to MAC3 in its 44 bits.
    #[inline(always)]
    fn wrap(&mut self, i: usize, value: i64) -> i64 {
        let wrapped = value << 20 >> 20;
        if wrapped != value {
            self.flags |= if value > 0 {
                flag::MAC_POSITIVE
            } else {
                flag::MAC_NEGATIVE
            } >> (i - 1);
        }
        wrapped
    }

    #[inline(always)]
    fn set_ir(&mut self, i: usize, value: i32, unsigned: bool) {
        let low = if unsigned { 0 } else { -0x8000 };
        let kept = value.clamp(low, 0x7FFF);
        if kept != value {
            self.flags |= flag::IR >> (i - 1);
        }
        self.ir[i] = kept as i16;
    }

    /// Puts a result into MACi and IRi.
    #[inline(always)]
    fn set(&mut self, i: usize, value: i64, job: Job) {
        let value = self.wrap(i, value) >> job.shift;
        self.mac[i] = value as i32;
        self.set_ir(i, value as i32, job.unsigned);
    }

    #[inline(always)]
    fn set_mac0(&mut self, value: i64) -> i64 {
        if value > i64::from(i32::MAX) {
            self.flags |= flag::MAC0_POSITIVE;
        } else if value < i64::from(i32::MIN) {
            self.flags |= flag::MAC0_NEGATIVE;
        }
        self.mac[0] = value as i32;
        value
    }

    /// One line of a matrix times a vector, plus an offset.
    #[inline(always)]
    fn dot(&mut self, i: usize, offset: i32, row: Vector, vector: Vector) -> i64 {
        let product = |k: usize| i64::from(row[k]) * i64::from(vector[k]);
        let start = i64::from(offset) << 12;
        // Three products stay below 1 << 32.
        if start.unsigned_abs() < (1 << 43) - (1 << 32) {
            return start + product(0) + product(1) + product(2);
        }
        let mut sum = start;
        for k in 0..3 {
            sum = self.wrap(i, sum + product(k));
        }
        sum
    }

    fn transform(&mut self, matrix: usize, offset: usize, vector: Vector, job: Job) {
        for i in 0..3 {
            let row = self.matrices[matrix][i];
            let sum = self.dot(i + 1, self.offsets[offset][i], row, vector);
            self.set(i + 1, sum, job);
        }
    }

    /// RTPS, and one third of RTPT.
    fn project(&mut self, vertex: usize, job: Job, is_last: bool) {
        let vector = self.vectors[vertex];
        let offsets = self.offsets[TRANSLATION];
        for i in 0..2 {
            let row = self.matrices[ROTATION][i];
            let sum = self.dot(i + 1, offsets[i], row, vector);
            self.set(i + 1, sum, job);
        }
        let row = self.matrices[ROTATION][2];
        let sum = self.dot(3, offsets[2], row, vector);
        let value = self.wrap(3, sum);
        self.mac[3] = (value >> job.shift) as i32;
        // The flag looks at the whole part, whatever the command asks for.
        let whole = (value >> 12) as i32;
        let low = if job.unsigned { 0 } else { -0x8000 };
        self.ir[3] = self.mac[3].clamp(low, 0x7FFF) as i16;
        if whole != whole.clamp(-0x8000, 0x7FFF) {
            self.flags |= flag::IR >> 2;
        }

        let depth = whole.clamp(0, 0xFFFF);
        if depth != whole {
            self.flags |= flag::DEPTH;
        }
        self.depths = [self.depths[1], self.depths[2], self.depths[3], depth as u16];

        let scale = i64::from(self.divide(depth as u32));
        let mut point = [0; 2];
        for (i, saturated) in [flag::SCREEN_X, flag::SCREEN_Y].into_iter().enumerate() {
            let sum = scale * i64::from(self.ir[i + 1]) + i64::from(self.screen_offset[i]);
            let position = self.set_mac0(sum) >> 16;
            let kept = position.clamp(-0x400, 0x3FF);
            if kept != position {
                self.flags |= saturated;
            }
            point[i] = kept as i16;
        }
        self.push_point(point);

        if is_last {
            let sum = scale * i64::from(self.depth_factor) + i64::from(self.depth_offset);
            let value = self.set_mac0(sum) >> 12;
            let kept = value.clamp(0, 0x1000);
            if kept != value {
                self.flags |= flag::IR0;
            }
            self.ir[0] = kept as i16;
        }
    }

    /// Distance divided by depth, as inexact as in the hardware.
    fn divide(&mut self, depth: u32) -> u32 {
        let distance = u32::from(self.distance);
        if distance >= depth * 2 {
            self.flags |= flag::DIVIDE;
            return 0x1_FFFF;
        }
        let zeros = depth.leading_zeros() - 16;
        let n = u64::from(distance << zeros);
        let d = depth << zeros;
        let guess = u32::from(RECIPROCALS[((d - 0x7FC0) >> 7) as usize & 0x1FF]) + 0x101;
        let d = (0x200_0080 - d * guess) >> 8;
        let d = (0x80 + d * guess) >> 8;
        ((n * u64::from(d) + 0x8000) >> 16).min(0x1_FFFF) as u32
    }

    /// NCLIP.
    fn clip(&mut self) {
        let [[x0, y0], [x1, y1], [x2, y2]] = self.points.map(|point| point.map(i64::from));
        self.set_mac0(x0 * y1 + x1 * y2 + x2 * y0 - x0 * y2 - x1 * y0 - x2 * y1);
    }

    /// OP.
    fn cross(&mut self, job: Job) {
        let d = [0, 1, 2].map(|i| i64::from(self.matrices[ROTATION][i][i]));
        let ir = self.ir_vector().map(i64::from);
        self.set(1, ir[2] * d[1] - ir[1] * d[2], job);
        self.set(2, ir[0] * d[2] - ir[2] * d[0], job);
        self.set(3, ir[1] * d[0] - ir[0] * d[1], job);
    }

    fn average(&mut self, factor: i16, first: usize) {
        let sum: i64 = self.depths[first..].iter().map(|&z| i64::from(z)).sum();
        let value = self.set_mac0(i64::from(factor) * sum) >> 12;
        let kept = value.clamp(0, 0xFFFF);
        if kept != value {
            self.flags |= flag::DEPTH;
        }
        self.average_depth = kept as u16;
    }

    /// MVMVA.
    fn multiply(&mut self, command: u32, job: Job) {
        let vector = match command >> 15 & 3 {
            3 => self.ir_vector(),
            i => self.vectors[i as usize],
        };
        let matrix = match command >> 17 & 3 {
            // Not a matrix, but what happens to be on the wires.
            3 => {
                let red = ((self.color & 0xFF) << 4) as i16;
                let rotation = &self.matrices[ROTATION];
                [
                    [-red, red, self.ir[0]],
                    [rotation[0][2]; 3],
                    [rotation[1][1]; 3],
                ]
            }
            i => self.matrices[i as usize],
        };
        let offset = command >> 13 & 3;
        for i in 0..3 {
            let row = matrix[i];
            let sum = match offset {
                FAR_COLOR => {
                    // The hardware loses the first half of the sum, but not its flags.
                    let product = |k: usize| i64::from(row[k]) * i64::from(vector[k]);
                    let lost = (i64::from(self.offsets[FAR][i]) << 12) + product(0);
                    let lost = self.wrap(i + 1, lost) >> job.shift;
                    self.set_ir(i + 1, lost as i32, false);
                    product(1) + product(2)
                }
                3 => self.dot(i + 1, 0, row, vector),
                _ => self.dot(i + 1, self.offsets[offset as usize][i], row, vector),
            };
            self.set(i + 1, sum, job);
        }
    }

    /// GPF and GPL.
    fn interpolate(&mut self, base: [i64; 3], job: Job) {
        for i in 1..4 {
            let sum = i64::from(self.ir[i]) * i64::from(self.ir[0]) + base[i - 1];
            self.set(i, sum, job);
        }
        self.push_color();
    }

    /// The light on a surface with a vertex vector as its normal.
    fn light(&mut self, vertex: usize, job: Job, shade: Shade) {
        let normal = self.vectors[vertex];
        for i in 0..3 {
            let row = self.matrices[LIGHT][i];
            let sum = self.dot(i + 1, 0, row, normal);
            self.set(i + 1, sum, job);
        }
        self.shade(job, shade);
    }

    fn shade(&mut self, job: Job, shade: Shade) {
        self.transform(LIGHT_COLOR, BACKGROUND, self.ir_vector(), job);
        match shade {
            Shade::Plain => {}
            Shade::Color => {
                let color = self.tinted();
                for i in 0..3 {
                    self.set(i + 1, color[i], job);
                }
            }
            Shade::Fade => {
                let color = self.tinted();
                self.fade(color, job);
            }
        }
        self.push_color();
    }

    /// The colour register times IR.
    fn tinted(&self) -> [i64; 3] {
        std::array::from_fn(|i| {
            (i64::from(self.color >> (8 * i) & 0xFF) * i64::from(self.ir[i + 1])) << 4
        })
    }

    /// Goes from a colour towards the far colour, as far as IR0 says.
    fn fade(&mut self, color: [i64; 3], job: Job) {
        for i in 0..3 {
            let way = (i64::from(self.offsets[FAR][i]) << 12) - color[i];
            let way = self.wrap(i + 1, way) >> job.shift;
            self.set_ir(i + 1, way as i32, false);
        }
        for i in 0..3 {
            let sum = i64::from(self.ir[i + 1]) * i64::from(self.ir[0]) + color[i];
            self.set(i + 1, sum, job);
        }
    }

    fn fade_color(&mut self, color: u32, job: Job) {
        let color = std::array::from_fn(|i| i64::from(color >> (8 * i) & 0xFF) << 16);
        self.fade(color, job);
        self.push_color();
    }

    fn push_color(&mut self) {
        let mut color = self.color & 0xFF00_0000;
        for i in 0..3 {
            let value = self.mac[i + 1] >> 4;
            let kept = value.clamp(0, 0xFF);
            if kept != value {
                self.flags |= flag::COLOR >> i;
            }
            color |= (kept as u32) << (8 * i);
        }
        self.colors = [self.colors[1], self.colors[2], color];
    }
}

/// The far colour as the offset of MVMVA.
const FAR_COLOR: u32 = FAR as u32;

/// Options of a command.
#[derive(Clone, Copy)]
struct Job {
    shift: u32,
    /// IR1 to IR3 stay above 0.
    unsigned: bool,
}

/// What happens to the light on its way to a colour.
#[derive(Clone, Copy)]
enum Shade {
    Plain,
    Color,
    Fade,
}
