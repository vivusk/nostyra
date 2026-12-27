// The picture that the television gets, out of the memory.

struct Circuit {
    base: u32, width: u32, format: u32, on: u32,
    from_x: u32, from_y: u32, at_x: i32, at_y: i32,
    size_x: u32, size_y: u32, lines: u32, spare: u32,
}
struct Screen {
    pmode: u32, background: u32, width: u32, height: u32,
    circuits: array<Circuit, 2>,
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var<storage, read> memory: array<u32>;
@group(0) @binding(2) var<storage, read_write> picture: array<u32>;

// Red, green, blue, alpha; the last is negative outside of the circuit's rectangle.
fn seen(i: u32, x: i32, y: i32) -> vec4<i32> {
    let c = screen.circuits[i];
    let at = vec2<i32>(x - c.at_x, y - c.at_y);
    if (c.on == 0u || at.x < 0 || at.y < 0 || at.x >= i32(c.size_x) || at.y >= i32(c.size_y)) {
        return vec4<i32>(0, 0, 0, -1);
    }
    if (c.lines == 0u) { return point(c, u32(at.x), u32(at.y)); }
    // This field has every other line. What lies between them is in between.
    let line = at.y - i32(c.lines) + 1;
    let last = i32(c.size_y / 2u) - 1;
    let above = point(c, u32(at.x), u32(clamp(line >> 1u, 0, last)));
    let below = point(c, u32(at.x), u32(clamp((line + 1) >> 1u, 0, last)));
    return (above + below + 1) / 2;
}

fn point(c: Circuit, x: u32, y: u32) -> vec4<i32> {
    let place = address(c.format, c.base, c.width,
        (c.from_x + x) & 2047u, (c.from_y + y) & 2047u);
    let word = memory[place.x] >> place.y;
    if (is_16(c.format)) {
        return vec4<i32>(from_16(word), i32((word >> 15u) & 1u) * 128);
    }
    if ((c.format & 15u) == 1u) {
        return vec4<i32>(from_32(word).xyz, 128);
    }
    return from_32(word);
}

@compute @workgroup_size(8, 8)
fn show(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= screen.width || id.y >= screen.height) { return; }
    let first = seen(0u, i32(id.x), i32(id.y));
    let second = seen(1u, i32(id.x), i32(id.y));
    let background = from_32(screen.background).xyz;
    var under = second.xyz;
    if (second.w < 0 || ((screen.pmode >> 7u) & 1u) != 0u) {
        under = background;
    }
    var result = under;
    if (first.w >= 0) {
        var alpha = min(first.w * 2, 255);
        if (((screen.pmode >> 5u) & 1u) != 0u) {
            alpha = i32((screen.pmode >> 8u) & 255u);
        }
        result = (first.xyz * alpha + under * (255 - alpha)) / 255;
    }
    picture[id.y * screen.width + id.x] = to_32(vec4<i32>(result, 255));
}
