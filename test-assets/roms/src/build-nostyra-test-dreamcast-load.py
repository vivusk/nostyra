#!/usr/bin/env python3
"""Builds the Nostyra Dreamcast load program: self-written, GPLv3, no toolchain.

nostyra-test-dc-load.elf draws a scene as heavy as a 3D game does, to measure emulators
with: a floor and a sky, turning rings with light and textures, pictures with holes in
them, and smoke in several layers; besides, the processor handles many small things. Every
256 frames the load changes, four times, then it begins anew:
  0 usual     8,400 triangles, half a screen of smoke
  1 heavy    15,000 triangles, 1.5 screens of smoke, the processor about half busy
  2 limits   30,000 triangles, 3 screens of smoke, the processor fully busy
  3 smoke     3,300 triangles, 6 screens of smoke
The program is in dc-load/*.s, everything else is calculated here. Python 3 only, the
output is the same every time.

Usage: python build-nostyra-test-dreamcast-load.py [output folder]
"""
import hashlib
import math
import pathlib
import struct
import sys

from dreamcast_test_sh4 import ENTRY, elf
from sh4_assembler import assemble

HERE = pathlib.Path(__file__).resolve().parent
DATA = 0x8C020000
PVR, SYSTEM = 0xA05F8000, 0xA05F6800
VRAM32, VRAM64 = 0xA5000000, 0xA4000000
WIDE, HIGH = 20, 15  # tiles
FOCAL = 520.0


class Random:
    """xorshift32: the same numbers with every version of Python."""

    def __init__(self, seed):
        self.state = seed

    def next(self):
        x = self.state
        x ^= x << 13 & 0xFFFFFFFF
        x ^= x >> 17
        x ^= x << 5 & 0xFFFFFFFF
        self.state = x
        return x

    def between(self, low, high):
        return low + (high - low) * (self.next() >> 8) / (1 << 24)


class Data:
    """Everything that is not code, with a name for each part."""

    def __init__(self, base):
        self.base, self.bytes, self.names = base, bytearray(), {}

    def add(self, name, content, align=32):
        self.bytes.extend(bytes(-len(self.bytes) % align))
        address = self.base + len(self.bytes)
        if name:
            self.names[name] = address
        self.bytes.extend(content)
        return address


def words(*values):
    return struct.pack(f"<{len(values)}I", *(value & 0xFFFFFFFF for value in values))


def floats(*values):
    return struct.pack(f"<{len(values)}f", *values)


def bits(value):
    return struct.unpack("<I", struct.pack("<f", value))[0]


# --- Textures ------------------------------------------------------------------------------

def woven(x, y):
    return sum((y >> i & 1) << 2 * i | (x >> i & 1) << 2 * i + 1 for i in range(10))


def twiddled(size, texel):
    out = [0] * (size * size)
    for y in range(size):
        for x in range(size):
            out[woven(x, y)] = texel(x, y)
    return struct.pack(f"<{len(out)}H", *out)


def rgb565(r, g, b):
    r, g, b = (max(0, min(255, int(part))) for part in (r, g, b))
    return r >> 3 << 11 | g >> 2 << 5 | b >> 3


def bumps(x, y, size):
    """A pattern without seams, from 0 to 1."""
    a, b = 2 * math.pi * x / size, 2 * math.pi * y / size
    wave = math.sin(3 * a + 2 * math.sin(2 * b)) + math.sin(4 * b + 2 * math.sin(3 * a))
    return 0.5 + wave / 4 + 0.12 * math.sin(16 * a) * math.sin(16 * b)


def packed_texture(red, green, blue):
    """256 x 256 with 256 patterns of 2 x 2 dots: brightness in 64 steps, four directions."""
    book = bytearray()
    for pattern in range(256):
        light, way = pattern >> 2, pattern & 3
        slope = [(0, 0), (6, 0), (0, 6), (6, 6)][way]
        for x, y in ((0, 0), (0, 1), (1, 0), (1, 1)):
            value = 60 + light * 3 + x * slope[0] + y * slope[1]
            book += struct.pack("<H", rgb565(value * red, value * green, value * blue))
    index = bytearray(128 * 128)
    for y in range(128):
        for x in range(128):
            here = bumps(x, y, 128)
            way = (bumps(x + 1, y, 128) > here) | (bumps(x, y + 1, 128) > here) << 1
            index[woven(x, y)] = int(max(0, min(63, here * 63))) << 2 | way
    return bytes(book + index)


