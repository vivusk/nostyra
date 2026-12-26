//! Colours of vertices that lights shine on.

use crate::ge_state::{cmd, float, State};

type Three = [f32; 3];
/// Red, green and blue up to 255.
type Color = [i32; 3];

pub fn dot(a: Three, b: Three) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// With the length 1, or as it is if it has none.
pub fn unit(a: Three) -> Three {
    let square = dot(a, a);
    if square > 0.0 {
        let factor = 1.0 / square.sqrt();
        a.map(|value| value * factor)
    } else {
        a
    }
}

fn color(bits: u32) -> Color {
    [0, 8, 16].map(|at| (bits >> at & 0xFF) as i32)
}

// How colours are multiplied and rounded, and the logarithm that is straight between the powers
// of 2, were measured in PPSSPP.

/// The product of two numbers up to 255 that stand for parts of 1.
fn times(a: i32, b: i32) -> i32 {
    ((2 * a + 1) * (2 * b + 1)) >> 10
}

/// A part of 1 as a number up to 255.
fn part(value: f32) -> i32 {
    ((value * 256.0) as i32).clamp(0, 255)
}

/// `x` to the power of `y`, nearly, for `x` from 0 to 1.
fn power(x: f32, y: f32) -> f32 {
    const ONE: i32 = 1.0_f32.to_bits() as i32;
    if y <= 0.0 {
        return 1.0;
    }
    if x <= 0.0 {
        return 0.0;
    }
    let logarithm = (x.to_bits() as i32 - ONE) as f32 * y;
    f32::from_bits(ONE.saturating_add(logarithm as i32).max(0) as u32)
}

struct Light {
    /// From the thing to the light, for one that is far away.
    place: Three,
    is_far: bool,
    is_spot: bool,
    has_specular: bool,
    is_powered: bool,
    direction: Three,
    fading: Three,
    exponent: f32,
    limit: f32,
    ambient: Color,
    diffuse: Color,
    specular: Color,
}

/// The lights of a drawing and the material they shine on.
pub struct Lights {
    lights: Vec<Light>,
    /// The way to the eye, which is far away in front of the picture.
    eye: Three,
    emissive: Color,
    ambient: Color,
    diffuse: Color,
    specular: Color,
    world: Color,
    alpha: i32,
    world_alpha: i32,
    shininess: f32,
    /// Which colours of the material vertices replace.
    from_vertex: u32,
    is_apart: bool,
}

impl Lights {
    pub fn new(state: &State) -> Self {
        let lights = (0..4)
            .filter(|i| state.is_on(cmd::LIGHT_ON + i))
            .map(|i| {
                let kind = state.get(cmd::LIGHT_TYPE + i);
                let place = state.floats(cmd::LIGHT_PLACE + 3 * i);
                let is_far = kind >> 8 & 3 == 0;
                let colors = cmd::LIGHT_COLOR + 3 * i;
                Light {
                    place: if is_far { unit(place) } else { place },
                    is_far,
                    is_spot: kind >> 8 & 3 >= 2,
                    has_specular: kind & 3 == 1,
                    is_powered: kind & 3 == 2,
                    direction: unit(state.floats(cmd::LIGHT_DIRECTION + 3 * i)),
                    fading: state.floats(cmd::LIGHT_FADING + 3 * i),
                    exponent: state.float(cmd::SPOT_EXPONENT + i),
                    limit: state.float(cmd::SPOT_LIMIT + i),
                    ambient: color(state.get(colors)),
                    diffuse: color(state.get(colors + 1)),
                    specular: color(state.get(colors + 2)),
                }
            })
            .collect();
        Self {
            lights,
            eye: unit([2, 5, 8].map(|i| state.view[i])),
            emissive: color(state.get(cmd::EMISSIVE)),
            ambient: color(state.get(cmd::AMBIENT)),
            diffuse: color(state.get(cmd::DIFFUSE)),
            specular: color(state.get(cmd::SPECULAR)),
            world: color(state.get(cmd::WORLD_AMBIENT)),
            alpha: (state.get(cmd::AMBIENT_ALPHA) & 0xFF) as i32,
            world_alpha: (state.get(cmd::WORLD_ALPHA) & 0xFF) as i32,
            shininess: float(state.get(cmd::SHININESS)),
            from_vertex: state.get(cmd::FROM_VERTEX) & 7,
            is_apart: state.is_on(cmd::SPECULAR_APART),
        }
    }

