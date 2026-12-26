#!/usr/bin/env python3
"""Builds the Nostyra PSP load program: self-written, GPLv3, no toolchain.

nostyra-test-psp-load.elf draws a scene as heavy as a 3D game does, to measure emulators
with: a town around the eye, most of which is not in the picture, as in real games; rings
with two lights, worms with eight bones, a cloth that the vector unit waves, and smoke in
several layers; besides, the processor looks after many small things. Every 256 pictures the
load changes, four times, then it begins anew:
  0 usual    222 MHz, a third of the processor's time
  1 heavy    222 MHz, nearly all of the processor's time
  2 heavy    333 MHz, nearly all of the processor's time, and more to draw
  3 smoke    222 MHz, many screens of smoke
The program is in psp_load_program.py, everything else is calculated here. Python 3 only,
the output is the same every time.

Usage: python build-nostyra-test-psp-load.py [output folder]
"""
import hashlib
import importlib
import math
import pathlib
import struct
import sys

from psp_load_program import ROW, THING, program
from psp_test_allegrex import BASE, Imports, elf, module_info

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
# Numbers, patterns and tables as in the Dreamcast program.
dc = importlib.import_module("build-nostyra-test-dreamcast-load")
Data, Random, bits, bumps, floats, words = (dc.Data, dc.Random, dc.bits, dc.bumps, dc.floats,
                                            dc.words)

DATA = BASE + 0x2000
TOWN = 64.0  # its corners are numbers from -1 to 1 times this
RETURN = 0x0B << 24


def command(number, value=0):
    return struct.pack("<I", number << 24 | value & 0xFFFFFF)


def number(at, *values):
    """Numbers of 24 bits for one command after the other."""
    return b"".join(command(at + i, bits(value) >> 8) for i, value in enumerate(values))


def matrix(at, values):
    return command(at) + b"".join(command(at + 1, bits(value) >> 8) for value in values)


def scaled(size):
    return [size, 0, 0, 0, size, 0, 0, 0, size, 0, 0, 0]


# --- Textures ------------------------------------------------------------------------------

