"""The RSP program of the Nintendo 64 load ROM: geometry and sound.

For each of 94 batches it fetches 32 vertices, transforms them by a matrix with 16 bits of
fraction, divides by w, lights them, and stores them; then it goes through 48 triangles:
sorting, edges, slopes with the divider, changes of eight values, and 176 bytes of commands
each, sent to RAM. Then it mixes 32 voices through a filter of eight steps.
"""
import random
import struct

ZERO, AT, V0, V1, A0, A1, A2, A3 = range(8)
T0, T1, T2, T3, T4, T5, T6, T7 = range(8, 16)
S0, S1, S2, S3, S4, S5, S6, S7, T8, T9 = range(16, 26)
RA = 31
BATCHES, TRIANGLES = 94, 48
INPUT, VERTICES, INDICES, COMMANDS = 0x200, 0x400, 0x800, 0x900
OPS = {
    "mulf": 0, "mudl": 4, "mudm": 5, "mudn": 6, "mudh": 7, "macf": 8, "madl": 12, "madm": 13,
    "madn": 14, "madh": 15, "add": 16, "sub": 17, "addc": 20, "subc": 21, "sar": 29, "lt": 32,
    "ge": 35, "cl": 36, "ch": 37, "mrg": 39, "and": 40, "xor": 44, "rcp": 48, "rcpl": 49,
    "rcph": 50, "mov": 51,
}


class Rsp:
    def __init__(self):
        self.words, self.labels, self.fixups = [], {}, []

    def emit(self, word):
        self.words.append(word & 0xFFFFFFFF)

    def label(self, name):
        self.labels[name] = len(self.words)

    def i(self, op, rs, rt, imm):
        self.emit(op << 26 | rs << 21 | rt << 16 | imm & 0xFFFF)

    def r(self, funct, rs=0, rt=0, rd=0, sh=0):
        self.emit(rs << 21 | rt << 16 | rd << 11 | sh << 6 | funct)

    def addi(self, rt, rs, imm):
        self.i(0x09, rs, rt, imm)

    def branch(self, op, rs, rt, target):
        """Without the slot: the next instruction goes there."""
        self.fixups.append((len(self.words), target))
        self.i(op, rs, rt, 0)

    def v(self, name, vd, vs, vt, e=0):
        self.emit(0x4A000000 | e << 21 | vt << 16 | vs << 11 | vd << 6 | OPS[name])

    def load(self, kind, vt, e, offset, base):
        self.emit(0x32 << 26 | base << 21 | vt << 16 | kind << 11 | e << 7 | offset & 0x7F)

    def store(self, kind, vt, e, offset, base):
        self.emit(0x3A << 26 | base << 21 | vt << 16 | kind << 11 | e << 7 | offset & 0x7F)

    def mfc0(self, rt, rd):
        self.emit(0x10 << 26 | rt << 16 | rd << 11)

    def mtc0(self, rt, rd):
        self.emit(0x10 << 26 | 4 << 21 | rt << 16 | rd << 11)

    def dma(self, name, to_ram, inside, outside, length):
        """`inside` a constant; `outside` a register, which moves on."""
        self.addi(T0, ZERO, inside)
        self.mtc0(T0, 0)
        self.mtc0(outside, 1)
        self.addi(T0, ZERO, length - 1)
        self.mtc0(T0, 3 if to_ram else 2)
        self.label(name)
        self.mfc0(T0, 6)
        self.branch(5, T0, ZERO, name)
        self.addi(outside, outside, 0)
        self.addi(outside, outside, length)

    def code(self):
        for at, target in self.fixups:
            self.words[at] |= self.labels[target] - at - 1 & 0xFFFF
        assert len(self.words) <= 1024, len(self.words)
        return b"".join(struct.pack(">I", word) for word in self.words)


SHORT, LONG, DOUBLE, QUAD, PACKED, UNSIGNED = 1, 2, 3, 4, 6, 7
# Vector registers with fixed contents: numbers, matrix (whole and fraction), light.
CONSTANTS, WHOLE, PART, LIGHT, VIEW, NIL = 31, 8, 12, 16, 17, 0


