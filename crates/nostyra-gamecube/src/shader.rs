//! Writes the shader for a state of the graphics processor: transform, lighting and
//! texture coordinates for the vertices; the chain of colour stages for the pixels, in
//! whole numbers as the console calculates.

use std::fmt::Write;

use crate::scene::ShaderKey;
use crate::wide;

/// Rows of the vertex constants.
pub mod rows {
    pub const NORMALS: usize = 64;
    pub const POST: usize = 96;
    pub const LIGHTS: usize = 160;
    pub const AMBIENT: usize = 200;
    pub const MATERIAL: usize = 202;
    pub const PROJECTION: usize = 204;
    pub const VIEW: usize = 206;
    // Pixel constants.
    pub const REGISTERS: usize = 0;
    pub const KONSTANTS: usize = 4;
    /// Size of coordinate i in texels, and one through the texture's size.
    pub const SIZES: usize = 8;
    /// The alpha test's references, then the fog's numbers.
    pub const ALPHA: usize = 16;
    pub const FOG_COLOUR: usize = 17;
    pub const FOG: usize = 18;
    pub const INDIRECT: usize = 19;
    pub const INDIRECT_SCALE: usize = 25;
    pub const BIAS: usize = 29;
}

const HEAD: &str = r"
struct VertexConstants { r: array<vec4<f32>, 208> };
struct PixelConstants { r: array<vec4<f32>, 32> };
@group(0) @binding(0) var<uniform> v: VertexConstants;
@group(0) @binding(1) var<uniform> p: PixelConstants;
@group(1) @binding(0) var t0: texture_2d<f32>;
@group(1) @binding(1) var t1: texture_2d<f32>;
@group(1) @binding(2) var t2: texture_2d<f32>;
@group(1) @binding(3) var t3: texture_2d<f32>;
@group(1) @binding(4) var t4: texture_2d<f32>;
@group(1) @binding(5) var t5: texture_2d<f32>;
@group(1) @binding(6) var t6: texture_2d<f32>;
@group(1) @binding(7) var t7: texture_2d<f32>;
@group(1) @binding(8) var s0: sampler;
@group(1) @binding(9) var s1: sampler;
@group(1) @binding(10) var s2: sampler;
@group(1) @binding(11) var s3: sampler;
@group(1) @binding(12) var s4: sampler;
@group(1) @binding(13) var s5: sampler;
@group(1) @binding(14) var s6: sampler;
@group(1) @binding(15) var s7: sampler;

fn row(at: u32, x: vec4<f32>) -> f32 { return dot(v.r[at], x); }
fn rgba(x: vec4<f32>) -> vec4<i32> { return vec4<i32>(round(x * 255.0)); }

fn moved(position: vec3<f32>, m: u32) -> vec3<f32> {
  let at = vec4<f32>(position, 1.0);
  return vec3<f32>(row(m, at), row(m + 1u, at), row(m + 2u, at));
}
fn projected(place: vec3<f32>) -> vec4<f32> {
  let a = v.r[204];
  let b = v.r[205];
  var clip: vec4<f32>;
  if (b.z == 0.0) {
    clip = vec4<f32>(a.x * place.x + a.y * place.z, a.z * place.y + a.w * place.z, b.x * place.z + b.y, -place.z);
  } else {
    clip = vec4<f32>(a.x * place.x + a.y, a.z * place.y + a.w, b.x * place.z + b.y, 1.0);
  }
  let w = clip.w;
  let s = v.r[206];
  let d = v.r[207];
  var depth = clip.z * d.x + d.y * w;
  // Inside the view the depth is held to its 24 bits.
  if (clip.z <= 0.0) { depth = min(depth, w * 0.99999994); }
  return vec4<f32>(clip.x * s.x + s.y * w, clip.y * s.z + s.w * w, depth, w);
}
";

/// Moves the corners of a line apart, across the direction it mostly has.
const LINE: &str = r"
  let dots = vec2<f32>(320.0, 264.0);
  let there = projected(moved(in.other, u32(in.corner.w)));
  let way = abs((there.xy / there.w - out.position.xy / w) * dots);
  let across = select(vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0), way.x > way.y);
  out.position += vec4<f32>(across * in.corner.x * in.corner.z / dots * w, 0.0, 0.0);
";

/// A point is a square, with its texture's first line above.
const POINT: &str = r"
  let dots = vec2<f32>(320.0, -264.0);
  out.position += vec4<f32>(in.corner.xy * in.corner.z / dots * w, 0.0, 0.0);
