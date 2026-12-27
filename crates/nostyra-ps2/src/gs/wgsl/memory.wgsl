// Where pixels lie in the chip's memory; the same as `memory.rs`.

fn bit_to(value: u32, from_bit: u32, to_bit: u32) -> u32 {
    return ((value >> from_bit) & 1u) << to_bit;
}

fn is_16(format: u32) -> bool {
    return (format & 15u) == 2u || (format & 15u) == 10u;
}

fn address(format: u32, base: u32, width: u32, x: u32, y: u32) -> vec2<u32> {
    var page: u32;
    var block: u32;
    var column_x = x & 7u;
    var line = y & 7u;
    var shift = 0u;
    if (is_16(format)) {
        page = (y >> 6u) * width + (x >> 6u);
        shift = ((x >> 3u) & 1u) << 4u;
        if ((format & 8u) == 0u) {
            block = bit_to(y, 3u, 0u) | bit_to(x, 4u, 1u) | bit_to(y, 4u, 2u)
                | bit_to(x, 5u, 3u) | bit_to(y, 5u, 4u);
        } else {
            block = bit_to(y, 3u, 0u) | bit_to(x, 4u, 1u) | bit_to(y, 5u, 2u)
                | bit_to(y, 4u, 3u) | bit_to(x, 5u, 4u);
        }
    } else if (format == 0x13u || format == 0x14u) {
        let turned = (((y + 2u) >> 2u) & 1u) * 4u;
        column_x = (x + turned) & 7u;
        line = ((y >> 2u) & 3u) * 2u + (y & 1u);
        if (format == 0x13u) {
            page = (y >> 6u) * (width >> 1u) + (x >> 7u);
            block = bit_to(x, 4u, 0u) | bit_to(y, 4u, 1u) | bit_to(x, 5u, 2u)
                | bit_to(y, 5u, 3u) | bit_to(x, 6u, 4u);
            shift = ((x >> 3u) & 1u) * 16u + ((y >> 1u) & 1u) * 8u;
        } else {
            page = (y >> 7u) * (width >> 1u) + (x >> 7u);
            block = bit_to(y, 4u, 0u) | bit_to(x, 5u, 1u) | bit_to(y, 5u, 2u)
                | bit_to(x, 6u, 3u) | bit_to(y, 6u, 4u);
            shift = ((x >> 3u) & 3u) * 8u + ((y >> 1u) & 1u) * 4u;
        }
    } else {
        page = (y >> 5u) * width + (x >> 6u);
        block = bit_to(x, 3u, 0u) | bit_to(y, 3u, 1u) | bit_to(x, 4u, 2u)
            | bit_to(y, 4u, 3u) | bit_to(x, 5u, 4u);
        if (format == 0x1Bu || format == 0x24u) {
            shift = 24u;
        } else if (format == 0x2Cu) {
            shift = 28u;
        }
    }
    if (format >= 0x30u) {
        block = block ^ 24u;
    }
    let at = (base + page * 32u + block) & 0x3FFFu;
    let word = (column_x & 1u) | ((line & 1u) << 1u) | ((column_x >> 1u) << 2u)
        | ((line >> 1u) << 4u);
    return vec2<u32>(at * 64u + word, shift);
}

fn from_16(c: u32) -> vec3<i32> {
    return vec3<i32>(vec3<u32>(c & 31u, (c >> 5u) & 31u, (c >> 10u) & 31u) << vec3<u32>(3u));
}

fn from_32(c: u32) -> vec4<i32> {
    return vec4<i32>(vec4<u32>(c & 255u, (c >> 8u) & 255u, (c >> 16u) & 255u, c >> 24u));
}

fn to_32(c: vec4<i32>) -> u32 {
    let u = vec4<u32>(c);
    return u.x | (u.y << 8u) | (u.z << 16u) | (u.w << 24u);
}
