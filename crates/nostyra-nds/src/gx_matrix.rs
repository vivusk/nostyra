//! Matrices of the geometry engine and their stacks. Numbers have 12 fraction bits; vectors
//! are rows and stand on the left.

use nostyra_core_kit::state_codec::{StateCodec, StateItem};
use nostyra_core_kit::state_fields;

pub const ONE: i32 = 1 << 12;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Matrix(pub [i32; 16]);

impl StateItem for Matrix {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        self.0.sync(codec);
    }
}

impl Default for Matrix {
    fn default() -> Self {
        Self::UNIT
    }
}

impl Matrix {
    pub const UNIT: Self = Self([ONE, 0, 0, 0, 0, ONE, 0, 0, 0, 0, ONE, 0, 0, 0, 0, ONE]);

    /// The unit matrix with some of its places filled.
    pub fn with(places: &[usize], values: &[u32]) -> Self {
        let mut matrix = Self::UNIT;
        for (&place, &value) in places.iter().zip(values) {
            matrix.0[place & 15] = value as i32;
        }
        matrix
    }

    /// `self * other`.
    pub fn times(&self, other: &Self) -> Self {
        let mut result = [0; 16];
        for (target, row) in result
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(self.0.as_chunks().0)
        {
            *target = other.apply(*row);
        }
        Self(result)
    }

    /// A row vector times this matrix.
    #[inline(always)]
    pub fn apply(&self, [x, y, z, w]: [i32; 4]) -> [i32; 4] {
        let m = &self.0;
        let [x, y, z, w] = [x, y, z, w].map(i64::from);
        std::array::from_fn(|i| {
            // Only numbers that no game uses go over the limit.
            let sum = (x * i64::from(m[i]))
                .wrapping_add(y * i64::from(m[4 + i]))
                .wrapping_add(z * i64::from(m[8 + i]))
                .wrapping_add(w * i64::from(m[12 + i]));
            (sum >> 12) as i32
        })
    }
}

/// Places of the parameters of MTX_LOAD_4x3, 3x3, SCALE and TRANS.
pub const PLACES_4X3: [usize; 12] = [0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14];
pub const PLACES_SCALE: [usize; 3] = [0, 5, 10];
pub const PLACES_MOVE: [usize; 3] = [12, 13, 14];
pub const PLACES_ALL: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

#[derive(Clone, PartialEq, Debug)]
pub struct Matrices {
    /// MTX_MODE.
    pub mode: u8,
    pub projection: Matrix,
    pub position: Matrix,
    pub direction: Matrix,
    pub texture: Matrix,
    projection_stack: Matrix,
    texture_stack: Matrix,
    stack: [[Matrix; 2]; 32],
    projection_level: u8,
    level: u8,
    error: bool,
    clip: Matrix,
    clip_is_old: bool,
}

state_fields!(Matrices: mode, projection, position, direction, texture, projection_stack,
    texture_stack, stack, projection_level, level, error, clip, clip_is_old);

impl Default for Matrices {
    fn default() -> Self {
        let unit = Matrix::UNIT;
        Self {
            mode: 0,
            projection: unit,
            position: unit,
            direction: unit,
            texture: unit,
            projection_stack: unit,
            texture_stack: unit,
            stack: [[unit; 2]; 32],
            projection_level: 0,
            level: 0,
            error: false,
            clip: unit,
            clip_is_old: false,
        }
    }
}

impl Matrices {
    /// Position times projection.
    #[inline(always)]
    pub fn clip(&mut self) -> &Matrix {
        if self.clip_is_old {
            self.clip = self.position.times(&self.projection);
            self.clip_is_old = false;
        }
        &self.clip
    }

    fn changed(&mut self) {
        self.clip_is_old |= self.mode != 3;
    }

    pub fn load(&mut self, matrix: Matrix) {
        match self.mode {
            0 => self.projection = matrix,
            1 => self.position = matrix,
            2 => (self.position, self.direction) = (matrix, matrix),
            _ => self.texture = matrix,
        }
        self.changed();
    }

    /// Puts another matrix in front of the current one.
    pub fn multiply(&mut self, matrix: &Matrix) {
        match self.mode {
            0 => self.projection = matrix.times(&self.projection),
            1 => self.position = matrix.times(&self.position),
            2 => {
                self.position = matrix.times(&self.position);
                self.direction = matrix.times(&self.direction);
            }
            _ => self.texture = matrix.times(&self.texture),
        }
        self.changed();
    }

    /// Like `multiply`, but directions keep their length.
    pub fn scale(&mut self, matrix: &Matrix) {
        if self.mode == 2 {
            self.position = matrix.times(&self.position);
            self.changed();
        } else {
            self.multiply(matrix);
        }
    }

    pub fn push(&mut self) {
        match self.mode {
            0 => {
                self.error |= self.projection_level != 0;
                self.projection_stack = self.projection;
                self.projection_level ^= 1;
            }
            1 | 2 => {
                self.error |= self.level & 63 >= 31;
                self.stack[usize::from(self.level & 31)] = [self.position, self.direction];
                self.level = (self.level + 1) & 63;
            }
            _ => self.texture_stack = self.texture,
        }
    }

    pub fn pop(&mut self, parameter: u32) {
        match self.mode {
            0 => {
                self.projection_level ^= 1;
                self.error |= self.projection_level != 0;
                self.projection = self.projection_stack;
            }
            1 | 2 => {
                self.level = self.level.wrapping_sub(parameter as u8) & 63;
                self.error |= self.level >= 31;
                [self.position, self.direction] = self.stack[usize::from(self.level & 31)];
            }
            _ => self.texture = self.texture_stack,
        }
        self.changed();
    }

    pub fn store(&mut self, parameter: u32) {
        match self.mode {
            0 => self.projection_stack = self.projection,
            1 | 2 => {
                let at = parameter as usize & 31;
                self.error |= at == 31;
                self.stack[at] = [self.position, self.direction];
            }
            _ => self.texture_stack = self.texture,
        }
    }

    pub fn restore(&mut self, parameter: u32) {
        match self.mode {
            0 => self.projection = self.projection_stack,
            1 | 2 => {
                let at = parameter as usize & 31;
                self.error |= at == 31;
                [self.position, self.direction] = self.stack[at];
            }
            _ => self.texture = self.texture_stack,
        }
        self.changed();
    }

    /// The bits of GXSTAT.
    pub fn status(&self) -> u32 {
        u32::from(self.level & 31) << 8
            | u32::from(self.projection_level) << 13
            | u32::from(self.error) << 15
    }

    pub fn clear_error(&mut self) {
        self.error = false;
        self.projection_level = 0;
    }

    pub fn repair(&mut self) {
        self.mode &= 3;
        self.level &= 63;
        self.projection_level &= 1;
    }
}
