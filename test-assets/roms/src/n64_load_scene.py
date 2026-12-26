"""The scene of the Nintendo 64 load ROM: textures, meshes and commands for the RDP.

All vertices are in front of the camera and on the screen or near it, so the program needs
no clipping. Each of the four pictures has its own vertices, already projected.
"""
import math
import random
import struct
from dataclasses import dataclass, field

FRAMES = 4
FOCUS = 200.0
NEAR, FAR = 1.0, 64.0
# The most that may come out of the setup: per step, and as a value.
LIMIT, LARGEST = 2.0 ** 30, 0x7FFFFE00

# Other modes, upper word (without the command) and lower word.
ONE_CYCLE, TWO_CYCLES, FILL = 0, 1 << 20, 3 << 20
PERSPECTIVE, PALETTE, BILINEAR = 1 << 19, 1 << 15, 1 << 13 | 1 << 11 | 1 << 10
DITHER = 0  # magic square
NO_ALPHA_DITHER = 3 << 4
SOLID = 0x0040 | 0x0020 | 0x0010 | 0x0008 | 0x2000  # read, write and compare depth, smooth edges
SMOKE = 0x4000 | 0x0800 | 0x0100 | 0x0080 | 0x0040 | 0x0010 | 0x0008
FLAT = 0x4000 | 0x0200 | 0x0040
MIX = 0x0050_0000  # pixel and picture by the alpha of the pixel, in both cycles
EDGES = 0x0055_0000  # the same by coverage
FOG = 0xC800_0000  # first cycle: fog and pixel by the alpha of the shade


def cmd(high, low):
    return struct.pack(">II", high & 0xFFFFFFFF, low & 0xFFFFFFFF)


def combine(first, second):
    """Each: ((a, b, c, d) for colours, (a, b, c, d) for alpha)."""
    (a0, b0, c0, d0), (e0, f0, g0, h0) = first
    (a1, b1, c1, d1), (e1, f1, g1, h1) = second
    high = 0x3C << 24 | a0 << 20 | c0 << 15 | e0 << 12 | g0 << 9 | a1 << 5 | c1
    low = (b0 << 28 | b1 << 24 | e1 << 21 | g1 << 18 | d0 << 15 | f0 << 12 | h0 << 9 | d1 << 6
           | f1 << 3 | h1)
    return cmd(high, low)


TEXTURE_SHADE = ((1, 15, 4, 7), (7, 7, 7, 4))
TEXTURE_SHADE_ALPHA = ((1, 15, 4, 7), (1, 7, 4, 7))
TEXTURE = ((15, 15, 31, 1), (7, 7, 7, 1))
SHADE = ((15, 15, 31, 4), (7, 7, 7, 4))
PASS = ((15, 15, 31, 0), (7, 7, 7, 0))
PRIMITIVE = ((15, 15, 31, 3), (7, 7, 7, 3))

SYNC = cmd(0x27000000, 0)


def modes(high, low):
    return cmd(0x2F000000 | high, low)


def load_block(offset, texels, step, tile):
    """Loads `texels` of 16 bits; `offset` is put right by `Scene.place`."""
    return (cmd(0x3D100000, offset) + cmd(0x35100000, 0x07000000) + cmd(0x26000000, 0)
            + cmd(0x33000000, 0x07000000 | (texels - 1) << 12 | step) + SYNC + tile)


def tile(kind, size, line, width, height, mask):
    settings = mask << 14 | mask << 4
    return (cmd(0x35000000 | kind << 21 | size << 19 | line << 9, settings)
            + cmd(0x32000000, (width - 1) << 14 | (height - 1) << 2))


@dataclass
class Batch:
    commands: bytes
    triangles: list = field(default_factory=list)
    first_word: int = 0x0F000000
    indices: bytes = b""