def swizzled(data, line):
    """Blocks of 16 bytes and 8 rows, one after the other."""
    out = bytearray()
    for row in range(0, len(data) // line, 8):
        for x in range(0, line, 16):
            for y in range(8):
                at = (row + y) * line + x
                out += data[at:at + 16]
    return bytes(out)


def rgb565(red, green, blue):
    red, green, blue = (max(0, min(255, int(part))) for part in (red, green, blue))
    return red >> 3 | green >> 2 << 5 | blue >> 3 << 11


def stone():
    """256 x 256 with 256 colours."""
    dots = bytes(max(0, min(255, int(bumps(x, y, 256) * 200 + (x * 7 ^ y * 13) % 40)))
                 for y in range(256) for x in range(256))
    colors = words(*(0xFF000000 | min(255, 40 + i * 5 // 8) << 16 | min(255, 50 + i * 3 // 4) << 8
                     | min(255, 60 + i * 7 // 8) for i in range(256)))
    return swizzled(dots, 256), colors


def bricks():
    """128 x 128 with 16 colours."""
    def dot(x, y):
        shifted = x + (y // 16 % 2) * 16
        is_gap = y % 16 < 2 or shifted % 32 < 2
        return 1 if is_gap else 4 + int(bumps(x, y, 128) * 11.9)
    rows = [[max(0, min(15, dot(x, y))) for x in range(128)] for y in range(128)]
    data = bytes(row[x] | row[x + 1] << 4 for row in rows for x in range(0, 128, 2))
    colors = words(*(0xFF000000 | (30 + i * 8) << 16 | (40 + i * 10) << 8 | (50 + i * 13)
                     for i in range(16)))
    return swizzled(data, 64), colors


def metal():
    """128 x 128, compressed: blocks of 4 x 4 dots between two colours."""
    out = b""
    for y in range(0, 128, 4):
        for x in range(0, 128, 4):
            light = [90 + 150 * bumps(x + i % 4, y + i // 4, 128) for i in range(16)]
            low, high = min(light), max(light) + 1
            # In the order high, low, between nearer to high, nearer to low.
            steps = [[1, 3, 2, 0][round((value - low) / (high - low) * 3)] for value in light]
            index = sum(step << 2 * i for i, step in enumerate(steps))
            ends = [rgb565(value * 0.8, value * 0.9, value) for value in (high, low)]
            if ends[0] <= ends[1]:
                ends[0], index = ends[1] + 1, 0x55555555
            out += struct.pack("<IHH", index, *ends)
    return out


def floor_levels():
    """128 x 128, and three smaller sizes."""
    levels = []
    for size in (128, 64, 32, 16):
        step = 128 // size
        dots = []
        for y in range(0, 128, step):
            for x in range(0, 128, step):
                is_gap = x % 32 < 2 or y % 32 < 2
                light = 60 if is_gap else 110 + 70 * bumps(x, y, 128) + 25 * ((x // 32 + y // 32) % 2)
                dots.append(rgb565(light * 0.9, light * 0.85, light * 0.75))
        levels.append(swizzled(struct.pack(f"<{len(dots)}H", *dots), size * 2))
    return levels


def smoke():
    dots = []
    for y in range(128):
        for x in range(128):
            distance = math.hypot(x - 63.5, y - 63.5) / 64
            alpha = max(0.0, 1 - distance) * (0.6 + 0.8 * bumps(x, y, 128))
            light = int(min(15, 9 + 6 * bumps(y, x, 128)))
            dots.append(int(max(0, min(15, alpha * 15))) << 12 | light * 0x111)
    return swizzled(struct.pack(f"<{len(dots)}H", *dots), 256)


def fence():
    dots = [(0x8000 if (x + y) % 16 < 5 or (x - y) % 16 < 5 else 0)
            | (10 + y % 8) << 10 | (12 + x % 8) << 5 | (16 + x % 8)
            for y in range(64) for x in range(64)]
    return struct.pack(f"<{len(dots)}H", *dots)


# --- Shapes --------------------------------------------------------------------------------

def small(value, size=32767):
    return max(-size, min(size, round(value * size)))


def ring(around, across, thickness):
    """Strips of corners: texture and place as numbers of 16 bits, directions of 8."""
    out = b""
    for j in range(across):
        for i in range(around + 1):
            for side in (0, 1):
                a, b = 2 * math.pi * i / around, 2 * math.pi * (j + side) / across
                nx, ny, nz = math.cos(a) * math.cos(b), math.sin(b), math.sin(a) * math.cos(b)
                far = 1 - thickness
                place = (math.cos(a) * far + thickness * nx, thickness * ny,
                         math.sin(a) * far + thickness * nz)
                out += struct.pack("<2h3bx3h", small(i / around), small((j + side) / across),
                                   *(small(value, 127) for value in (nx, ny, nz)),
                                   *(small(value) for value in place))
    return out, 0x122, across, 2 * (around + 1)


def worm(along, across):
    """Corners with three weights each, for three bones that follow each other."""
    out = b""
    bones = 8
    parts = []
    for first in range(0, bones - 2, 2):
        for j in range(across):
            for i in range(along + 1):
                for side in (0, 1):
                    a = 2 * math.pi * (j + side) / across
                    near = i / along * 2
                    weights = [max(0.0, 1 - abs(near - k)) for k in range(3)]
                    up = (first + near) / (bones - 1)
                    thick = 0.09 * (1.2 - up)
                    out += struct.pack("<3f2f3bx3hxx", *weights, (j + side) / across * 2, up * 4,
                                       small(math.cos(a), 127), 0, small(-math.sin(a), 127),
                                       small(math.cos(a) * thick), small(up), small(-math.sin(a) * thick))
        parts.append(first)
    return out, 0x8723, across, 2 * (along + 1), parts


def house(random, center, size, rows, columns):
    """Four walls of triangles with colours: texture, colour, place."""
    x, z = center
    wide, high, deep = size
    corners = [(x - wide, z - deep), (x + wide, z - deep), (x + wide, z + deep), (x - wide, z + deep)]
    out = b""
    for side in range(4):
        (ax, az), (bx, bz) = corners[side], corners[(side + 1) % 4]
        light = [150, 110, 190, 130][side]
        def corner(u, v):
            shade = min(255, int(light * (0.6 + 0.5 * v)) + (small(u, 97) * 31 + small(v, 89) * 17) % 24)
            place = (ax + (bx - ax) * u, -1.8 + high * v, az + (bz - az) * u)
            return (struct.pack("<2fI", u * 4, (1 - v) * 3, 0xFF000000 | shade * 0x10101)
                    + struct.pack("<3hxx", *(small(value / TOWN) for value in place)))
        for row in range(rows):
            for column in range(columns):
                u = [column / columns, (column + 1) / columns]
                v = [row / rows, (row + 1) / rows]
                for i, j in ((0, 0), (0, 1), (1, 0), (1, 0), (0, 1), (1, 1)):
                    out += corner(u[i], v[j])
    return out


def ground(count):
    out = b""
    for j in range(count):
        for i in range(count):
            for a, b in ((0, 0), (1, 0), (0, 1), (0, 1), (1, 0), (1, 1)):
                u, v = (i + a) / count, (j + b) / count
                shade = 110 + (i * 7 + j * 13 + a * 5 + b * 3) % 90
                place = (2 * u - 1, -1.8 / TOWN, 2 * v - 1)
                out += (struct.pack("<2fI", u * 40, v * 40, 0xFF000000 | shade * 0x10101)
                        + struct.pack("<3hxx", *(small(value) for value in place)))
    return out


# --- Lists ---------------------------------------------------------------------------------

def call(address):
    return command(0x0A, address)


def place_of(address):
    return command(0x01, address)


def texture(at, form, wide_bits, high_bits, stride, is_swizzled, colors=None, scale=(1, 1), soft=0x101):
    """`at`: an address for each level."""
    out = command(0x1E, 1) + command(0xC2, len(at) - 1 << 16 | is_swizzled) + command(0xC3, form)
    for i, address in enumerate(at):
        out += command(0xA0 + i, address) + command(0xA8 + i, address >> 24 << 16 | stride >> i)
        out += command(0xB8 + i, high_bits - i << 8 | wide_bits - i)
    if colors:
        address, count = colors
        out += command(0xB0, address) + command(0xB1, address >> 24 << 16)
        out += command(0xC5, 0xFF << 8 | 3) + command(0xC4, count * 4 // 32)
    out += command(0xC6, soft) + command(0xC9, 1 << 8) + number(0x48, *scale, 0, 0) + command(0xCB)
    return out


def setup_list(clear_at):
    near, far, focal = 0.5, 90.0, 1.5
    projection = [focal * 272 / 480, 0, 0, 0, 0, focal, 0, 0,
                  0, 0, (far + near) / (near - far), -1, 0, 0, 2 * far * near / (near - far), 0]
    out = command(0xD2, 3) + command(0x9E, 0x110000) + command(0x9F, 0x04 << 16 | 512)
    out += command(0x15, 0) + command(0x16, 271 << 10 | 479)
    out += command(0xD4, 0) + command(0xD5, 271 << 10 | 479)
    out += command(0x4C, 2048 - 240 << 4) + command(0x4D, 2048 - 136 << 4)
    out += number(0x42, 240, -136, -32767, 2048, 2048, 32767) + command(0xD6, 0) + command(0xD7, 65535)
    out += command(0xE8) + command(0xE9) + command(0x24) + command(0x27) + command(0x28) + command(0x20)
    out += command(0x21) + command(0x22) + command(0x1F) + command(0x17) + command(0x1E) + command(0x51)
    # Everything empty, in columns.
    out += command(0xD3, 0x701) + command(0x12, 0x80011C) + place_of(clear_at) + command(0x04, 6 << 16 | 16)
    out += command(0xD3, 0)
    out += command(0x1C, 1) + command(0x50, 1) + command(0x1D, 1) + command(0x9B, 1)
    out += command(0x23, 1) + command(0xDE, 7) + command(0xE7, 0)
    out += matrix(0x3E, projection)
    out += command(0x1F, 1) + number(0xCD, far * 0.95, 1 / (far * 0.8)) + command(0xCF, 0x806050)
    out += command(0xC7, 0) + command(0xC0, 0) + command(0xC8, 0)
    # Two lights for those who want them, far away.
    out += command(0x18, 1) + command(0x19, 1) + command(0x1A) + command(0x1B)
    out += command(0x5F, 0) + command(0x60, 0) + number(0x63, 0.5, 0.7, 0.5, -0.8, 0.1, 0.3)
    out += command(0x8F, 0) + command(0x90, 0xC0E0FF) + command(0x91, 0)
    out += command(0x92, 0) + command(0x93, 0x604030) + command(0x94, 0)
    out += command(0x53, 0) + command(0x54, 0) + command(0x55, 0xFFFFFF) + command(0x56, 0xFFFFFF)
    out += command(0x57, 0) + command(0x58, 0xFF) + command(0x5C, 0x504840) + command(0x5D, 0xFF)
    out += command(0x5E, 0)
    return out + words(RETURN)


def build_data(random):
    data = Data(DATA)
    add = lambda content: data.add(None, content, 16)
    stone_at, stone_colors = (add(part) for part in stone())
    bricks_at, bricks_colors = (add(part) for part in bricks())
    metal_at, smoke_at, fence_at = add(metal()), add(smoke()), add(fence())
    floor_at = [add(level) for level in floor_levels()]
    looks = {
        "stone": texture([stone_at], 5, 8, 8, 256, 1, (stone_colors, 256)),
        "bricks": texture([bricks_at], 4, 7, 7, 128, 1, (bricks_colors, 16)),
        "metal": texture([metal_at], 8, 7, 7, 128, 0),
        "floor": texture(floor_at, 0, 7, 7, 128, 1, soft=0x105),
        "fence": texture([fence_at], 1, 6, 6, 64, 0) + command(0x22, 1) + command(0xDB, 0xFF4006),
        "smoke": texture([smoke_at], 2, 7, 7, 128, 1),
    }
    look_at = {name: add(content + words(RETURN)) for name, content in looks.items()}
    lit = command(0x17, 1)

    clear = b""
    for i in range(8):
        for x, y in ((i * 64, 0), (min(480, i * 64 + 64), 272)):
            clear += struct.pack("<I3hxx", 0x00806050, x, y, 0)
    data.add("setup", setup_list(add(clear)))

    # The town: first what all of it needs, then its parts.
    scenery = [add(matrix(0x3A, scaled(TOWN)) + command(0x17, 0) + words(RETURN))]
    corners = ground(28)
    scenery.append(add(call(look_at["floor"]) + command(0x12, 0x11F) + place_of(add(corners))
                       + command(0x04, 3 << 16 | len(corners) // 20) + words(RETURN)))
    for i in range(48):
        a, far = 2 * math.pi * i / 48 + random.between(-0.03, 0.03), [11, 19, 30, 44][i % 4]
        size = (random.between(1.5, 3.5), random.between(3, 12), random.between(1.5, 3.5))
        look = ["stone", "bricks", "metal", "bricks", "stone", "fence"][i % 6]
        walls = house(random, (math.cos(a) * far, math.sin(a) * far), size, 3, 5)
        after = command(0x22, 0) if look == "fence" else b""
        scenery.append(add(call(look_at[look]) + command(0x12, 0x11F) + place_of(add(walls))
                           + command(0x04, 3 << 16 | len(walls) // 20) + after + words(RETURN)))
    data.add("scenery", words(*scenery), 16)

    shape, kind, strips, length = ring(28, 8, 0.3)
    at = add(shape)
    ring_at = add(command(0x12, kind) + place_of(at) + command(0x04, 4 << 16 | length) * strips
                  + words(RETURN))
    shape, kind, strips, length, parts = worm(6, 12)
    out, at = command(0x12, kind) + place_of(add(shape)), 0
    # Every part has three bones: their matrices are copied by the lists, as games do.
    worm_at = add(out + command(0x04, 4 << 16 | length) * strips * len(parts) + words(RETURN))

    def thing(shape_at, look, spread, sizes, high):
        a, far = random.between(0, 2 * math.pi), random.between(*spread)
        angles = [random.between(0, 4) for _ in range(2)]
        speeds = [random.between(-0.02, 0.02), random.between(-0.02, 0.02) if shape_at == ring_at else 0]
        if shape_at != ring_at:
            angles[1] = 0
        place = (math.cos(a) * far, random.between(*high), math.sin(a) * far, 1)
        return (floats(*angles, *speeds, *place, random.between(*sizes))
                + words(look_at[look] - 0, shape_at, 0))

    looks_lit = {name: add(lit + call(look_at[name]) + words(RETURN)) for name in ("stone", "metal", "bricks")}
    look_at = {**look_at, **looks_lit}
    data.add("rings", b"".join(thing(ring_at, ["stone", "metal"][i % 2], (3, 14), (0.7, 1.8), (-0.8, 3))
                               for i in range(48)), 16)
    data.add("worms", b"".join(thing(worm_at, ["bricks", "metal"][i % 2], (4, 12), (3, 6), (-1.8, -1.8))
                               for i in range(24)), 16)
    data.add("eye", floats(0, 0, 0.004, 0, 0, 0, 0, 1, 1) + words(0, 0, 0), 16)

    # The cloth: strips of 32 columns. Its corners are where they belong in the world.
    data.add("cloth_look", matrix(0x3A, scaled(1)) + command(0x17, 0) + command(0x1D, 0)
             + call(look_at["stone"]) + command(0x17, 0) + command(0x12, 0x19F) + words(RETURN), 16)
    rows, out = 24, b""
    for j in range(rows):
        for i in range(32):
            for side in (0, 1):
                u, v = i / 31, (j + side) / rows
                out += floats(u * 6 - 3, v * 4 - 1, u * 6 + v * 2, 1, u * 2, v * 2, 0, 0)
    data.add("corners", out, 16)
    data.add("cloth_matrix", floats(1, 0, 0, 0, 0, 1, 0, 0, 0.2, 0, 1, 0, 0, 0.3, -7, 1)
             + floats(0.05, 0.35, 0, 0) + floats(0, 0.4, 0.8, 0), 16)

    data.add("smoke_look", command(0x1D, 0) + command(0x1F, 0) + command(0x17, 0) + command(0x23, 0)
             + call(look_at["smoke"]) + command(0x21, 1) + command(0xDF, 3 << 4 | 2)
             + command(0x12, 0x80011E) + words(RETURN), 16)

    def puffs(count, screens):
        area = [random.between(0.4, 1.6) for _ in range(count)]
        out = b""
        for part in area:
            size = min(250, int(math.sqrt(480 * 272 * screens * part / sum(area))))
            shade = random.next() % 64 + 192
            color = (random.next() % 96 + 96) << 24 | shade * 0x10101
            out += words(random.next() & 0xFFFF, random.next() % 90 + 10)
            out += struct.pack("<hhI", int(random.between(0, 272 - size)), size, color)
        return add(out)

    levels = [  # MHz, things to think about, strips of cloth, houses, rings, worms, puffs, screens
        (222, 5200, 8, 24, 10, 4, 14, 1.0),
        (222, 18000, 20, 48, 24, 10, 36, 4.5),
        (333, 28500, 24, 48, 32, 14, 44, 5.0),
        (222, 3000, 8, 12, 6, 2, 80, 13.0),
    ]
    rows = b""
    for mhz, thoughts, strips, houses, rings, worms, count, screens in levels:
        # The corners of a strip in the cloth's table are followed by those of the next one.
        row = words(mhz, thoughts, strips * 64, houses + 2, rings, worms, strips, count, puffs(count, screens))
        rows += row.ljust(ROW, b"\0")
    data.add("levels", rows, 16)

    # Things in a list that jumps around in memory.
    count = 1024
    order = list(range(count))
    for i in range(count - 1, 0, -1):
        k = random.next() % (i + 1)
        order[i], order[k] = order[k], order[i]
    after = {order[i]: order[(i + 1) % count] for i in range(count)}
    base = data.add("things", b"", 64)
    out = b""
    for i in range(count):
        kind = [0, 0, 0, 1, 1, 2, 2, 3][random.next() % 8]
        out += floats(*(random.between(-49, 49) for _ in range(3)))
        speeds = [bits(random.between(-9, 9)) for _ in range(3)]
        if kind:
            speeds[1] = random.next()
        out += words(*speeds, kind, base + THING * after[i])
    data.add(None, out, 64)
    data.add("bytes", bytes(random.next() >> 9 & 0xFF for _ in range(1024)), 64)
    data.add("numbers", floats(0.02, 50.0, 1 / 256, 0.3), 16)
    data.add("kinds", bytes(16), 16)
    return data


def build():
    data = build_data(Random(0x2004))
    imports = Imports()
    imports.stub("sceDisplay", "SetFrameBuf", 0x289D82FE)
    imports.stub("sceDisplay", "WaitVblankStart", 0x984C27E7)
    imports.stub("sceGe_user", "ListEnQueue", 0xAB49E76A)
    imports.stub("sceGe_user", "DrawSync", 0xB287BD61)
    imports.stub("scePower", "SetClockFrequency", 0x737486F2)
    imports.stub("UtilsForUser", "DcacheWritebackAll", 0x79D1C3FA)
    blob, stubs, stub_range = imports.layout(data.add(None, b"", 16))
    data.add(None, blob, 16)
    info = data.add(None, module_info("NostyraTestPspLoad", stub_range), 16)

    # Memory that only the program writes, behind everything else.
    end = data.add(None, b"", 64)
    places = dict(data.names)
    at = end
    for name, size in (("frame_word", 4), ("think_result", 4), ("matrix", 64), ("scratch", 0x4100),
                       ("lists", 0x20000), ("cloth_buffer", 0x20000), ("smoke_buffer", 0x8000)):
        places[name] = at
        at += size + -size % 64
    assert at < 0x09000000
    code, labels = program(BASE, stubs, places)
    assert BASE + len(code) <= DATA, "the code is too long"
    kinds = words(*(labels[f"kind_{name}"] for name in ("flies", "looks", "sorts", "copies")))
    content = bytearray(data.bytes)
    content[places["kinds"] - DATA:places["kinds"] - DATA + 16] = kinds
    segment = code.ljust(DATA - BASE, b"\0") + bytes(content)
    return elf(segment, BASE, info - BASE, at - end)


def main():
    folder = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else HERE.parent
    path = folder / "nostyra-test-psp-load.elf"
    path.write_bytes(build())
    print(f"{hashlib.sha1(path.read_bytes()).hexdigest()}  {path.name} {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
