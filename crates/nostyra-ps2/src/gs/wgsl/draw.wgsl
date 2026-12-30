// Draws a pass, a tile of 16 by 16 pixels per workgroup and a pixel per invocation. Every
// pixel goes through the shapes that touch its tile in their order, with its colour and
// depth in hand, and writes them back once at the end.

struct Target {
    frame: u32,
    width: u32,
    format: u32,
    depth: u32,
    depth_format: u32,
    depth_used: u32,
    first_tile: u32,
    // Always 0, which the compiler does not know.
    nothing: u32,
}

struct Corner {
    x: i32,
    y: i32,
    z: u32,
    rgba: u32,
    s: f32,
    t: f32,
    q: f32,
    fog: f32,
}

// The kind of shape and the look, the rectangle; then for triangles the three edges.
struct Shape {
    kind: u32,
    look: u32,
    corner: u32,
    low: u32,
    high: u32,
    rests: u32,
    area: f32,
    edges: array<i32, 9>,
}

struct Look {
    flags: u32,
    test: u32,
    alpha: u32,
    fix_alpha: u32,
    mask: u32,
    texture: u32,
    format: u32,
    size: u32,
    clamp_s: u32,
    clamp_t: u32,
    texa: u32,
    fogcol: u32,
    palette: u32,
    filter_bits: u32,
    lod: i32,
    mips: array<u32, 6>,
    dimx: array<u32, 2>,
    spare: u32,
}

@group(0) @binding(0) var<uniform> goal: Target;
@group(0) @binding(1) var<storage, read_write> memory: array<MEMORY_WORD>;
@group(0) @binding(2) var<storage, read> corners: array<Corner>;
@group(0) @binding(3) var<storage, read> shapes: array<Shape>;
@group(0) @binding(4) var<storage, read> looks: array<Look>;
@group(0) @binding(5) var<storage, read> palettes: array<u32>;
// Four words a tile: x and y, first entry, count; behind all of them the entries.
@group(0) @binding(6) var<storage, read> lists: array<u32>;
// The memory as it was before a shape that reads where it writes.
@group(0) @binding(7) var<storage, read> copied: array<u32>;

// The same number. A compiler may round a longer calculation differently from one program to
// the next; it cannot look through this, so all programs draw the same picture.
fn held(value: f32) -> f32 {
    return bitcast<f32>(bitcast<u32>(value) ^ goal.nothing);
}

fn held_3(value: vec3<f32>) -> vec3<f32> {
    return bitcast<vec3<f32>>(bitcast<vec3<u32>>(value) ^ vec3<u32>(goal.nothing));
}

fn held_4(value: vec4<f32>) -> vec4<f32> {
    return bitcast<vec4<f32>>(bitcast<vec4<u32>>(value) ^ vec4<u32>(goal.nothing));
}

// What lies between three corners, one step at a time.
fn between(w: vec3<f32>, a: vec4<f32>, b: vec4<f32>, c: vec4<f32>) -> vec4<f32> {
    return held_4(held_4(held_4(a * w.x) + held_4(b * w.y)) + held_4(c * w.z));
}

// A texel as red, green, blue, alpha.
fn texel(look: u32, format: u32, base: u32, width: u32, x: u32, y: u32) -> vec4<i32> {
    let at = address(format, base, width, x, y);
    let word = LOAD_TEXEL(at.x) >> at.y;
    switch (format) {
        case 0x00u, 0x30u: { return from_32(word); }
        case 0x01u, 0x31u: {
            let colour = from_32(word & 0xFFFFFFu);
            let texa = looks[look].texa;
            let clear = ((texa >> 16u) & 1u) != 0u && (word & 0xFFFFFFu) == 0u;
            return vec4<i32>(colour.xyz, select(i32(texa & 255u), 0, clear));
        }
        case 0x13u, 0x1Bu: { return from_32(palettes[looks[look].palette + (word & 255u)]); }
        case 0x14u, 0x24u, 0x2Cu: {
            return from_32(palettes[looks[look].palette + (word & 15u)]);
        }
        default: {
            let texa = looks[look].texa;
            let clear = ((texa >> 16u) & 1u) != 0u && (word & 0xFFFFu) == 0u;
            var alpha = i32(texa & 255u);
            if ((word & 0x8000u) != 0u) {
                alpha = i32((texa >> 8u) & 255u);
            } else if (clear) {
                alpha = 0;
            }
            return vec4<i32>(from_16(word), alpha);
        }
    }
}