";

pub fn source(key: &ShaderKey) -> String {
    let mut out = String::from(HEAD);
    vertex(key, &mut out);
    pixel(key, &mut out);
    out
}

fn vertex(key: &ShaderKey, out: &mut String) {
    let n = key.coordinates as usize;
    out.push_str("struct In {\n  @location(0) position: vec3<f32>,\n  @location(1) normal: vec3<f32>,\n  @location(2) c0: vec4<f32>,\n  @location(3) c1: vec4<f32>,\n  @location(4) matrix: u32,\n  @location(5) texture_matrices: vec2<u32>,\n");
    for i in 0..n {
        let _ = writeln!(out, "  @location({}) x{i}: vec2<f32>,", 6 + i);
    }
    if key.wide != 0 {
        let _ = writeln!(
            out,
            "  @location({}) other: vec3<f32>,\n  @location({}) corner: vec4<f32>,",
            6 + n,
            7 + n
        );
    }
    out.push_str("};\nstruct Out {\n  @builtin(position) position: vec4<f32>,\n  @location(0) c0: vec4<f32>,\n  @location(1) c1: vec4<f32>,\n");
    for i in 0..n {
        let _ = writeln!(out, "  @location({}) x{i}: vec3<f32>,", 2 + i);
    }
    out.push_str(
        r"};
@vertex fn vertex(in: In) -> Out {
  var out: Out;
  let m = in.matrix;
  let place = moved(in.position, m);
  let nm = 64u + (m & 31u);
  let n = vec3<f32>(dot(v.r[nm].xyz, in.normal), dot(v.r[nm + 1u].xyz, in.normal), dot(v.r[nm + 2u].xyz, in.normal));
  let normal = n / max(length(n), 1e-20);
  out.position = projected(place);
  let w = out.position.w;
",
    );
    for i in 0..2 {
        lighting(key, i, out);
    }
    for i in 0..n {
        texture_coordinate(key, i, out);
        if key.wide >> (8 + i) & 1 != 0 {
            let _ = writeln!(
                out,
                "  out.x{i} += vec3<f32>(max(in.corner.xy, vec2<f32>(0.0)) * in.corner.w * out.x{i}.z, 0.0);"
            );
        }
    }
    out.push_str(match key.wide & 3 {
        wide::LINE => LINE,
        wide::POINT => POINT,
        _ => "",
    });
    out.push_str("  return out;\n}\n");
}

fn lighting(key: &ShaderKey, i: usize, out: &mut String) {
    let brought = key.vertex_colours >> i & 1 != 0;
    if i >= key.channels as usize {
        // Without channels the vertex colour goes through.
        let _ = writeln!(
            out,
            "  out.c{i} = {};",
            if brought {
                format!("in.c{i}")
            } else {
                "vec4<f32>(1.0)".into()
            }
        );
        return;
    }
    let _ = writeln!(out, "  var l{i}r = vec3<f32>(1.0);\n  var l{i}a = 1.0;");
    for (control, part) in [(key.lighting[i], "xyz"), (key.lighting[2 + i], "w")] {
        let vector = part == "xyz";
        let own = |from_vertex: bool, register: usize| {
            if from_vertex {
                format!("in.c{i}.{part}")
            } else {
                format!("v.r[{}].{part}", register + i)
            }
        };
        let material = own(control & 1 != 0, rows::MATERIAL);
        if control & 2 == 0 {
            let _ = writeln!(
                out,
                "  l{i}{} = {material};",
                if vector { "r" } else { "a" }
            );
            continue;
        }
        let ambient = own(control & 0x40 != 0, rows::AMBIENT);
        let sum = format!("sum{i}{}", if vector { "c" } else { "a" });
        let _ = writeln!(out, "  var {sum} = {ambient};");
        let lights = control >> 2 & 15 | (control >> 11 & 15) << 4;
        for light in (0..8).filter(|l| lights >> l & 1 != 0) {
            let at = rows::LIGHTS + light * 5;
            let _ = writeln!(out, "  {{\n    let way = v.r[{}].xyz - place;\n    let far2 = dot(way, way);\n    let to = way / max(sqrt(far2), 1e-20);", at + 3);
            let spot = control >> 10 & 1 != 0;
            if control >> 9 & 1 == 0 {
                out.push_str("    let fade = 1.0;\n    let facing = dot(normal, to);\n");
            } else if spot {
                let _ = writeln!(out, "    let c = max(0.0, dot(to, v.r[{0}].xyz));\n    let far = sqrt(far2);\n    let fade = max(0.0, dot(v.r[{1}].xyz, vec3<f32>(1.0, c, c * c))) / dot(v.r[{2}].xyz, vec3<f32>(1.0, far, far2));\n    let facing = dot(normal, to);", at + 4, at + 1, at + 2);
            } else {
                let _ = writeln!(out, "    let facing = dot(normal, normalize(v.r[{0}].xyz));\n    let c = select(0.0, max(0.0, dot(normal, v.r[{3}].xyz)), facing >= 0.0);\n    let fade = max(0.0, dot(v.r[{1}].xyz, vec3<f32>(1.0, c, c * c))) / dot(v.r[{2}].xyz, vec3<f32>(1.0, c, c * c));", at + 3, at + 1, at + 2, at + 4);
            }
            let diffuse = match control >> 7 & 3 {
                0 => "1.0",
                1 => "facing",
                _ => "max(facing, 0.0)",
            };
            let _ = writeln!(
                out,
                "    {sum} += v.r[{at}].{part} * (fade * {diffuse});\n  }}"
            );
        }
        let (zero, one) = if vector {
            ("vec3<f32>(0.0)", "vec3<f32>(1.0)")
        } else {
            ("0.0", "1.0")
        };
        let _ = writeln!(
            out,
            "  l{i}{} = {material} * clamp({sum}, {zero}, {one});",
            if vector { "r" } else { "a" }
        );
    }
    let _ = writeln!(out, "  out.c{i} = vec4<f32>(l{i}r, l{i}a);");
}

fn texture_coordinate(key: &ShaderKey, i: usize, out: &mut String) {
    let how = key.texgens[i];
    let kind = how >> 4 & 7;
    if kind == 2 || kind == 3 {
        let c = kind - 2;
        let _ = writeln!(out, "  out.x{i} = vec3<f32>(out.c{c}.xy, 1.0);");
        return;
    }
    let source = match how >> 7 & 31 {
        0 => "vec4<f32>(in.position, 1.0)".to_string(),
        1 => "vec4<f32>(in.normal, 1.0)".to_string(),
        n @ 5..=12 if n - 5 < u32::from(key.coordinates) => {
            format!("vec4<f32>(in.x{}, 1.0, 1.0)", n - 5)
        }
        _ => "vec4<f32>(0.0, 0.0, 1.0, 1.0)".to_string(),
    };
    let _ = writeln!(
        out,
        "  {{\n    let origin = {source};\n    let m = (in.texture_matrices[{}] >> {}u) & 63u;",
        i / 4,
        i % 4 * 8
    );
    let third = if how >> 1 & 1 != 0 {
        "row(m + 2u, origin)"
    } else {
        "1.0"
    };
    let _ = writeln!(
        out,
        "    var x = vec3<f32>(row(m, origin), row(m + 1u, origin), {third});"
    );
    if key.dual {
        let post = key.post[i];
        if post >> 8 & 1 != 0 {
            out.push_str("    x = x / max(length(x), 1e-20);\n");
        }
        let at = rows::POST as u32 + (post & 63);
        let _ = writeln!(out, "    let y = vec4<f32>(x, 1.0);\n    x = vec3<f32>(row({at}u, y), row({}u, y), row({}u, y));", rows::POST as u32 + ((post + 1) & 63), rows::POST as u32 + ((post + 2) & 63));
    }
    let _ = writeln!(out, "    out.x{i} = x;\n  }}");
}

const COLOURS: [&str; 16] = [
    "r0.xyz",
    "r0.www",
    "r1.xyz",
    "r1.www",
    "r2.xyz",
    "r2.www",
    "r3.xyz",
    "r3.www",
    "tex.xyz",
    "tex.www",
    "ras.xyz",
    "ras.www",
    "vec3<i32>(255)",
    "vec3<i32>(128)",
    "konst.xyz",
    "vec3<i32>(0)",
];
const ALPHAS: [&str; 8] = [
    "r0.w", "r1.w", "r2.w", "r3.w", "tex.w", "ras.w", "konst.w", "0",
];
const CONSTANT: [i32; 8] = [255, 223, 191, 159, 128, 96, 64, 32];

fn swizzle(key: &ShaderKey, table: u32) -> String {
    let (a, b) = (
        key.constants[table as usize * 2],
        key.constants[table as usize * 2 + 1],
    );
    [a & 3, a >> 2 & 3, b & 3, b >> 2 & 3]
        .iter()
        .map(|&c| ['x', 'y', 'z', 'w'][c as usize])
        .collect()
}

fn pixel(key: &ShaderKey, out: &mut String) {
    let n = key.coordinates as usize;
    let depth = key.depth_texture >> 2 & 3 != 0;
    let _ = writeln!(
        out,
        "struct Pixel {{ @location(0) colour: vec4<f32>, {} }};\n@fragment fn pixel(in: Out) -> Pixel {{\n  var out: Pixel;",
        if depth { "@builtin(frag_depth) depth: f32," } else { "" }
    );
    for i in 0..4 {
        let _ = writeln!(out, "  var r{i} = vec4<i32>(p.r[{i}]);");
    }
    out.push_str("  let c0 = rgba(clamp(in.c0, vec4<f32>(0.0), vec4<f32>(1.0)));\n  let c1 = rgba(clamp(in.c1, vec4<f32>(0.0), vec4<f32>(1.0)));\n  var tex = vec4<i32>(255);\n  var ras = vec4<i32>(0);\n  var konst = vec4<i32>(0);\n  var bent = vec2<f32>(0.0);\n  var raw = vec4<i32>(0);\n");
    for i in 0..n {
        let _ = writeln!(out, "  let q{i} = select(in.x{i}.z, 1.0, in.x{i}.z == 0.0);\n  let x{i} = in.x{i}.xy / q{i} * p.r[{}].xy;", rows::SIZES + i);
    }
    for i in 0..key.indirect_stages as usize {
        let order = key.indirect_orders >> (6 * i);
        let (map, coordinate) = (order & 7, (order >> 3 & 7) as usize);
        if coordinate < n {
            let _ = writeln!(out, "  let bump{i} = rgba(textureSampleBias(t{map}, s{map}, x{coordinate} * p.r[{}].xy * p.r[{}].zw, 0.0)).wzy;", rows::INDIRECT_SCALE + i, rows::SIZES + map as usize);
        } else {
            let _ = writeln!(out, "  let bump{i} = vec3<i32>(0);");
        }
    }
    for i in 0..key.stages as usize {
        stage(key, i, out);
    }
    // The last stage's registers are the result.
    let last = key.stages.max(1) as usize - 1;
    let _ = writeln!(
        out,
        "  let colour = r{}.xyz & vec3<i32>(255);\n  let alpha = r{}.w & 255;",
        key.colour_env[last] >> 22 & 3,
        key.alpha_env[last] >> 22 & 3
    );
    let test = |function: u32, reference: &str| match function {
        0 => "false".to_string(),
        7 => "true".to_string(),
        f => format!(
            "alpha {} i32(p.r[16].{reference})",
            ["", "<", "==", "<=", ">", "!=", ">="][f as usize]
        ),
    };
    let (first, second) = (
        test(key.alpha_test >> 16 & 7, "x"),
        test(key.alpha_test >> 19 & 7, "y"),
    );
    let join = ["&&", "||", "!=", "=="][(key.alpha_test >> 22 & 3) as usize];
    let passes = format!("({first}) {join} ({second})");
    if passes != "(true) && (true)" {
        let _ = writeln!(out, "  if (!({passes})) {{ discard; }}");
    }
    if depth {
        out.push_str(depth_texture(key));
    }
    if key.fog >> 21 & 7 != 0 {
        fog(key, out);
    } else {
        out.push_str("  let shown = vec3<f32>(colour) / 255.0;\n");
    }
    let alpha = if key.fixed_alpha {
        "p.r[17].w"
    } else {
        "f32(alpha) / 255.0"
    };
    let _ = writeln!(
        out,
        "  out.colour = vec4<f32>(shown, {alpha});\n  return out;\n}}"
    );
}

/// The last texture's texel replaces the depth or is added to it.
fn depth_texture(key: &ShaderKey) -> &'static str {
    let add = key.depth_texture >> 2 & 3 == 1;
    match (key.depth_texture & 3, add) {
        (0, false) => "  out.depth = f32((raw.w + i32(p.r[16].z)) & 0xFFFFFF) / 16777216.0;\n",
        (1, false) => "  out.depth = f32((raw.w * 256 + raw.x + i32(p.r[16].z)) & 0xFFFFFF) / 16777216.0;\n",
        (_, false) => "  out.depth = f32((raw.x * 65536 + raw.y * 256 + raw.z + i32(p.r[16].z)) & 0xFFFFFF) / 16777216.0;\n",
        _ => "  out.depth = in.position.z;\n",
    }
}