def floor_texture():
    """128 x 128 tiles, and all smaller sizes in front of it."""
    def texel_of(size):
        def texel(x, y):
            step = 128 // size
            x, y = x * step, y * step
            is_gap = x % 32 < 2 or y % 32 < 2
            light = 50 if is_gap else 120 + 70 * bumps(x, y, 128) + 25 * ((x // 32 + y // 32) % 2)
            return rgb565(light * 0.9, light * 0.85, light * 0.7)
        return texel
    out = bytes(6)
    size = 1
    while size <= 128:
        out += twiddled(size, texel_of(size))
        size *= 2
    return out


def smoke(x, y):
    distance = math.hypot(x - 63.5, y - 63.5) / 64
    alpha = max(0.0, 1 - distance) * (0.6 + 0.8 * bumps(x, y, 128))
    light = 9 + 6 * bumps(y, x, 128)
    return int(max(0, min(15, alpha * 15))) << 12 | int(min(15, light)) * 0x111


def fence(x, y):
    is_bar = (x + y) % 16 < 5 or (x - y) % 16 < 5
    return (0x8000 if is_bar else 0) | (12 + x % 8) << 10 | (10 + y % 8) << 5 | 6


# --- Shapes: strips of corners -------------------------------------------------------------

def strips_of(rows):
    """Each strip: its number of corners in 32 bytes, then the corners."""
    out = b""
    for row in rows:
        out += words(len(row)) + bytes(28) + b"".join(floats(*corner) for corner in row)
    return out, len(rows), sum(len(row) - 2 for row in rows)


def ring(around, across, radius, thickness):
    def corner(i, j):
        a, b = 2 * math.pi * i / around, 2 * math.pi * j / across
        nx, ny, nz = math.cos(a) * math.cos(b), math.sin(b), math.sin(a) * math.cos(b)
        x, z = math.cos(a) * radius, math.sin(a) * radius
        place = (x + thickness * nx, thickness * ny, z + thickness * nz)
        return (*place, nx, ny, nz, 4 * i / around, 2 * j / across)
    return strips_of([
        [corner(i, j + side) for i in range(around + 1) for side in (0, 1)] for j in range(across)
    ])


def sheet(count, corner):
    return strips_of([
        [corner(i / count, (j + side) / count) for i in range(count + 1) for side in (0, 1)]
        for j in range(count)
    ])


def head(kind, first, mode, texture):
    return words(kind, first, mode, texture, 0, 0, 0, 0)


def build():
    random = Random(0x1998)
    data = Data(DATA)
    uploads = []

    # Textures go behind everything that the chip writes.
    place = 0x580000
    texture_at = {}
    for name, content in [
        ("stone", packed_texture(1.0, 0.8, 0.6)),
        ("metal", packed_texture(0.6, 0.8, 1.0)),
        ("floor", floor_texture()),
        ("smoke", twiddled(128, smoke)),
        ("fence", twiddled(64, fence)),
    ]:
        content += bytes(-len(content) % 32)
        texture_at[name] = place >> 3
        uploads.append((VRAM64 + place, len(content) // 4, data.add(None, content)))
        place += len(content)

    # Two sets of buffers: lists, polygons, a table of tiles, and the pictures.
    rows = b""
    for number in range(2):
        bank = 0x400000 * number
        lists, polygons = 0x130000 + bank, 0x160000 + bank
        sizes = [16, 0, 16, 0, 8]
        starts = [lists + sum(sizes[:i]) * 4 * WIDE * HIGH for i in range(5)]
        table = []
        for y in range(HIGH):
            for x in range(WIDE):
                at = [start + (y * WIDE + x) * size * 4 for start, size in zip(starts, sizes)]
                is_last = (x, y) == (WIDE - 1, HIGH - 1)
                table += [is_last << 31 | y << 8 | x << 2, at[0], 0x80000000, at[2], 0x80000000, at[4]]
        table = words(*table)
        uploads.append((VRAM32 + 0x12C000 + bank, len(table) // 4, data.add(None, table)))
        back = words(7 << 29 | 1 << 23, 1 << 29 | 2 << 22, 0)
        for x, y in ((0, 0), (640, 0), (0, 480)):
            back += floats(x, y, 0.00001) + words(0xFF203050)
        uploads.append((VRAM32 + 0x12E000 + bank, len(back) // 4, data.add(None, back)))
        row = [lists, polygons, lists + 0x30000, polygons + 0x160000, starts[4] + 32 * WIDE * HIGH,
               0x100000 + bank, 0x12C000 + bank, 0x96000 * (number ^ 1), 0x96000 * number]
        rows += words(*row) + bytes(64 - 4 * len(row))
    data.add("buffers", rows)
    data.add("uploads", b"".join(words(*upload) for upload in uploads) + words(0))

    settings = [
        (PVR + 0x08, 0), (PVR + 0x44, 0x00800005), (PVR + 0x48, 0x00000009),
        (PVR + 0x4C, 640 * 2 // 8), (PVR + 0x50, 0), (PVR + 0x5C, 1 << 20 | 479 << 10 | 319),
        (PVR + 0x68, 639 << 16), (PVR + 0x6C, 479 << 16), (PVR + 0x74, 1),
        (PVR + 0x78, bits(1.0)), (PVR + 0x7C, 0x0027DF77), (PVR + 0x80, 7),
        (PVR + 0x84, bits(0.0)), (PVR + 0x98, 0x00800408), (PVR + 0xCC, 0x00150208),
        (PVR + 0xD0, 0x100), (PVR + 0xD8, 0x020C0359), (PVR + 0xDC, 0x00280208),
        (PVR + 0xE0, 0x03F1933F), (PVR + 0xE4, 0), (PVR + 0xE8, 0x00160000), (PVR + 0xEC, 0xA8),
        (PVR + 0xF0, 0x00280028), (PVR + 0xF4, 0x400), (PVR + 0x11C, 0x80),
        (0xFF000038, 0x10), (0xFF00003C, 0x10),  # store queues lead to the chip
        (SYSTEM + 0x130, 0x20028C), (SYSTEM + 0x100, 0xFFFFFFFF),
    ]
    data.add("settings", b"".join(words(*pair) for pair in settings) + words(0))

    # Shapes, and how they look.
    shapes = {
        "ring": ring(32, 8, 1.0, 0.42),
        "floor": sheet(24, lambda u, v: (56 * u - 28, 0, 48 * v, 0, 1, 0, 14 * u, 12 * v)),
        "sky": sheet(8, lambda u, v: (80 * u - 40, 60 * v - 30, 0, 0, 0.3, -0.95, 2 * u, 2 * v)),
    }
    shape_at = {name: data.add(None, shape[0]) for name, shape in shapes.items()}
    solid = 1 << 29 | 2 << 22 | 1 << 13 | 1 << 6
    heads = {
        "stone": head(0x808C000A, 6 << 29 | 3 << 27, solid | 5 << 3 | 5,
                      1 << 30 | 1 << 27 | texture_at["stone"]),
        "metal": head(0x808C000A, 6 << 29 | 3 << 27, solid | 5 << 3 | 5,
                      1 << 30 | 1 << 27 | texture_at["metal"]),
        "floor": head(0x808C000A, 6 << 29, solid | 4 << 8 | 4 << 3 | 4,
                      1 << 31 | 1 << 27 | texture_at["floor"]),
    }
    head_at = {name: data.add(None, content) for name, content in heads.items()}

    def thing(shape, look, place, angles=(0, 0, 0, 0)):
        x, y, z = place
        return (words(*angles, 0) + floats(x, y, z)
                + words(head_at[look], shape_at[shape], shapes[shape][1], 0))

    scenery = [thing("floor", "floor", (0, -2.6, 1.2)), thing("sky", "metal", (0, 6, 47))]
    rings = []
    for i in range(56):
        # From the front to the back, wider and wider.
        z = 6.0 + 26.0 * (i * 23 % 56) / 56
        side = z * 0.52
        place = (random.between(-side, side), random.between(-1.6, side * 0.6), z)
        speed = [random.next() % 512 + 64 for _ in range(2)]
        angles = (random.next() & 0xFFFF, speed[0], random.next() & 0xFFFF, speed[1])
        rings.append(thing("ring", ["stone", "metal"][i % 2], place, angles))
    objects = data.add("objects", b"".join(scenery + rings))

    def sprites(name, first, count, dots):
        """`count` pictures with so many dots in all."""
        area = [random.between(0.4, 1.6) for _ in range(count)]
        out = first + words(count)
        for part in area:
            size = min(400.0, math.sqrt(dots * part / sum(area)))
            out += words(random.next() & 0x1FFFF, random.next() % 700 + 50)
            out += floats(random.between(-20, 480 - size + 20), size, random.between(0.03, 0.2))
            shade = random.next() % 64 + 192
            out += words((random.next() % 96 + 128) << 24 | shade * 0x10101)
        return data.add(name, out)

    see_through = 4 << 29 | 5 << 26 | 2 << 22 | 1 << 20 | 1 << 13 | 3 << 6 | 4 << 3 | 4
    smoke_head = head(0x828C000A, 6 << 29, see_through, 2 << 27 | texture_at["smoke"])
    holes = 1 << 29 | 2 << 22 | 1 << 13 | 1 << 6 | 3 << 3 | 3
    fence_head = head(0x848C000A, 6 << 29, holes, 0 << 27 | texture_at["fence"])
    screen = 640 * 480
    levels = [  # rings, pictures with holes, smoke in screens, things to think about
        (14, 3, 0.5, 14, 9000),
        (27, 5, 1.5, 30, 14500),
        (56, 8, 3.0, 60, 21000),
        (4, 3, 6.0, 80, 6000),
    ]
    rows = b""
    for i, (count, fences, layers, puffs, thoughts) in enumerate(levels):
        front = sprites(f"fences_{i}", fence_head, fences, screen * 0.05 * fences)
        clouds = sprites(f"smoke_{i}", smoke_head, puffs, screen * layers)
        rows += words(count + len(scenery), objects, front, clouds, thoughts) + bytes(44)
    data.add("levels", rows)

    data.add("projection", floats(FOCAL, 0, 0, 0, 0, -FOCAL, 0, 0, 320, 240, 0, 1, 0, 0, 0, 0))
    data.add("light", floats(0.48, 0.64, -0.6))
    data.add("light_scale", floats(100.0, 150.0))
    data.add("sprite_scale", floats(5.0e-3 * 1.1))
    data.add("wall", floats(100.0))
    data.add("far_away", floats(1e9))
    table = [0xFF000000 | min(255, i) * 0x10101 for i in range(256)]
    data.add("colors", words(*table))
    data.add("bit_table", bytes(bin(i).count("1") for i in range(256)))

    # Things in a list that jumps around in memory.
    count = 1024
    order = list(range(count))
    for i in range(count - 1, 0, -1):
        k = random.next() % (i + 1)
        order[i], order[k] = order[k], order[i]
    after = {order[i]: order[(i + 1) % count] for i in range(count)}
    base = data.add("things", b"")
    out = b""
    for i in range(count):
        kind = [0, 0, 0, 1, 2, 2, 3, 0][random.next() % 8]
        out += floats(*(random.between(0, 100) for _ in range(3)))
        speeds = [bits(random.between(-1, 1)) for _ in range(3)]
        if kind in (2, 3):
            speeds[1] = random.next()
        out += words(*speeds, kind, base + 32 * after[i])
    data.add(None, out)

    # Memory that only the program writes.
    data.add("flags", words(4, 0, 0))
    for name, size in [("frame_word", 4), ("think_result", 4), ("matrix", 64), ("light_here", 16)]:
        data.add(name, bytes(size))
    data.add("scratch", b"")

    source = "\n".join((HERE / "dc-load" / name).read_text()
                       for name in ("main.s", "objects.s", "think.s"))
    # The places of the functions are needed for a table, so everything runs twice.
    symbols = {**data.names, "LEVEL_SHIFT": -8, "kinds": 0}
    _, names = assemble(source, ENTRY, symbols)
    symbols["kinds"] = data.base + len(data.bytes) + 0x10000
    kinds = words(*(names[f"kind_{name}"] for name in ("flies", "looks", "counts", "copies")))
    code, _ = assemble(source, ENTRY, symbols)
    assert ENTRY + len(code) <= DATA
    # `scratch` takes 64 KiB behind the data; the table lies behind that.
    content = data.bytes + bytes(0x10000) + kinds
    for i, (count, *_rest) in enumerate(levels):
        triangles = count * shapes["ring"][2] + shapes["floor"][2] + shapes["sky"][2]
        print(f"level {i}: {triangles} triangles")
    return code + bytes(DATA - ENTRY - len(code)) + bytes(content)


def main():
    folder = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else HERE.parent
    path = folder / "nostyra-test-dc-load.elf"
    path.write_bytes(elf(build()))
    print(f"{path.name} sha1 {hashlib.sha1(path.read_bytes()).hexdigest()} {path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