class Scene:
    def __init__(self):
        self.batches, self.vertices = [], [[] for _ in range(FRAMES)]
        self.textures, self.models = bytearray(), []

    def add_texture(self, data):
        at = len(self.textures)
        self.textures += data.ljust(len(data) + 63 & ~63, b"\0")
        return at

    def vertex(self, places, colour, s, t):
        """`places`: x, y, z in front of the camera for each picture."""
        number = len(self.vertices[0])
        for picture, (x, y, z) in zip(self.vertices, places):
            near = 1.0 / z
            depth = FAR / (FAR - NEAR) * (1 - NEAR / z) * 0x7FFF
            fog = min(255.0, max(0.0, (z - 8) * 7))
            shade = [min(255.0, max(0.0, c)) * 65536 for c in colour[:3]]
            alpha = fog if len(colour) == 3 else colour[3]
            picture.append([
                round((160 + FOCUS * x * near) * 4) / 4, round((110 - FOCUS * y * near) * 4) / 4,
                *shade, alpha * 65536, s * 32 * 65536 * near, t * 32 * 65536 * near,
                near * 2.0 ** 31 * 0.99, depth * 65536,
            ])
        x, y, z = places[0]
        self.models.append((x, y, z, s, t, colour[:3]))
        return number

    def place(self, commands, textures):
        out = bytearray(commands)
        for at in range(0, len(out), 8):
            if out[at] == 0x3D:
                low = struct.unpack_from(">I", out, at + 4)[0]
                struct.pack_into(">I", out, at + 4, low + textures)
        return bytes(out)

    def is_calm(self, corners):
        """Whether no number of the setup gets too large for the RDP."""
        for picture in self.vertices:
            a, b, c = sorted((picture[n] for n in corners), key=lambda v: v[1])
            dxh, dyh, dxm, dym = c[0] - a[0], c[1] - a[1], b[0] - a[0], b[1] - a[1]
            cross = dxm * dyh - dxh * dym
            if cross == 0:
                continue
            if dyh == 0 or abs(cross) < 1:
                return False
            for n in range(2, 10):
                d2, d3 = b[n] - a[n], c[n] - a[n]
                across = (d2 * dyh - d3 * dym) / cross
                down = (d3 * dxm - d2 * dxh) / cross
                along = down + across * dxh / dyh
                largest = max(abs(a[n]), abs(a[n] - along))
                if max(map(abs, (across, down, along))) > LIMIT or largest > LARGEST:
                    return False
        return True

    def finish(self):
        for batch in self.batches:
            calm = [t for t in batch.triangles if self.is_calm(t)]
            batch.indices = b"".join(struct.pack(">4H", *corners, 0) for corners in calm)
        self.frames = [
            b"".join(struct.pack(">10f", *vertex) for vertex in picture)
            for picture in self.vertices
        ]
        models = self.models[:3008]
        models += models[:3008 - len(models)]
        self.rsp_vertices = b"".join(
            struct.pack(
                ">4h2h4B", int(x * 256), int(y * 256), int(z * 256), 0, int(s * 32) & 0x7FFF,
                int(t * 32) & 0x7FFF, *(max(0, min(255, int(c))) for c in colour), 255,
            )
            for x, y, z, s, t, colour in models
        )


def noise_texture(rng, size, colours):
    """Soft spots in the given colours, as numbers of colours per texel."""
    waves = [(rng.randrange(1, 4), rng.randrange(1, 4), rng.random() * 6.28) for _ in range(6)]
    out = []
    for y in range(size):
        for x in range(size):
            value = sum(math.sin((a * x + b * y) / size * 6.2832 + c) for a, b, c in waves) / 6
            value += rng.random() * 0.25
            out.append(int(max(0.0, min(0.999, value * 0.5 + 0.45)) * colours))
    return out


def rgba16(r, g, b, a=1):
    return int(r) >> 3 << 11 | int(g) >> 3 << 6 | int(b) >> 3 << 1 | a


def halves(values):
    return struct.pack(f">{len(values)}H", *values)


