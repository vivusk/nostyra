//! Light and material: the colour that NORMAL gives to vertices.

use nostyra_core_kit::state_fields;

use crate::gx_matrix::Matrix;

#[derive(Clone, PartialEq, Debug)]
pub struct Light {
    /// Directions, already turned, with 9 fraction bits.
    directions: [[i32; 3]; 4],
    colors: [[i32; 3]; 4],
    diffuse: [i32; 3],
    ambient: [i32; 3],
    specular: [i32; 3],
    emission: [i32; 3],
    uses_table: bool,
    table: [u8; 128],
}

state_fields!(Light: directions, colors, diffuse, ambient, specular, emission, uses_table,
    table);

impl Default for Light {
    fn default() -> Self {
        Self {
            directions: [[0; 3]; 4],
            colors: [[0; 3]; 4],
            diffuse: [0; 3],
            ambient: [0; 3],
            specular: [0; 3],
            emission: [0; 3],
            uses_table: false,
            table: [0; 128],
        }
    }
}

pub fn channels(color: u32) -> [i32; 3] {
    [0, 5, 10].map(|at| (color >> at & 31) as i32)
}

/// Three signed numbers of 10 bits.
pub fn vector(value: u32) -> [i32; 3] {
    [22, 12, 2].map(|left| (value << left) as i32 >> 22)
}

/// Turns a direction.
fn turn(v: [i32; 3], matrix: &Matrix) -> [i32; 3] {
    let m = &matrix.0;
    std::array::from_fn(|i| {
        let sum = (0..3)
            .map(|k| i64::from(v[k]) * i64::from(m[4 * k + i]))
            .sum::<i64>();
        (sum >> 12) as i32
    })
}

/// How much two directions are opposed. The console rounds each part on its own.
fn against(a: [i32; 3], b: [i32; 3]) -> i64 {
    let parts = a.into_iter().zip(b);
    parts
        .map(|(a, b)| -(i64::from(a) * i64::from(b)) >> 9)
        .sum()
}

/// `cosine` is that of the normal and the middle between the light and the viewer, who looks
/// along -Z, times twice the length of that middle: cos(2x) = 2 cos² x - 1.
fn shine(cosine: i64, light_z: i32) -> i32 {
    let cosine = cosine.clamp(-0xFFFF, 0xFFFF);
    let length = i64::from(light_z.min(511));
    let double = (((cosine * cosine) >> 10) * ((1 << 18) / (512 - length))) >> 8;
    (double - 512).clamp(0, 511) as i32
}

impl Light {
    /// DIF_AMB. Gives a vertex colour if it is to be set.
    pub fn set_diffuse(&mut self, value: u32) -> Option<[i32; 3]> {
        self.diffuse = channels(value);
        self.ambient = channels(value >> 16);
        (value >> 15 & 1 != 0).then_some(self.diffuse)
    }

    /// SPE_EMI.
    pub fn set_specular(&mut self, value: u32) {
        self.specular = channels(value);
        self.emission = channels(value >> 16);
        self.uses_table = value >> 15 & 1 != 0;
    }

    pub fn set_direction(&mut self, value: u32, directions: &Matrix) {
        let index = (value >> 30) as usize;
        self.directions[index] = turn(vector(value), directions);
    }

    pub fn set_color(&mut self, value: u32) {
        self.colors[(value >> 30) as usize] = channels(value);
    }

    pub fn set_table(&mut self, values: &[u32; 32]) {
        for (bytes, value) in self.table.as_chunks_mut().0.iter_mut().zip(values) {
            *bytes = value.to_le_bytes();
        }
    }

    /// NORMAL: the vertex colour, with the lights in the lower four bits of `lights`.
    pub fn shade(&self, normal: [i32; 3], directions: &Matrix, lights: u32) -> [i32; 3] {
        let normal = turn(normal, directions);
        // With 14 fraction bits.
        let mut color = self.emission.map(|value| value << 14);
        for i in (0..4).filter(|i| lights >> i & 1 != 0) {
            let direction = self.directions[i];
            let facing = against(direction, normal);
            let diffuse = facing.clamp(0, 511) as i32;
            let mut shine = if facing > 0 {
                shine(facing + i64::from(normal[2]), direction[2])
            } else {
                0
            };
            if self.uses_table {
                shine = i32::from(self.table[(shine >> 2) as usize & 127]) << 1;
            }
            for (k, color) in color.iter_mut().enumerate() {
                let light = self.colors[i][k];
                *color += self.diffuse[k] * light * diffuse
                    + self.specular[k] * light * shine
                    + ((self.ambient[k] * light) << 9);
            }
        }
        color.map(|value| (value >> 14).min(31))
    }
}