def geometry(m):
    m.i(0x23, ZERO, S0, 0x100)  # lw: vertices in RAM
    m.i(0x23, ZERO, S1, 0x104)  # room for the output
    m.addi(S2, ZERO, BATCHES)
    m.v("xor", NIL, NIL, NIL)
    m.addi(T1, ZERO, 0)
    m.load(QUAD, CONSTANTS, 0, 0, T1)
    for n in range(4):
        m.load(QUAD, WHOLE + n, 0, 4 + n, T1)
        m.load(QUAD, PART + n, 0, 8 + n, T1)
    m.load(QUAD, LIGHT, 0, 1, T1)
    m.load(QUAD, VIEW, 0, 2, T1)

    m.label("batch")
    m.dma("fetch", False, INPUT, S0, 512)
    m.addi(S3, ZERO, INPUT)
    m.addi(S4, ZERO, VERTICES)
    m.addi(S5, ZERO, 16)
    m.label("vertices")
    # Two vertices at a time: 1 = both places, 2 = both colours, 3 = texture.
    m.load(DOUBLE, 1, 0, 0, S3)
    m.load(DOUBLE, 1, 8, 2, S3)
    m.load(LONG, 3, 0, 2, S3)
    m.load(LONG, 3, 8, 6, S3)
    m.load(PACKED, 2, 0, 1, S3)
    # Clip coordinates: 4 whole, 5 fraction.
    m.v("mudn", 5, PART + 3, CONSTANTS, 9)
    m.v("madh", 4, WHOLE + 3, CONSTANTS, 9)
    m.v("madn", 5, PART + 0, 1, 4)
    m.v("madh", 4, WHOLE + 0, 1, 4)
    m.v("madn", 5, PART + 1, 1, 5)
    m.v("madh", 4, WHOLE + 1, 1, 5)
    m.v("madn", 5, PART + 2, 1, 6)
    m.v("madh", 4, WHOLE + 2, 1, 6)
    m.addi(S3, S3, 32)
    m.v("ch", 6, 4, 4, 7)
    m.addi(S5, S5, -2)
    m.v("cl", 6, 5, 5, 7)
    m.emit(0x12 << 26 | 2 << 21 | T2 << 16 | 1 << 11)  # cfc2 vcc
    # 1 / w for both, made better by one step.
    for lane, other in ((3, 11), (7, 15)):
        m.v("rcph", 7, lane, 4, other)
        m.v("rcpl", 18, lane, 5, other)
        m.v("rcph", 7, lane, NIL, 8)
    m.v("mudl", 19, 18, 5, 7)
    m.v("madm", 19, 7, 5, 7)
    m.v("madn", 19, 18, 4, 7)
    m.v("madh", 20, 7, 4, 7)
    m.v("mudn", 19, 19, CONSTANTS, 10)
    m.v("madh", 20, 20, CONSTANTS, 10)
    m.v("mudl", 21, 18, 19)
    m.v("madm", 21, 7, 19)
    m.v("madn", 18, 18, 20)
    m.v("madh", 7, 7, 20)
    # Divides, and moves to the middle of the screen.
    m.v("mudl", 21, 5, 18, 7)
    m.v("madm", 21, 4, 18, 7)
    m.v("madn", 21, 5, 7, 7)
    m.v("madh", 22, 4, 7, 7)
    m.v("mudh", 23, VIEW, CONSTANTS, 9)
    m.v("madm", 22, 22, VIEW)
    m.v("add", 22, 22, 23)
    # Light: how much each vertex faces it, times its colour.
    m.v("mulf", 24, 2, LIGHT)
    m.v("add", 25, 24, 24, 3)
    m.v("add", 24, 24, 25, 6)
    m.v("ge", 24, 24, NIL)
    m.v("mulf", 25, 2, 24, 4)
    m.v("add", 25, 25, LIGHT, 7)
    m.v("mudm", 26, 3, VIEW, 7)
    for n, half in ((0, 0), (1, 8)):
        base = 4 * n
        m.store(DOUBLE, 4, half, base + 0, S4)
        m.store(DOUBLE, 5, half, base + 1, S4)
        m.store(DOUBLE, 22, half, base + 2, S4)
        m.store(PACKED, 25, 0, base + 3, S4)
        m.store(LONG, 26, half, 2 * base + 7, S4)
    m.r(0x21, rs=T2, rt=V0, rd=V0)
    m.branch(5, S5, ZERO, "vertices")
    m.addi(S4, S4, 64)

    # Triangles.
    m.addi(S3, ZERO, INDICES)
    m.addi(S5, ZERO, TRIANGLES)
    m.addi(S4, ZERO, COMMANDS)
    m.addi(S6, ZERO, 8)
    m.label("triangles")
    for n, reg in enumerate((T1, T2, T3)):
        m.i(0x24, S3, reg, n)  # lbu
        m.r(0, rt=reg, rd=reg, sh=5)
        m.addi(reg, reg, VERTICES)
    # Sorted by y.
    for n, (a, b) in enumerate(((T1, T2), (T2, T3), (T1, T2))):
        m.i(0x21, a, T4, 18)  # lh
        m.i(0x21, b, T5, 18)
        m.r(0x2A, rs=T5, rt=T4, rd=T6)
        m.branch(4, T6, ZERO, f"sorted{n}")
        m.r(0x21, rs=a, rd=T7)
        m.r(0x21, rs=b, rd=a)
        m.r(0x21, rs=T7, rd=b)
        m.label(f"sorted{n}")
    for n, reg in enumerate((T1, T2, T3)):
        m.load(DOUBLE, 1 + n, 0, 2, reg)  # place on the screen
        m.load(DOUBLE, 1 + n, 8, 1, reg)
        m.load(UNSIGNED, 4 + n, 0, 3, reg)  # colour and texture
    m.v("sub", 7, 3, 1)  # long edge
    m.v("sub", 18, 2, 1)  # upper edge
    m.v("sub", 19, 3, 2)  # lower edge
    m.v("mudh", 20, 7, 18, 9)
    m.v("sar", 21, 0, 0, 9)
    m.v("mudh", 20, 18, 7, 9)
    m.v("sar", 22, 0, 0, 9)
    m.v("sub", 20, 21, 22)
    m.emit(0x12 << 26 | 0 << 21 | T4 << 16 | 20 << 11)  # mfc2: which way it faces
    # Slopes of the edges, and one over the area.
    for lane, edge in ((0, 7), (1, 18), (2, 19), (3, 20)):
        m.v("rcp", 23, lane, edge, 9)
        m.v("rcph", 24, lane, NIL, 8)
    m.r(3, rt=T4, rd=T5, sh=31)
    m.v("mov", 25, 0, 7, 8)
    m.i(0x0C, T5, T5, 0x80)
    m.v("mov", 25, 1, 18, 8)
    m.i(0x0D, T5, T5, 0x0F00)
    m.v("mov", 25, 2, 19, 8)
    m.i(0x29, S4, T5, 0)
    m.v("mudm", 26, 25, 23)
    m.v("madh", 26, 25, 24)
    m.v("madn", 27, NIL, NIL)
    # How eight values change to the right, down and along the edge.
    m.v("sub", 28, 6, 4)
    m.v("sub", 29, 5, 4)
    m.v("mudh", 30, 29, 7, 9)
    m.v("madh", 30, 28, 18, 9)
    m.v("sar", 1, 0, 0, 9)
    m.v("sar", 2, 0, 0, 8)
    m.v("mudh", 30, 28, 18, 8)
    m.v("madh", 30, 29, 7, 8)
    m.v("sar", 3, 0, 0, 9)
    m.v("sar", 5, 0, 0, 8)
    for part, whole, low, high in ((1, 2, 6, 19), (3, 5, 20, 21)):
        m.v("mudl", 30, part, 23, 11)
        m.v("madm", 30, whole, 23, 11)
        m.v("madn", low, part, 24, 11)
        m.v("madh", high, whole, 24, 11)
    m.v("mudl", 30, 6, 27, 8)
    m.v("madm", 30, 19, 27, 8)
    m.v("madn", 28, 6, 26, 8)
    m.v("madh", 29, 19, 26, 8)
    m.v("addc", 28, 28, 20)
    m.v("add", 29, 29, 21)
    m.v("mudm", 30, 29, VIEW, 7)
    m.v("sub", 4, 4, 30)
    for n, reg in enumerate((T1, T2, T3)):
        m.i(0x25, reg, T6, 18)
        m.i(0x29, S4, T6, 2 + 2 * n)
    for n in range(3):
        for k, reg in enumerate((25, 27, 26, 23)):
            m.store(SHORT, reg, 2 * n, 4 + 4 * n + k, S4)
    # 32 bytes of edges, then colours and texture in the order of the RDP.
    m.addi(S7, S4, 32)
    for half, base in ((0, 0), (8, 8)):
        for n, reg in enumerate((4, 19, 30, 6, 29, 21, 28, 20)):
            m.store(DOUBLE, reg, half, base + n, S7)
    m.store(DOUBLE, 22, 0, 16, S7)
    m.store(DOUBLE, 24, 0, 17, S7)
    m.addi(S4, S4, 176)
    m.addi(S6, S6, -1)
    m.branch(5, S6, ZERO, "room")
    m.addi(S5, S5, -1)
    m.dma("send", True, COMMANDS, S1, 1408)
    m.addi(S4, ZERO, COMMANDS)
    m.addi(S6, ZERO, 8)
    m.label("room")
    m.branch(5, S5, ZERO, "triangles")
    m.addi(S3, S3, 4)
    m.i(0x23, ZERO, S1, 0x104)
    m.addi(S2, S2, -1)
    m.branch(5, S2, ZERO, "batch")
    m.r(0)


