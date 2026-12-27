//! Fixed parts of the drawing: blending, depth, samplers, and copies of the frame buffer.

use crate::scene::{Raster, VERTEX_HEAD};

pub const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Copies a part of the frame buffer, changed into what a texture of the wanted format
/// would show; and clears a part of it. `bits` and `back` keep depths as they are in a
/// picture's four bytes, for saved states.
pub const COPY_SHADER: &str = r"
struct Copy { rect: vec4<f32>, colour: vec4<f32>, how: vec4<u32> };
@group(0) @binding(0) var<uniform> c: Copy;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var smooth_one: sampler;
struct Out { @builtin(position) position: vec4<f32>, @location(0) at: vec2<f32> };
@vertex fn corner(@builtin(vertex_index) i: u32) -> Out {
  let p = vec2<f32>(f32(i & 1u) * 2.0, f32(i >> 1u) * 2.0);
  var out: Out;
  out.position = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, c.colour.w, 1.0);
  out.at = c.rect.xy + p * c.rect.zw;
  return out;
}
@fragment fn clear(in: Out) -> @location(0) vec4<f32> {
  return c.rect;
}
@fragment fn colours(in: Out) -> @location(0) vec4<f32> {
  var x = textureSampleLevel(picture, smooth_one, in.at, 0.0);
  if (c.how.z == 0u) { x.w = 1.0; }
  if (c.how.y != 0u) {
    let y = dot(x.xyz, vec3<f32>(0.257, 0.504, 0.098)) + 16.0 / 255.0;
    x = vec4<f32>(y, y, y, x.w);
  }
  switch (c.how.x) {
    case 0u, 1u, 8u: { return x.xxxx; }
    case 2u, 3u: { return x.xxxw; }
    case 4u: { return vec4<f32>(x.xyz, 1.0); }
    case 7u: { return x.wwww; }
    case 9u: { return x.yyyy; }
    case 10u: { return x.zzzz; }
    case 11u: { return x.xxxy; }
    case 12u: { return x.yyyz; }
    default: { return x; }
  }
}
// The three bytes of a depth lie where red, green and blue are in a copy of colours.
@fragment fn depths(in: Out) -> @location(0) vec4<f32> {
  let size = vec2<f32>(textureDimensions(depth));
  let z = u32(clamp(textureLoad(depth, vec2<i32>(in.at * size), 0) * 16777216.0, 0.0, 16777215.0));
  let high = f32(z >> 16u) / 255.0;
  let middle = f32((z >> 8u) & 255u) / 255.0;
  let low = f32(z & 255u) / 255.0;
  switch (c.how.x) {
    case 3u, 11u: { return vec4<f32>(high, high, high, middle); }
    case 6u: { return vec4<f32>(high, middle, low, 1.0); }
    case 9u: { return vec4<f32>(middle); }
    case 10u: { return vec4<f32>(low); }
    case 12u: { return vec4<f32>(middle, middle, middle, low); }
    default: { return vec4<f32>(high); }
  }
}
@fragment fn bits(in: Out) -> @location(0) vec4<f32> {
  let size = vec2<f32>(textureDimensions(depth));
  return unpack4x8unorm(bitcast<u32>(textureLoad(depth, vec2<i32>(in.at * size), 0)));
}
struct Back { @location(0) colour: vec4<f32>, @builtin(frag_depth) depth: f32 };
@fragment fn back(in: Out) -> Back {
  let size = vec2<f32>(textureDimensions(picture));
  let x = textureLoad(picture, vec2<i32>(in.at * size), 0);
  return Back(vec4<f32>(0.0), clamp(bitcast<f32>(pack4x8unorm(x)), 0.0, 1.0));
}
";

pub fn compare(function: u32) -> wgpu::CompareFunction {
    use wgpu::CompareFunction as C;
    [
        C::Never,
        C::Less,
        C::Equal,
        C::LessEqual,
        C::Greater,
        C::NotEqual,
        C::GreaterEqual,
        C::Always,
    ][(function & 7) as usize]
}

fn factor(number: u32, source: bool, alpha: bool) -> wgpu::BlendFactor {
    use wgpu::BlendFactor as F;
    match (number & 7, source) {
        (0, _) => F::Zero,
        (1, _) => F::One,
        (2, true) => F::Dst,
        (3, true) => F::OneMinusDst,
        (2, false) => F::Src,
        (3, false) => F::OneMinusSrc,
        (4, _) => F::SrcAlpha,
        (5, _) => F::OneMinusSrcAlpha,
        // Without alpha in the frame buffer it counts as one.
        (6, _) if alpha => F::DstAlpha,
        (6, _) => F::One,
        _ if alpha => F::OneMinusDstAlpha,
        _ => F::Zero,
    }
}