fn fog(key: &ShaderKey, out: &mut String) {
    out.push_str("  let z = in.position.z * 16777216.0;\n");
    if key.fog >> 20 & 1 == 0 {
        out.push_str("  let ze = p.r[18].x * 16777216.0 / (p.r[18].y - floor(z / p.r[18].w));\n");
    } else {
        out.push_str("  let ze = p.r[18].x * z / 16777216.0;\n");
    }
    out.push_str("  let depth = clamp(ze - p.r[18].z, 0.0, 1.0);\n");
    out.push_str(match key.fog >> 21 & 7 {
        4 => "  let fog = 1.0 - exp2(-8.0 * depth);\n",
        5 => "  let fog = 1.0 - exp2(-8.0 * depth * depth);\n",
        6 => "  let fog = exp2(-8.0 * (1.0 - depth));\n",
        7 => "  let fog = exp2(-8.0 * (1.0 - depth) * (1.0 - depth));\n",
        _ => "  let fog = depth;\n",
    });
    out.push_str("  let shown = mix(vec3<f32>(colour) / 255.0, p.r[17].xyz, fog);\n");
}

fn stage(key: &ShaderKey, i: usize, out: &mut String) {
    let order = key.orders[i / 2] >> (12 * (i % 2));
    let (map, coordinate) = (order & 7, (order >> 3 & 7) as usize);
    let (colour, alpha) = (key.colour_env[i], key.alpha_env[i]);
    let n = key.coordinates as usize;
    out.push_str("  {\n");
    let place = if coordinate < n {
        format!("x{coordinate}")
    } else {
        "vec2<f32>(0.0)".into()
    };
    indirect(key, i, &place, out);
    if order >> 6 & 1 != 0 {
        let _ = writeln!(out, "    raw = rgba(textureSampleBias(t{map}, s{map}, at * p.r[{}].zw, p.r[{}].{}));\n    tex = raw.{};", rows::SIZES + map as usize, rows::BIAS + map as usize / 4, ['x', 'y', 'z', 'w'][map as usize % 4], swizzle(key, alpha >> 2 & 3));
    } else {
        out.push_str("    tex = vec4<i32>(255);\n");
    }
    let raster = match order >> 7 & 7 {
        0 => "c0",
        1 => "c1",
        5 | 6 => "vec4<i32>(bump_alpha)",
        _ => "vec4<i32>(0)",
    };
    let _ = writeln!(
        out,
        "    let lit = {raster};\n    ras = lit.{};",
        swizzle(key, alpha & 3)
    );
    let chosen = key.constants[i / 2] >> (4 + 10 * (i % 2));
    let (kc, ka) = (chosen & 31, chosen >> 5 & 31);
    let k = |n: u32| format!("p.r[{}]", rows::KONSTANTS as u32 + (n & 3));
    let part = |n: u32| ["x", "y", "z", "w"][(n >> 2 & 3) as usize];
    let kc = match kc {
        0..=7 => format!("vec3<i32>({})", CONSTANT[kc as usize]),
        12..=15 => format!("vec3<i32>({}.xyz)", k(kc)),
        16..=31 => format!("vec3<i32>(i32({}.{}))", k(kc), part(kc)),
        _ => "vec3<i32>(0)".into(),
    };
    let ka = match ka {
        0..=7 => CONSTANT[ka as usize].to_string(),
        16..=31 => format!("i32({}.{})", k(ka), part(ka)),
        _ => "0".into(),
    };
    let _ = writeln!(out, "    konst = vec4<i32>({kc}, {ka});");
    let pick = |shift: u32| COLOURS[(colour >> shift & 15) as usize];
    let _ = writeln!(out, "    let ca = ({}) & vec3<i32>(255);\n    let cb = ({}) & vec3<i32>(255);\n    let cc = ({}) & vec3<i32>(255);\n    let cd = {};", pick(12), pick(8), pick(4), pick(0));
    let pick = |shift: u32| ALPHAS[(alpha >> shift & 7) as usize];
    let _ = writeln!(out, "    let aa = ({}) & 255;\n    let ab = ({}) & 255;\n    let ac = ({}) & 255;\n    let ad = {};", pick(13), pick(10), pick(7), pick(4));
    let new_colour = combine(colour, "vec3<i32>", ["ca", "cb", "cc", "cd"], false);
    let new_alpha = combine(alpha, "i32", ["aa", "ab", "ac", "ad"], true);
    let _ = writeln!(out, "    let nc = {new_colour};\n    let na = {new_alpha};\n    r{0} = vec4<i32>(nc, r{0}.w);\n    r{1}.w = na;\n  }}", colour >> 22 & 3, alpha >> 22 & 3);
}