def build_scene(images, depth):
    rng = random.Random(1996)
    scene = Scene()
    grass = [scene.add_texture(halves([
        rgba16(60 + v * 5, 90 + v * 9, 40 + v * 3) for v in noise_texture(rng, 32, 16)
    ])) for _ in range(4)]
    metal = []
    for hue in range(4):
        texels = noise_texture(rng, 64, 16)
        packed = bytes(a << 4 | b for a, b in zip(texels[::2], texels[1::2]))
        palette = halves([rgba16(*(min(255, 40 + v * c) for c in ((14, 8, 6), (6, 9, 14), (12, 12, 5), (9, 13, 9))[hue])) for v in range(16)])
        metal.append((scene.add_texture(packed), scene.add_texture(palette)))
    puff = scene.add_texture(bytes(
        (12 + n % 4) << 4 | max(0, int(15 - math.hypot(n % 32 - 15.5, n // 32 - 15.5)))
        for n in range(1024)
    ))

    # The picture's address comes from the program as the first command: depth is cleared
    # with ordinary pixels instead, those of the sky, which is behind everything else.
    sky = (
        cmd(0x2D000000, 320 << 14 | 240 << 2) + cmd(0x3E000000, depth) + SYNC
        + modes(ONE_CYCLE | NO_ALPHA_DITHER, 0x0040 | 0x0020 | 0x0200 | EDGES)
        + combine(SHADE, SHADE) + cmd(0x38000000, 0x90A0C0FF) + cmd(0x39000000, 0x00000008)
    )
    corners = []
    for x, y, colour in ((-0.85, 0.6, (40, 70, 160)), (0.85, 0.6, (40, 70, 160)),
                         (0.85, -0.7, (170, 180, 200)), (-0.85, -0.7, (170, 180, 200))):
        corners.append(scene.vertex([(x * 63.9, y * 63.9, 63.9)] * FRAMES, (*colour, 255.0), 0, 0))
    scene.batches.append(Batch(sky, [(corners[0], corners[1], corners[2]), (corners[0], corners[2], corners[3])]))

    # The landscape: 32 by 32 squares, in 16 pieces with a texture each.
    def height(x, z, shift):
        return -1.6 + 0.35 * math.sin(x * 1.1 + shift) * math.cos(z * 0.6) + 0.02 * z

    points = {}
    for row in range(33):
        z = 2.0 * (22.0 ** (row / 32))
        for column in range(33):
            x = (column - 16) / 16 * z * 0.95
            places = [(x, height(x, z + n * 0.2, n * 0.05), z) for n in range(FRAMES)]
            slope = height(x + 0.1, z, 0) - height(x, z, 0)
            light = 170 + slope * 900
            points[row, column] = scene.vertex(places, (light, light, light * 0.95), column * 16, row * 16)
    for piece in range(16):
        top, left = piece // 4 * 8, piece % 4 * 8
        commands = (
            SYNC + modes(TWO_CYCLES | PERSPECTIVE | BILINEAR | NO_ALPHA_DITHER, SOLID | FOG | 0x0005_0000 | 0x0010_0000)
            + combine(TEXTURE_SHADE, PASS)
            + load_block(grass[(piece * 7) % 4], 1024, 256, tile(0, 2, 8, 32, 32, 5))
        )
        triangles = []
        for row in range(top, top + 8):
            for column in range(left, left + 8):
                a, b = points[row, column], points[row, column + 1]
                c, d = points[row + 1, column], points[row + 1, column + 1]
                triangles += [(a, c, b), (b, c, d)]
        scene.batches.append(Batch(commands, triangles))

    # Spheres with a palette texture.
    for ball in range(12):
        x0, y0 = (ball % 6 - 2.5) * 1.35, (0.75 if ball < 6 else -0.45) + 0.2 * (ball % 3)
        z0, radius = 5.0 + ball % 4 * 0.7, 0.62
        ring = []
        for row in range(9):
            for column in range(13):
                up, around = math.pi * row / 8, 2 * math.pi * column / 12
                places = []
                for n in range(FRAMES):
                    turn = around + n * 0.12
                    normal = (math.sin(up) * math.cos(turn), math.cos(up), math.sin(up) * math.sin(turn))
                    places.append(tuple(c + radius * v for c, v in zip((x0, y0, z0), normal)))
                light = 110 + 140 * max(0.0, 0.5 * math.cos(up) - 0.6 * math.sin(up) * math.sin(around))
                ring.append(scene.vertex(places, (light, light, light, 255.0), column * 16, row * 16))
        texture, palette = metal[ball % 4]
        commands = (
            SYNC + modes(ONE_CYCLE | PERSPECTIVE | BILINEAR | PALETTE | NO_ALPHA_DITHER, SOLID | EDGES)
            + combine(TEXTURE_SHADE, TEXTURE_SHADE)
            + cmd(0x3D100000, palette) + cmd(0x35000100, 0x07000000) + cmd(0x26000000, 0)
            + cmd(0x30000000, 0x07000000 | 15 << 14) + SYNC
            + load_block(texture, 1024, 512, tile(2, 0, 4, 64, 64, 6))
        )
        triangles = []
        for row in range(8):
            for column in range(12):
                a = ring[row * 13 + column]
                b, c, d = ring[row * 13 + column + 1], ring[row * 13 + column + 13], ring[row * 13 + column + 14]
                triangles += [(a, b, c), (b, d, c)]
        scene.batches.append(Batch(commands, triangles))

    # Smoke: squares that face the camera, half transparent.
    triangles = []
    for number in range(64):
        x0, y0, z0 = rng.uniform(-2.6, 2.6), rng.uniform(-1.0, 1.0), rng.uniform(3.2, 7.0)
        size = 0.11 * z0
        colour = (230, 225, 220, 120.0)
        corner = [
            scene.vertex([(x0 + size * a + n * 0.02, y0 + size * b + n * 0.03, z0) for n in range(FRAMES)], colour, 16 + 16 * a, 16 - 16 * b)
            for a, b in ((-1, 1), (1, 1), (1, -1), (-1, -1))
        ]
        triangles += [(corner[0], corner[1], corner[2]), (corner[0], corner[2], corner[3])]
    commands = (
        SYNC + modes(ONE_CYCLE | PERSPECTIVE | BILINEAR | NO_ALPHA_DITHER, SMOKE | MIX)
        + combine(TEXTURE_SHADE_ALPHA, TEXTURE_SHADE_ALPHA)
        + load_block(puff, 512, 512, tile(3, 1, 4, 32, 32, 5))
    )
    scene.batches.append(Batch(commands, triangles))

    # In front of everything: a dark box and forty small pictures.
    texture, palette = metal[2]
    commands = (
        SYNC + modes(ONE_CYCLE | NO_ALPHA_DITHER, FLAT | MIX) + combine(PRIMITIVE, PRIMITIVE)
        + cmd(0x3A000000, 0x10204080)
        + cmd(0x36000000 | 312 << 14 | 232 << 2, 8 << 14 | 200 << 2)
        + SYNC + modes(ONE_CYCLE | PALETTE | BILINEAR | NO_ALPHA_DITHER, FLAT | MIX)
        + combine(TEXTURE, TEXTURE)
        + cmd(0x3D100000, palette) + cmd(0x35000100, 0x07000000) + cmd(0x26000000, 0)
        + cmd(0x30000000, 0x07000000 | 15 << 14) + SYNC
        + load_block(texture, 1024, 512, tile(2, 0, 4, 64, 64, 6))
    )
    for number in range(40):
        x, y = 14 + number % 20 * 15, 203 + number // 20 * 14
        commands += cmd(0x24000000 | (x + 13) << 14 | (y + 12) << 2, x << 14 | y << 2)
        commands += cmd((number * 5 % 48) << 21 | (number * 11 % 48) << 5, 1 << 26 | 1 << 10)
    scene.batches.append(Batch(commands + SYNC + cmd(0x29000000, 0)))
    scene.textures = bytes(scene.textures)
    scene.finish()
    return scene