def sound(m, samples):
    """32 voices, 128 samples at a time: filter, volume, and two sums."""
    blocks = samples // 128
    m.i(0x23, ZERO, S1, 0x108)  # output
    m.i(0x23, ZERO, S0, 0x100)  # any data will do as input
    m.addi(S2, ZERO, blocks + 1)
    m.label("sound")
    m.addi(S3, ZERO, 0xA00)
    m.addi(T1, ZERO, 32)
    m.label("silence")
    m.store(QUAD, NIL, 0, 0, S3)
    m.addi(T1, T1, -1)
    m.branch(5, T1, ZERO, "silence")
    m.addi(S3, S3, 16)
    m.addi(S4, ZERO, 32)
    m.label("voice")
    m.dma("samples", False, INPUT, S0, 256)
    m.addi(T1, ZERO, INPUT)
    m.addi(S3, ZERO, 0xA00)
    m.addi(S5, ZERO, 16)
    m.v("xor", 1, 1, 1)
    m.label("mix")
    m.load(QUAD, 2, 0, 0, T1)
    # Each sample depends on those before it.
    m.v("mudh", 3, WHOLE, 1, 14)
    m.v("madh", 3, WHOLE + 1, 1, 15)
    for n in range(7):
        m.v("madm", 3, PART + n % 4, 2, 8 + n)
    m.v("madh", 3, 2, CONSTANTS, 9)
    m.v("sar", 4, 0, 0, 9)
    m.v("sar", 5, 0, 0, 8)
    m.v("mudn", 6, 4, CONSTANTS, 9)
    m.v("madh", 1, 5, CONSTANTS, 9)
    m.load(QUAD, 6, 0, 0, S3)
    m.v("mulf", 4, 2, LIGHT, 11)
    m.load(QUAD, 7, 0, 16, S3)
    m.v("mulf", 5, 1, LIGHT, 12)
    m.addi(T1, T1, 16)
    m.v("add", 6, 6, 4)
    m.addi(S5, S5, -1)
    m.v("add", 7, 7, 5)
    m.store(QUAD, 6, 0, 0, S3)
    m.store(QUAD, 7, 0, 16, S3)
    m.branch(5, S5, ZERO, "mix")
    m.addi(S3, S3, 16)
    m.addi(S4, S4, -1)
    m.branch(5, S4, ZERO, "voice")
    m.r(0)
    m.dma("play", True, 0xA00, S1, 512)
    m.i(0x23, ZERO, S0, 0x100)
    m.addi(S2, S2, -1)
    m.branch(5, S2, ZERO, "sound")
    m.r(0)