/// An operation on the bits of the picture and of what is drawn, as factors for both. That is
/// right where one of them has no bit set or all; WebGPU has nothing better.
fn logic(operation: u32) -> Option<(wgpu::BlendFactor, wgpu::BlendFactor)> {
    use wgpu::BlendFactor as F;
    Some(match operation {
        // Nothing is left; and; only where the picture has none; and with the opposite.
        0 => (F::Zero, F::Zero),
        1 => (F::Dst, F::Zero),
        2 => (F::OneMinusDst, F::Zero),
        4 => (F::Zero, F::OneMinusSrc),
        // The picture stays.
        5 => (F::Zero, F::One),
        // Either; one of both.
        6 => (F::OneMinusDst, F::OneMinusSrc),
        7 => (F::One, F::OneMinusSrc),
        // The others begin with an opposite that no factor gives; a copy needs none.
        _ => return None,
    })
}

pub fn target(raster: &Raster) -> wgpu::ColorTargetState {
    let mode = raster.blend;
    let part = |src, dst, operation| wgpu::BlendComponent {
        src_factor: src,
        dst_factor: dst,
        operation,
    };
    let operation = raster.logic && mode & 1 == 0 && mode & 2 != 0;
    let blend = if operation {
        logic(mode >> 12 & 15).map(|(src, dst)| {
            let part = part(src, dst, wgpu::BlendOperation::Add);
            wgpu::BlendState {
                color: part,
                alpha: part,
            }
        })
    } else if mode >> 11 & 1 != 0 {
        use wgpu::BlendFactor::One;
        let part = part(One, One, wgpu::BlendOperation::ReverseSubtract);
        Some(wgpu::BlendState {
            color: part,
            alpha: part,
        })
    } else if mode & 1 != 0 {
        let part = part(
            factor(mode >> 8, true, raster.alpha),
            factor(mode >> 5, false, raster.alpha),
            wgpu::BlendOperation::Add,
        );
        Some(wgpu::BlendState {
            color: part,
            alpha: part,
        })
    } else {
        None
    };
    let mut write_mask = wgpu::ColorWrites::empty();
    // Logic operation 5 leaves the picture as it is.
    if mode & 3 != 2 || mode >> 12 & 15 != 5 {
        if mode >> 3 & 1 != 0 {
            write_mask |= wgpu::ColorWrites::COLOR;
        }
        if mode >> 4 & 1 != 0 && raster.alpha {
            write_mask |= wgpu::ColorWrites::ALPHA;
        }
    }
    wgpu::ColorTargetState {
        format: COLOUR,
        blend,
        write_mask,
    }
}

pub fn depth_state(raster: &Raster) -> wgpu::DepthStencilState {
    let on = raster.depth & 1 != 0;
    wgpu::DepthStencilState {
        format: DEPTH,
        depth_write_enabled: Some(on && raster.depth >> 4 & 1 != 0),
        depth_compare: Some(if on {
            compare(raster.depth >> 1)
        } else {
            wgpu::CompareFunction::Always
        }),
        stencil: Default::default(),
        bias: Default::default(),
    }
}

pub fn sampler(device: &wgpu::Device, mode: u32) -> wgpu::Sampler {
    let wrap = |bits: u32| match bits & 3 {
        0 => wgpu::AddressMode::ClampToEdge,
        1 => wgpu::AddressMode::Repeat,
        _ => wgpu::AddressMode::MirrorRepeat,
    };
    let filter = |linear: bool| {
        if linear {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        }
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: None,
        address_mode_u: wrap(mode),
        address_mode_v: wrap(mode >> 2),
        mag_filter: filter(mode >> 4 & 1 != 0),
        min_filter: filter(mode >> 7 & 1 != 0),
        mipmap_filter: if mode >> 5 & 3 == 2 {
            wgpu::MipmapFilterMode::Linear
        } else {
            wgpu::MipmapFilterMode::Nearest
        },
        ..Default::default()
    })
}

/// The attributes of a vertex with so many texture coordinates, and of a line's or a
/// point's corner.
pub fn attributes(coordinates: usize, wide: bool) -> Vec<wgpu::VertexAttribute> {
    use wgpu::VertexFormat as F;
    let mut list = vec![
        (F::Float32x3, 0),
        (F::Float32x3, 12),
        (F::Unorm8x4, 24),
        (F::Unorm8x4, 28),
        (F::Uint32, 32),
        (F::Uint32x2, 36),
    ];
    for i in 0..coordinates {
        list.push((F::Float32x2, (VERTEX_HEAD + 8 * i) as u64));
    }
    if wide {
        let at = (VERTEX_HEAD + 8 * coordinates) as u64;
        list.extend([(F::Float32x3, at), (F::Float32x4, at + 12)]);
    }
    list.iter()
        .enumerate()
        .map(|(i, &(format, offset))| wgpu::VertexAttribute {
            format,
            offset,
            shader_location: i as u32,
        })
        .collect()
}