/// One half of a stage: a mix of a and b by c, added to d, or a comparison.
fn combine(env: u32, kind: &str, [a, b, c, d]: [&str; 4], alpha: bool) -> String {
    let (bias, subtract, clamp, scale) =
        (env >> 16 & 3, env >> 18 & 1, env >> 19 & 1, env >> 20 & 3);
    let value = if bias == 3 {
        let relation = if subtract != 0 { "==" } else { ">" };
        let (left, right) = match (scale, alpha) {
            (0, _) => ("ca.x", "cb.x"),
            (1, _) => ("(ca.y * 256 + ca.x)", "(cb.y * 256 + cb.x)"),
            (2, _) => (
                "(ca.z * 65536 + ca.y * 256 + ca.x)",
                "(cb.z * 65536 + cb.y * 256 + cb.x)",
            ),
            _ => (a, b),
        };
        format!("{d} + select({kind}(0), {c}, {left} {relation} {right})")
    } else {
        let bias = [0, 128, -128][bias as usize];
        let sign = if subtract != 0 { "-" } else { "+" };
        let (shift, half) = match scale {
            1 => (1, 0),
            2 => (2, 0),
            3 => (0, 1),
            _ => (0, 0),
        };
        let round = if scale == 3 { 0 } else { 128 };
        format!("(((({d}) + {kind}({bias})) << {kind2}({shift}u)) {sign} ((((((({a}) << {kind2}(8u)) + (({b}) - ({a})) * (({c}) + (({c}) >> {kind2}(7u)))) << {kind2}({shift}u)) + {kind}({round})) >> {kind2}(8u)))) >> {kind2}({half}u)", kind2 = if alpha { "u32" } else { "vec3<u32>" })
    };
    let (low, high) = if clamp != 0 { (0, 255) } else { (-1024, 1023) };
    format!("clamp({value}, {kind}({low}), {kind}({high}))")
}