fn wrapped(at: i32, size: i32, mode: u32, low: i32, high: i32) -> u32 {
    switch (mode) {
        case 0u: { return u32(at & (size - 1)); }
        case 1u: { return u32(clamp(at, 0, size - 1)); }
        case 2u: { if (REGIONS) { return u32(clamp(at, low, high)); } }
        default: { if (REGIONS) { return u32((at & low) | high); } }
    }
    return 0u;
}

// `u` and `v` in texels of the largest level; `lod` in sixteenths.
fn sampled(index: u32, u: f32, v: f32, q: f32) -> vec4<i32> {
    let look = &looks[index];
    let filter_bits = (*look).filter_bits;
    let format = TEXTURE_FORMAT;
    var base = (*look).texture & 0x3FFFu;
    var width = (*look).texture >> 14u;
    var size = vec2<i32>(i32((*look).size & 15u), i32(((*look).size >> 4u) & 15u));
    var smooth_texels = SMOOTH && ((filter_bits >> 5u) & 1u) != 0u;
    var level = 0;
    if (DISTANCE) {
        var lod = f32((*look).lod) / 16.0;
        if ((filter_bits & 1u) == 0u) {
            lod = lod - held(log2(max(abs(q), 1e-30))) * f32(1u << ((filter_bits >> 19u) & 3u));
        }
        let shrinks = (filter_bits >> 6u) & 7u;
        if (lod > 0.0) {
            smooth_texels = shrinks == 1u || shrinks >= 4u;
            if (shrinks >= 2u) {
                level = clamp(i32(floor(lod + 0.5)), 0, i32((filter_bits >> 2u) & 7u));
            }
        }
    }
    var place = vec2<f32>(u, v);
    var modes = vec2<u32>((*look).clamp_s & 3u, ((*look).clamp_s >> 2u) & 3u);
    let whole = vec2<u32>((*look).clamp_s, (*look).clamp_t);
    var low = vec2<i32>(i32((whole.x >> 4u) & 1023u), i32((whole.x >> 24u) | ((whole.y & 3u) << 8u)));
    var high = vec2<i32>(i32((whole.x >> 14u) & 1023u), i32((whole.y >> 2u) & 1023u));
    if (level > 0) {
        let mip = (*look).mips[level - 1];
        base = mip & 0x3FFFu;
        width = mip >> 14u;
        size = max(size - vec2<i32>(level), vec2<i32>(0));
        place = place / f32(1u << u32(level));
        low = low >> vec2<u32>(u32(level));
        high = high >> vec2<u32>(u32(level));
    }
    let extent = vec2<i32>(1i) << vec2<u32>(size);
    place = clamp(place, vec2<f32>(-65536.0), vec2<f32>(65536.0));
    if (!smooth_texels) {
        let at = vec2<i32>(floor(place));
        return texel(index, format, base, width,
            wrapped(at.x, extent.x, modes.x, low.x, high.x),
            wrapped(at.y, extent.y, modes.y, low.y, high.y));
    }
    let sixteenths = vec2<i32>(floor(place * 16.0)) - vec2<i32>(8);
    let at = sixteenths >> vec2<u32>(4u);
    let part = sixteenths & vec2<i32>(15);
    let x0 = wrapped(at.x, extent.x, modes.x, low.x, high.x);
    let x1 = wrapped(at.x + 1, extent.x, modes.x, low.x, high.x);
    let y0 = wrapped(at.y, extent.y, modes.y, low.y, high.y);
    let y1 = wrapped(at.y + 1, extent.y, modes.y, low.y, high.y);
    let a = texel(index, format, base, width, x0, y0);
    let b = texel(index, format, base, width, x1, y0);
    let c = texel(index, format, base, width, x0, y1);
    let d = texel(index, format, base, width, x1, y1);
    let top = a * (16 - part.x) + b * part.x;
    let bottom = c * (16 - part.x) + d * part.x;
    return (top * (16 - part.y) + bottom * part.y) >> vec4<u32>(8u);
}

fn compares(method: u32, value: i32, reference: i32) -> bool {
    switch (method) {
        case 0u: { return false; }
        case 1u: { return true; }
        case 2u: { return value < reference; }
        case 3u: { return value <= reference; }
        case 4u: { return value == reference; }
        case 5u: { return value >= reference; }
        case 6u: { return value > reference; }
        default: { return value != reference; }
    }
}

fn chosen(which: u32, source: vec3<i32>, there: vec3<i32>) -> vec3<i32> {
    switch (which) {
        case 0u: { return source; }
        case 1u: { return there; }
        default: { return vec3<i32>(0); }
    }
}