def rsp_program(scene, out, sound_buffer, samples):
    m = Rsp()
    geometry(m)
    sound(m, samples)
    m.emit(0x0000000D)  # break
    m.r(0)
    m.r(0)
    code = m.code()

    def data(vertices):
        memory = bytearray(4096)
        struct.pack_into(">8h", memory, 0, 0, 1, 2, -1, 0x4000, 32, 0x7F00, 4)
        struct.pack_into(">8h", memory, 0x10, 0x3000, 0x5000, -0x3000, 0x0400, 0x3000, 0x5000, -0x3000, 0x0400)
        struct.pack_into(">8h", memory, 0x20, 0x2800, -0x1E00, 0x3FFF, 0x0040, 0x2800, -0x1E00, 0x3FFF, 0x0040)
        matrix = [[1.25, 0.02, 0.1, 0.1], [0.01, 1.6, 0.03, 0.02], [0.1, 0.05, 1.03, 1.0], [0.5, 0.25, -2.0, 0.0]]
        for n, row in enumerate(matrix):
            fixed = [int(value * 65536) for value in row] * 2
            struct.pack_into(">8h", memory, 0x40 + 16 * n, *(value >> 16 for value in fixed))
            struct.pack_into(">8H", memory, 0x80 + 16 * n, *(value & 0xFFFF for value in fixed))
        struct.pack_into(">3I", memory, 0x100, vertices, out, sound_buffer)
        rng = random.Random(48)
        for n in range(TRIANGLES):
            corners = rng.sample(range(32), 3)
            memory[INDICES + 4 * n: INDICES + 4 * n + 3] = bytes(corners)
        return bytes(memory)

    return code, data
