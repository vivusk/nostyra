//! Cuts polygons at the borders of the view volume.

/// A corner before the division by W.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct ClipVertex {
    pub position: [i32; 4],
    /// With 9 bits.
    pub color: [i32; 3],
    pub texture: [i32; 2],
}

nostyra_core_kit::state_fields!(ClipVertex: position, color, texture);

/// A quadrilateral cut at six planes.
pub const MOST: usize = 10;

pub struct Shape {
    pub corners: [ClipVertex; MOST],
    pub count: usize,
}

/// Which planes a corner lies behind: two bits for each axis.
#[inline(always)]
pub fn outside([x, y, z, w]: [i32; 4]) -> u32 {
    let (x, y, z, w) = (i64::from(x), i64::from(y), i64::from(z), i64::from(w));
    u32::from(x > w)
        | u32::from(x < -w) << 1
        | u32::from(y > w) << 2
        | u32::from(y < -w) << 3
        | u32::from(z > w) << 4
        | u32::from(z < -w) << 5
}

fn between(inner: &ClipVertex, outer: &ClipVertex, axis: usize, sign: i64) -> ClipVertex {
    let distance = |v: &ClipVertex| i64::from(v.position[3]) - sign * i64::from(v.position[axis]);
    let (near, far) = (distance(inner), distance(outer));
    let whole = near - far;
    let mix = |a: i32, b: i32| {
        if whole == 0 {
            a
        } else {
            let way = i128::from(b as i64 - a as i64) * i128::from(near) / i128::from(whole);
            a.wrapping_add(way as i32)
        }
    };
    let mut result = ClipVertex {
        position: std::array::from_fn(|i| mix(inner.position[i], outer.position[i])),
        color: std::array::from_fn(|i| mix(inner.color[i], outer.color[i])),
        texture: std::array::from_fn(|i| mix(inner.texture[i], outer.texture[i])),
    };
    // Exactly on the plane.
    result.position[axis] = (sign * i64::from(result.position[3])) as i32;
    result
}

/// Cuts at the planes in `planes`, a combination of what `outside` gives for the corners.
pub fn clip(shape: &mut Shape, planes: u32) {
    for (axis, sign, bit) in [
        (2, 1, 4),
        (2, -1, 5),
        (1, 1, 2),
        (1, -1, 3),
        (0, 1, 0),
        (0, -1, 1),
    ] {
        if planes >> bit & 1 == 0 {
            continue;
        }
        let is_out = |v: &ClipVertex| sign * i64::from(v.position[axis]) > i64::from(v.position[3]);
        let mut cut = Shape {
            corners: [ClipVertex::default(); MOST],
            count: 0,
        };
        let mut add = |vertex| {
            if let Some(place) = cut.corners.get_mut(cut.count) {
                *place = vertex;
                cut.count += 1;
            }
        };
        let corners = &shape.corners[..shape.count];
        for (i, vertex) in corners.iter().enumerate() {
            let before = &corners[(i + corners.len() - 1) % corners.len()];
            match (is_out(before), is_out(vertex)) {
                (false, false) => add(*vertex),
                (false, true) => add(between(before, vertex, axis, sign)),
                (true, false) => {
                    add(between(vertex, before, axis, sign));
                    add(*vertex);
                }
                (true, true) => {}
            }
        }
        *shape = cut;
        if shape.count == 0 {
            return;
        }
    }
}

/// Whether any part of a side is inside of the view volume.
pub fn is_visible(side: [[i32; 4]; 4]) -> bool {
    let planes = side.map(outside);
    if planes[0] & planes[1] & planes[2] & planes[3] != 0 {
        return false;
    }
    let mut shape = Shape {
        corners: [ClipVertex::default(); MOST],
        count: 4,
    };
    for (corner, position) in shape.corners.iter_mut().zip(side) {
        corner.position = position;
    }
    clip(&mut shape, planes.into_iter().fold(0, |all, one| all | one));
    shape.count != 0
}