const FRAME_16: bool = IS_FRAME_16;
const FRAME_24: bool = IS_FRAME_24;
const DEPTH_16: bool = IS_DEPTH_16;
const DEPTH_24: bool = IS_DEPTH_24;
// What the pass may need; whatever is false here is in none of its looks.
const TRIANGLES: bool = NEEDS_TRIANGLES;
const SPRITES: bool = NEEDS_SPRITES;
const THIN: bool = NEEDS_THIN;
const TEXTURE: bool = NEEDS_TEXTURE;
const SMOOTH: bool = NEEDS_SMOOTH;
const DISTANCE: bool = NEEDS_DISTANCE;
const REGIONS: bool = NEEDS_REGIONS;
const SHADED: bool = NEEDS_SHADED;
const FOG: bool = NEEDS_FOG;
const BLEND: bool = NEEDS_BLEND;
const ALPHA_TEST: bool = NEEDS_ALPHA_TEST;
const FRAME_TEST: bool = NEEDS_FRAME_TEST;

@compute @workgroup_size(16, 16)
fn draw(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_id) local: vec3<u32>,
) {
    let tile = (goal.first_tile + group.x) * 4u;
    let corner_word = lists[tile];
    let first = lists[tile + 1u];
    let count = lists[tile + 2u];
    let x = (corner_word & 0xFFFFu) * 16u + local.x;
    let y = (corner_word >> 16u) * 16u + local.y;

    let frame_at = address(goal.format, goal.frame, goal.width, x, y);
    let frame_word = LOAD(frame_at.x) >> frame_at.y;
    // The frame buffer's pixel in its 32 bits.
    var frame = frame_word;
    if (FRAME_16) {
        let low = frame_word & 0xFFFFu;
        frame = to_32(vec4<i32>(from_16(low), i32((low >> 15u) << 7u)));
    }
    let depth_at = address(goal.depth_format, goal.depth, goal.width, x, y);
    var depth = 0u;
    if (goal.depth_used != 0u) {
        depth = LOAD(depth_at.x) >> depth_at.y;
        if (DEPTH_16) {
            depth = depth & 0xFFFFu;
        } else if (DEPTH_24) {
            depth = depth & 0xFFFFFFu;
        }
    }
    let old_depth = depth;
    let old_frame = frame;

    for (var i = 0u; i < count; i = i + 1u) {
        let shape = &shapes[lists[first + i]];
        let low = (*shape).low;
        let high = (*shape).high;
        if (x < (low & 0xFFFFu) || y < (low >> 16u) || x >= (high & 0xFFFFu) || y >= (high >> 16u)) {
            continue;
        }
        let kind = (*shape).kind;
        let c0 = (*shape).corner;
        var w = vec3<f32>(0.0, 0.0, 1.0);
        var straight = vec2<f32>(0.0, 0.0);
        if (TRIANGLES && kind == 0u) {
            let e0 = i32(x) * (*shape).edges[0] + i32(y) * (*shape).edges[1] - (*shape).edges[2];
            let e1 = i32(x) * (*shape).edges[3] + i32(y) * (*shape).edges[4] - (*shape).edges[5];
            let e2 = i32(x) * (*shape).edges[6] + i32(y) * (*shape).edges[7] - (*shape).edges[8];
            let rests = (*shape).rests;
            // An edge that is not the shape's own needs one more.
            let need = vec3<i32>(vec3<u32>(rests >> 12u, rests >> 13u, rests >> 14u) & vec3<u32>(1u));
            if (e0 < need.x || e1 < need.y || e2 < need.z) {
                continue;
            }
            let parts = vec3<f32>(
                f32(e0) * 16.0 - f32(rests & 15u),
                f32(e1) * 16.0 - f32((rests >> 4u) & 15u),
                f32(e2) * 16.0 - f32((rests >> 8u) & 15u),
            );
            w = held_3(held_3(parts) * (*shape).area);
        } else if (SPRITES && kind == 1u) {
            // A sprite: its corners differ in x and y, everything else is the second one's.
            let a = &corners[c0];
            let b = &corners[c0 + 1u];
            straight = vec2<f32>(
                held(f32(i32(x) * 16 - (*a).x) / f32((*b).x - (*a).x)),
                held(f32(i32(y) * 16 - (*a).y) / f32((*b).y - (*a).y)),
            );
        } else if (THIN && kind == 2u) {
            // A line: one pixel for every step along its longer side.
            let a = &corners[c0];
            let b = &corners[c0 + 1u];
            let from_a = vec2<i32>(i32(x) * 16 - (*a).x, i32(y) * 16 - (*a).y);
            let whole = vec2<i32>((*b).x - (*a).x, (*b).y - (*a).y);
            let along_x = abs(whole.x) >= abs(whole.y);
            let step = select(from_a.y, from_a.x, along_x);
            let length = select(whole.y, whole.x, along_x);
            if (length == 0) {
                continue;
            }
            let part = held(f32(step) / f32(length));
            let other = held(select(f32(whole.x), f32(whole.y), along_x) * part);
            let off = held(f32(select(from_a.x, from_a.y, along_x)) - other);
            if (part < 0.0 || part >= 1.0 || off < -8.0 || off >= 8.0) {
                continue;
            }
            w = held_3(vec3<f32>(1.0 - part, part, 0.0));
        } else if (THIN) {
            let a = &corners[c0];
            if (i32(x) != (((*a).x + 8) >> 4u) || i32(y) != (((*a).y + 8) >> 4u)) {
                continue;
            }
        }

        let index = (*shape).look;
        let look = &looks[index];
        let flags = (*look).flags;
        let test = (*look).test;
        let a = &corners[c0];
        let b = &corners[c0 + 1u];
        let c = &corners[c0 + 2u];

        // Depth.
        var z = (*c).z;
        if ((TRIANGLES && kind == 0u) || (THIN && kind == 2u)) {
            let base = (*a).z;
            let to_b = f32((*b).z) - f32(base);
            let to_c = f32((*c).z) - f32(base);
            let more = held(held(w.y * held(to_b)) + held(w.z * held(to_c)));
            if (more >= 0.0) {
                z = base + u32(more);
                z = select(z, 0xFFFFFFFFu, z < base);
            } else {
                let less = u32(-more);
                z = select(base - less, 0u, less > base);
            }
        }
        if (DEPTH_16) {
            z = min(z, 0xFFFFu);
        } else if (DEPTH_24) {
            z = min(z, 0xFFFFFFu);
        }
        if (((test >> 16u) & 1u) != 0u) {
            let method = (test >> 17u) & 3u;
            if (method == 0u || (method == 2u && z < depth) || (method == 3u && z <= depth)) {
                continue;
            }
        }
        if (FRAME_TEST && ((test >> 14u) & 1u) != 0u && !FRAME_24) {
            if ((frame >> 31u) != ((test >> 15u) & 1u)) {
                continue;
            }
        }

        // Colour.
        var colour = from_32((*c).rgba);
        if (SHADED && (flags & 8u) != 0u && kind != 1u) {
            let mixed = between(w, vec4<f32>(from_32((*a).rgba)), vec4<f32>(from_32((*b).rgba)),
                vec4<f32>(from_32((*c).rgba)));
            colour = clamp(vec4<i32>(mixed + vec4<f32>(0.002)), vec4<i32>(0), vec4<i32>(255));
        }
        // The place in the texture, and the fog.
        var inner = vec4<f32>(0.0);
        if ((TEXTURE || FOG) && (flags & 48u) != 0u && kind != 1u) {
            inner = between(w, vec4<f32>((*a).s, (*a).t, (*a).q, (*a).fog),
                vec4<f32>((*b).s, (*b).t, (*b).q, (*b).fog),
                vec4<f32>((*c).s, (*c).t, (*c).q, (*c).fog));
        }
        if (TEXTURE && (flags & 16u) != 0u) {
            var place: vec3<f32>;
            if (SPRITES && kind == 1u) {
                let whole = held_3(vec3<f32>((*b).s - (*a).s, (*b).t - (*a).t, 0.0));
                let part = held_3(whole * vec3<f32>(straight, 0.0));
                place = held_3(vec3<f32>((*a).s, (*a).t, (*b).q) + part);
            } else {
                place = inner.xyz;
            }
            var u: f32;
            var v: f32;
            if ((flags & 256u) != 0u) {
                u = place.x / 16.0;
                v = place.y / 16.0;
            } else {
                u = held(place.x / place.z) * f32(1u << ((*look).size & 15u));
                v = held(place.y / place.z) * f32(1u << (((*look).size >> 4u) & 15u));
            }
            let found = sampled(index, u, v, place.z);
            let with_alpha = (((*look).size >> 8u) & 1u) != 0u;
            switch (((*look).size >> 9u) & 3u) {
                case 0u: {
                    let product = min((colour * found) >> vec4<u32>(7u), vec4<i32>(255));
                    colour = vec4<i32>(product.xyz, select(colour.w, product.w, with_alpha));
                }
                case 1u: {
                    colour = vec4<i32>(found.xyz, select(colour.w, found.w, with_alpha));
                }
                case 2u: {
                    let lit = min(((colour.xyz * found.xyz) >> vec3<u32>(7u)) + colour.w, vec3<i32>(255));
                    colour = vec4<i32>(lit, select(colour.w, min(found.w + colour.w, 255), with_alpha));
                }
                default: {
                    let lit = min(((colour.xyz * found.xyz) >> vec3<u32>(7u)) + colour.w, vec3<i32>(255));
                    colour = vec4<i32>(lit, select(colour.w, found.w, with_alpha));
                }
            }
        }
        if (FOG && (flags & 32u) != 0u) {
            var fog = (*b).fog;
            if (kind != 1u) {
                fog = inner.w;
            }
            let f = clamp(i32(fog), 0, 255);
            let far = from_32((*look).fogcol).xyz;
            colour = vec4<i32>(
                ((colour.xyz * f) >> vec3<u32>(8u)) + ((far * (255 - f)) >> vec3<u32>(8u)),
                colour.w,
            );
        }

        // The test of alpha, and what still happens if it fails.
        var write_colour = true;
        var write_alpha = true;
        var write_depth = (flags & 0x100000u) == 0u;
        if (ALPHA_TEST && (test & 1u) != 0u) {
            if (!compares((test >> 1u) & 7u, colour.w, i32((test >> 4u) & 255u))) {
                switch ((test >> 12u) & 3u) {
                    case 0u: { continue; }
                    case 1u: { write_depth = false; }
                    case 2u: { write_colour = false; write_alpha = false; }
                    default: { write_depth = false; write_alpha = FRAME_16; }
                }
            }
        }
        if (write_depth) {
            depth = z;
        }
        if (!write_colour) {
            continue;
        }

        let there = from_32(frame);
        var result = colour.xyz;
        let blends = BLEND && (flags & 64u) != 0u
            && ((flags & 0x20000u) == 0u || colour.w >= 128);
        if (blends) {
            let alpha = (*look).alpha;
            var factor = i32((*look).fix_alpha);
            if (((alpha >> 4u) & 3u) == 0u) {
                factor = colour.w;
            } else if (((alpha >> 4u) & 3u) == 1u) {
                factor = select(there.w, 128, FRAME_24);
            }
            result = (((chosen(alpha & 3u, colour.xyz, there.xyz)
                - chosen((alpha >> 2u) & 3u, colour.xyz, there.xyz)) * factor) >> vec3<u32>(7u))
                + chosen((alpha >> 6u) & 3u, colour.xyz, there.xyz);
        }
        if ((flags & 0x40000u) != 0u && FRAME_16) {
            let entry = (y & 3u) * 16u + (x & 3u) * 4u;
            let raw = i32(((*look).dimx[entry >> 5u] >> (entry & 31u)) & 7u);
            result = result + vec3<i32>(select(raw, raw - 8, raw >= 4));
        }
        if ((flags & 0x10000u) != 0u) {
            result = clamp(result, vec3<i32>(0), vec3<i32>(255));
        } else {
            result = result & vec3<i32>(255);
        }
        var alpha = colour.w;
        if ((flags & 0x80000u) != 0u) {
            alpha = alpha | 128;
        }
        var new_frame = to_32(vec4<i32>(result, alpha));
        if (FRAME_16) {
            new_frame = new_frame & 0x80F8F8F8u;
        }
        var mask = (*look).mask;
        if (!write_alpha) {
            mask = mask | 0xFF000000u;
        }
        frame = (new_frame & ~mask) | (frame & mask);
    }

    if (frame != old_frame) {
        if (FRAME_16) {
            let packed = ((frame >> 3u) & 31u) | ((frame >> 6u) & 0x3E0u)
                | ((frame >> 9u) & 0x7C00u) | ((frame >> 16u) & 0x8000u);
            STORE_PART(frame_at.x, 0xFFFFu << frame_at.y, packed << frame_at.y);
        } else {
            STORE(frame_at.x, frame);
        }
    }
    if (depth != old_depth) {
        if (DEPTH_16) {
            STORE_PART(depth_at.x, 0xFFFFu << depth_at.y, depth << depth_at.y);
        } else if (DEPTH_24) {
            STORE(depth_at.x, (LOAD(depth_at.x) & 0xFF000000u) | depth);
        } else {
            STORE(depth_at.x, depth);
        }
    }
}