/// Moves a stage's texture coordinate by what another texture says.
fn indirect(key: &ShaderKey, i: usize, place: &str, out: &mut String) {
    let how = key.indirect[i];
    let from = how & 3;
    if how & 0x1F_FFFF == 0 || from >= u32::from(key.indirect_stages) {
        let _ = writeln!(
            out,
            "    let bump_alpha = 0;\n    let at = {place};\n    bent = at;"
        );
        return;
    }
    let format = how >> 2 & 3;
    let bits = [255, 31, 15, 7][format as usize];
    let bias = if format == 0 { -128 } else { 1 };
    let parts: Vec<String> = (0..3)
        .map(|b| {
            if how >> (4 + b) & 1 != 0 {
                bias.to_string()
            } else {
                "0".into()
            }
        })
        .collect();
    let _ = writeln!(
        out,
        "    let moved = vec3<f32>((bump{from} & vec3<i32>({bits})) + vec3<i32>({}));",
        parts.join(", ")
    );
    let alpha = match how >> 7 & 3 {
        0 => "0".to_string(),
        n => format!("bump{from}.{} & 248", ["x", "y", "z"][n as usize - 1]),
    };
    let _ = writeln!(out, "    let bump_alpha = {alpha};");
    let matrix = how >> 9 & 3;
    let shift = if matrix == 0 {
        "vec2<f32>(0.0)".to_string()
    } else {
        let at = rows::INDIRECT + (matrix as usize - 1) * 2;
        match how >> 11 & 3 {
            0 => format!(
                "vec2<f32>(dot(p.r[{at}].xyz, moved), dot(p.r[{}].xyz, moved))",
                at + 1
            ),
            1 => format!("{place} * moved.x * p.r[{at}].w / 256.0"),
            _ => format!("{place} * moved.y * p.r[{at}].w / 256.0"),
        }
    };
    let wrap = |shift: u32, part: &str| match how >> shift & 7 {
        0 => format!("{place}.{part}"),
        6 | 7 => "0.0".to_string(),
        n => format!("({place}.{part} % {}.0)", 512 >> n),
    };
    let before = if how >> 20 & 1 != 0 { " + bent" } else { "" };
    let _ = writeln!(
        out,
        "    let shift = {shift};\n    let at = vec2<f32>({}, {}) + shift{before};\n    bent = at;",
        wrap(13, "x"),
        wrap(16, "y")
    );
}
