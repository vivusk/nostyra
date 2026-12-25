//! What the geometry commands do.

use crate::gx::{Gx, TIMES};
use crate::gx_light::{channels, vector};
use crate::gx_matrix::{Matrix, ONE, PLACES_4X3, PLACES_ALL, PLACES_MOVE, PLACES_SCALE};

/// The two halves of a word, signed.
fn halves(value: u32) -> [i32; 2] {
    [value as i16, (value >> 16) as i16].map(i32::from)
}

impl Gx {
    /// Runs a command and gives its time in cycles of 33 MHz.
    pub(crate) fn run(&mut self, command: u8, p: &[u32; 32]) -> u32 {
        let mut time = u32::from(TIMES[usize::from(command & 127)]);
        let matrices = &mut self.matrices;
        let both = if matrices.mode == 2 { 30 } else { 0 };
        match command {
            0x10 => matrices.mode = p[0] as u8 & 3,
            0x11 => matrices.push(),
            0x12 => matrices.pop(p[0]),
            0x13 => matrices.store(p[0]),
            0x14 => matrices.restore(p[0]),
            0x15 => matrices.load(Matrix::UNIT),
            0x16 => matrices.load(Matrix::with(&PLACES_ALL, p)),
            0x17 => matrices.load(Matrix::with(&PLACES_4X3, p)),
            0x18..=0x1A => {
                let matrix = match command {
                    0x18 => Matrix::with(&PLACES_ALL, p),
                    0x19 => Matrix::with(&PLACES_4X3, p),
                    _ => Matrix::with(&PLACES_4X3[..9], p),
                };
                matrices.multiply(&matrix);
                time += both;
            }
            0x1B => matrices.scale(&Matrix::with(&PLACES_SCALE, p)),
            0x1C => {
                matrices.multiply(&Matrix::with(&PLACES_MOVE, p));
                time += both;
            }
            0x20 => self.assembly.color = channels(p[0]),
            0x21 => {
                let normal = vector(p[0]);
                let lights = self.assembly.attributes & 15;
                self.assembly.color = self.light.shade(normal, &self.matrices.direction, lights);
                self.assembly.move_texture(
                    2,
                    normal.map(|value| value << 3),
                    &self.matrices.texture,
                );
                time += lights.count_ones().saturating_sub(1);
            }
            0x22 => {
                self.assembly.given_texture = halves(p[0]);
                self.assembly.place_texture(&self.matrices.texture);
            }
            0x23 => {
                let [x, y] = halves(p[0]);
                self.vertex([x, y, halves(p[1])[0]]);
            }
            0x24 => self.vertex(vector(p[0]).map(|value| value << 6)),
            0x25 => {
                let [x, y] = halves(p[0]);
                self.vertex([x, y, self.assembly.position[2]]);
            }
            0x26 => {
                let [x, z] = halves(p[0]);
                self.vertex([x, self.assembly.position[1], z]);
            }
            0x27 => {
                let [y, z] = halves(p[0]);
                self.vertex([self.assembly.position[0], y, z]);
            }
            0x28 => {
                let [x, y, z] = vector(p[0]);
                let [a, b, c] = self.assembly.position;
                let moved =
                    [(a, x), (b, y), (c, z)].map(|(a, x)| i32::from(a.wrapping_add(x) as i16));
                self.vertex(moved);
            }
            0x29 => self.assembly.next_attributes = p[0],
            0x2A => self.assembly.texture = p[0],
            0x2B => self.assembly.palette = p[0] & 0x1FFF,
            0x30 => {
                if let Some(color) = self.light.set_diffuse(p[0]) {
                    self.assembly.color = color;
                }
            }
            0x31 => self.light.set_specular(p[0]),
            0x32 => self.light.set_direction(p[0], &self.matrices.direction),
            0x33 => self.light.set_color(p[0]),
            0x34 => self.light.set_table(p),
            0x40 => self.assembly.begin(p[0]),
            0x50 => {
                self.swaps = true;
                self.swap_flags = p[0] & 3;
            }
            0x60 => self.assembly.viewport = p[0].to_le_bytes().map(i32::from),
            0x70 => self.test_box(p),
            0x71 => {
                let [x, y] = halves(p[0]);
                let position = [x, y, halves(p[1])[0]];
                self.assembly.position = position;
                self.position = self.matrices.clip().apply([x, y, position[2], ONE]);
            }
            0x72 => {
                let [x, y, z] = vector(p[0]);
                let m = &self.matrices.direction.0;
                let [x, y, z] = [x, y, z].map(|value| i64::from(value << 3));
                for i in 0..3 {
                    let sum =
                        x * i64::from(m[i]) + y * i64::from(m[4 + i]) + z * i64::from(m[8 + i]);
                    // Four bits of sign, no integer part.
                    self.vector[i] = ((sum >> 12) as i16) << 3 >> 3;
                }
            }
            _ => {}
        }
        time
    }

    fn vertex(&mut self, position: [i32; 3]) {
        self.assembly.position = position;
        self.assembly
            .move_texture(3, position, &self.matrices.texture);
        let clip = self.matrices.clip();
        let [x, y, z] = position;
        let position = clip.apply([x, y, z, ONE]);
        self.assembly.add(position, &mut self.lists);
    }

    /// BOX_TEST: whether any side of a box is seen.
    fn test_box(&mut self, p: &[u32; 32]) {
        let [x, y] = halves(p[0]);
        let [z, width] = halves(p[1]);
        let [height, depth] = halves(p[2]);
        let short = |value: i32| i32::from(value as i16);
        let clip = *self.matrices.clip();
        let corner = |i: usize| {
            clip.apply([
                if i & 1 != 0 { short(x + width) } else { x },
                if i & 2 != 0 { short(y + height) } else { y },
                if i & 4 != 0 { short(z + depth) } else { z },
                ONE,
            ])
        };
        const SIDES: [[usize; 4]; 6] = [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ];
        self.box_is_visible = SIDES
            .iter()
            .any(|side| crate::gx_clip::is_visible(side.map(corner)));
    }
}