    /// The colour of a vertex, and what is added behind its texture.
    pub fn shine(&self, position: Three, normal: Three, own: Option<u32>) -> (u32, u32) {
        let (mut ambient, mut diffuse, mut specular) = (self.ambient, self.diffuse, self.specular);
        let mut alpha = self.alpha;
        if let Some(own) = own {
            let given = color(own);
            if self.from_vertex & 1 != 0 {
                ambient = given;
                alpha = (own >> 24) as i32;
            }
            if self.from_vertex & 2 != 0 {
                diffuse = given;
            }
            if self.from_vertex & 4 != 0 {
                specular = given;
            }
        }
        let mut sum: Color =
            std::array::from_fn(|i| self.emissive[i] + times(self.world[i], ambient[i]));
        let mut shine = [0; 3];
        for light in &self.lights {
            let mut strength = 1.0;
            let to_light = if light.is_far {
                light.place
            } else {
                let way: Three = std::array::from_fn(|i| light.place[i] - position[i]);
                let square = dot(way, way);
                let distance = square.sqrt();
                let [constant, linear, squared] = light.fading;
                let fading = constant + linear * distance + squared * square;
                strength = if fading > 0.0 {
                    (1.0 / fading).min(1.0)
                } else {
                    1.0
                };
                unit(way)
            };
            if light.is_spot {
                // The direction is given from the thing to the light, too (measured in PPSSPP).
                let angle = dot(light.direction, to_light);
                strength *= if angle >= light.limit {
                    power(angle, light.exponent)
                } else {
                    0.0
                };
            }
            if strength == 0.0 {
                continue;
            }
            let mut front = dot(normal, to_light).max(0.0);
            if light.is_powered {
                front = power(front, self.shininess);
            }
            let (near, lit) = (part(strength), part(strength * front));
            for i in 0..3 {
                sum[i] += times(times(light.ambient[i], ambient[i]), near);
                sum[i] += times(times(light.diffuse[i], diffuse[i]), lit);
            }
            if light.has_specular && front > 0.0 {
                let half = unit(std::array::from_fn(|i| to_light[i] + self.eye[i]));
                let shining = part(strength * power(dot(normal, half).max(0.0), self.shininess));
                for i in 0..3 {
                    shine[i] += times(times(light.specular[i], specular[i]), shining);
                }
            }
        }
        if !self.is_apart {
            for (sum, shine) in sum.iter_mut().zip(&mut shine) {
                *sum += std::mem::take(shine);
            }
        }
        let byte = |value: i32| value.min(255) as u8;
        let [red, green, blue] = sum.map(byte);
        let alpha = byte(times(alpha, self.world_alpha));
        let [r, g, b] = shine.map(byte);
        (
            u32::from_le_bytes([red, green, blue, alpha]),
            u32::from_le_bytes([r, g, b, 0]),
        )
    }

    /// Where a normal looks between two lights: places in a texture that shines.
    pub fn places(state: &State, position: Three, normal: Three) -> [f32; 2] {
        let which = state.get(cmd::SHINE_LIGHTS);
        [which & 3, which >> 8 & 3].map(|i| {
            let i = i as usize;
            let place = state.floats(cmd::LIGHT_PLACE + 3 * i);
            let way = if state.get(cmd::LIGHT_TYPE + i) >> 8 & 3 == 0 {
                place
            } else {
                std::array::from_fn(|i| place[i] - position[i])
            };
            (dot(unit(way), normal) + 1.0) * 0.5
        })
    }
}
