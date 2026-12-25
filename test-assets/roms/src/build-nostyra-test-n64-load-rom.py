#!/usr/bin/env python3
"""Builds the Nostyra Nintendo 64 load ROM: self-written, GPLv3, no toolchain.

A program that keeps all units of the console as busy as a demanding 3D game does, to
measure how fast an emulator is. Output: nostyra-test-n64-load.z64 next to this script's
parent folder. Python 3 only, byte-for-byte reproducible.

Per picture of the game (every second field, 30 per second):
- CPU: walks through 1024 objects three times and calls one of 128 functions for each (32 KB
  of code, 64 KB of data), then works out the edges and slopes of a quarter of the 4700
  triangles with the FPU and writes them to the command list of the RDP. The first pictures
  take longer, as the lists are made as a whole.
- RSP: transforms and lights 3000 vertices, does the setup work of 4500 triangles (nobody
  uses the result: the CPU's triangles are the ones to be seen) and mixes sound.
- RDP: a landscape with fog in two cycles, spheres, smoke that shines through, a frame of
  small rectangles on top; all with textures, bilinear filter, depth and antialiasing.

The word at offset 0x1008 says how: 0 waits for every second field like a game with 30
pictures per second, 1 never waits, so that the units are busy all the time.

Usage: python build-nostyra-test-n64-load-rom.py [output folder]
"""
import hashlib
import importlib.util
import math
import pathlib
import random
import struct
import sys

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("n64_rom", HERE / "build-nostyra-test-n64-rom.py")
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
sys.path.insert(0, str(HERE))
from n64_load_rsp import rsp_program  # noqa: E402
from n64_load_scene import FRAMES, build_scene  # noqa: E402

Mips, lw, sw, put = base.Mips, base.lw, base.sw, base.put
ENTRY = base.ENTRY
ZERO, AT, V0, V1, A0, A1, A2, A3 = range(8)
T0, T1, T2, T3, T4, T5, T6, T7 = range(8, 16)
S0, S1, S2, S3, S4, S5, S6, S7, T8, T9, K0, K1 = range(16, 28)
GP = 28  # here: goes through ENDS
RA = 31
SP_REG, DPC, MI, VI, AI, PI = 0xA4040000, 0xA4100000, 0xA4300000, 0xA4400000, 0xA4500000, 0xA4600000
FB = (0x00100000, 0x00140000)
DEPTH = 0x00180000
LISTS = 0x00400000  # one per picture of the scene, LIST_SIZE apart
LIST_SIZE = 0x000D0000
OBJECTS = 0x00380000  # 64 KB the functions work on
ENDS = 0x00398000  # where each batch of each list ends
ROUNDS = 3  # through all objects per picture: with these, 30 pictures per second just fit
RSP_OUT = 0x003A0000
SOUND = 0x003C0000
SAMPLES = 1072  # stereo samples per picture: two fields at 32 kHz
VERTEX = 40  # bytes: x y r g b a s t w z as floats


def fpu(m, funct, fd, fs, ft=0):
    m.emit(0x11 << 26 | 16 << 21 | ft << 16 | fs << 11 | fd << 6 | funct)


ADD, SUB, MUL, DIV, MOV, FLOOR, TRUNC = 0, 1, 2, 3, 6, 0x0F, 0x0D
C_EQ, C_LT, C_LE = 0x32, 0x3C, 0x3E


def cvt_s_w(m, fd, fs):
    m.emit(0x11 << 26 | 20 << 21 | fs << 11 | fd << 6 | 0x20)


def lwc1(m, ft, off, rs):
    m.i(0x31, rs, ft, off)


def mfc1(m, rt, fs):
    m.emit(0x11 << 26 | 0 << 21 | rt << 16 | fs << 11)


def mtc1(m, rt, fs):
    m.emit(0x11 << 26 | 4 << 21 | rt << 16 | fs << 11)


def bc1(m, taken, target):
    m.fixups.append((len(m.words), "b", target))
    m.emit(0x11 << 26 | 8 << 21 | int(taken) << 16)
    m.nop()


def mfc0(m, rt, rd):
    m.emit(0x10 << 26 | rt << 16 | rd << 11)


def mtc0(m, rt, rd):
    m.emit(0x10 << 26 | 4 << 21 | rt << 16 | rd << 11)


def move(m, rd, rs):
    m.r(0x21, rs=rs, rd=rd)


def object_functions(rng):
    """128 functions of about 60 instructions: arithmetic, small loads and stores, branches.
    $a0 is the object (64 bytes), $a1 a second one; they may change $v0-$t7."""
    out = []
    for number in range(128):
        m = Mips(0)
        regs = [V0, V1, A2, A3, T0, T1, T2, T3, T4, T5]
        for reg in regs[:5]:
            lw(m, reg, 4 * rng.randrange(2, 12), rng.choice([A0, A1]))
        for reg in regs[5:]:
            m.r(0x21, rs=rng.choice(regs[:5]), rt=rng.choice(regs[:5]), rd=reg)
        label = 0
        while len(m.words) < 56:
            kind = rng.random()
            a, b, d = rng.choice(regs), rng.choice(regs), rng.choice(regs)
            if kind < 0.30:
                m.r(rng.choice([0x21, 0x23, 0x24, 0x25, 0x26, 0x2A, 0x2B]), rs=a, rt=b, rd=d)
            elif kind < 0.45:
                m.i(0x09, a, d, rng.randrange(-200, 200))
            elif kind < 0.55:
                m.r(rng.choice([0, 2, 3]), rt=b, rd=d, sh=rng.randrange(1, 12))
            elif kind < 0.75:
                op, step = rng.choice([(0x23, 4), (0x25, 2), (0x21, 2), (0x24, 1)])
                m.i(op, rng.choice([A0, A1]), d, step * rng.randrange(8 // step, 60 // step))
            elif kind < 0.87:
                op, step = rng.choice([(0x2B, 4), (0x29, 2), (0x28, 1)])
                m.i(op, A0, b, step * rng.randrange(16 // step, 60 // step))
            elif kind < 0.89:
                m.r(0x19, rs=a, rt=b)  # multu
                m.r(0x12, rd=d)  # mflo
            else:
                label += 1
                m.branch(rng.choice([4, 5]), a, b, f"skip{label}")
                m.i(0x09, a, a, 1)
                m.r(0x26, rs=a, rt=d, rd=d)
                m.label(f"skip{label}")
        m.jr(RA)
        # Branches only: the code may run anywhere.
        out.append(m.code())
    return out


def objects(rng):
    """A chain through 1024 objects of 64 bytes in mixed order: next, function, data."""
    order = list(range(1024))
    rng.shuffle(order)
    data = bytearray(rng.randbytes(1024 * 64))
    for here, there in zip(order, order[1:] + [None]):
        link = 0 if there is None else 0x80000000 | OBJECTS + there * 64
        struct.pack_into(">II", data, here * 64, link, rng.randrange(128) * 4)
    return bytes(data), 0x80000000 | OBJECTS + order[0] * 64


def triangle_setup(m):
    """Triangles of a batch: $s0 indices, $s1 count, $s2 output, $s3 vertices, $s4 first
    word of the command. Changes $t0-$t9, $v0, $v1, $a0-$a3 and the FPU."""
    x1, y1, x2, y2, x3, y3 = range(6)
    dxh, dyh, dxm, dym, dxl, dyl = 6, 7, 8, 9, 10, 11
    cross, inverse, slope_h, slope_m, slope_l, part = 12, 13, 14, 15, 16, 17
    zero, one, four, whole = 28, 29, 30, 31
    m.label("triangles")
    for n, reg in enumerate((T0, T1, T2)):
        m.i(0x25, S0, reg, 2 * n)  # lhu
    for reg in (T0, T1, T2):  # index * 40 + vertices
        m.r(0, rt=reg, rd=T3, sh=5)
        m.r(0, rt=reg, rd=T4, sh=3)
        m.r(0x21, rs=T3, rt=T4, rd=T3)
        m.r(0x21, rs=T3, rt=S3, rd=reg)
    for reg, x, y in ((T0, x1, y1), (T1, x2, y2), (T2, x3, y3)):
        lwc1(m, x, 0, reg)
        lwc1(m, y, 4, reg)
    # Triangles that face away are left out.
    fpu(m, SUB, dxm, x2, x1)
    fpu(m, SUB, dyh, y3, y1)
    fpu(m, SUB, dxh, x3, x1)
    fpu(m, SUB, dym, y2, y1)
    fpu(m, MUL, 18, dxm, dyh)
    fpu(m, MUL, 19, dxh, dym)
    fpu(m, C_LE, 0, 18, 19)
    bc1(m, True, "next_triangle")
    # Sorts by y.
    corners = ((T0, x1, y1), (T1, x2, y2), (T2, x3, y3))
    for n, (a, b) in enumerate(((0, 1), (1, 2), (0, 1))):
        (ra, xa, ya), (rb, xb, yb) = corners[a], corners[b]
        fpu(m, C_LT, 0, yb, ya)
        bc1(m, False, f"sorted{n}")
        move(m, T3, ra)
        move(m, ra, rb)
        move(m, rb, T3)
        for p, q in ((xa, xb), (ya, yb)):
            fpu(m, MOV, 18, p)
            fpu(m, MOV, p, q)
            fpu(m, MOV, q, 18)
        m.label(f"sorted{n}")
    for d, a, b in ((dxh, x3, x1), (dyh, y3, y1), (dxm, x2, x1), (dym, y2, y1), (dxl, x3, x2), (dyl, y3, y2)):
        fpu(m, SUB, d, a, b)
    fpu(m, MUL, 18, dxm, dyh)
    fpu(m, MUL, 19, dxh, dym)
    fpu(m, SUB, cross, 18, 19)
    fpu(m, DIV, inverse, one, cross)
    fpu(m, DIV, slope_h, dxh, dyh)
    for name, slope, dx, dy in (("m", slope_m, dxm, dym), ("l", slope_l, dxl, dyl)):
        fpu(m, MOV, slope, zero)
        fpu(m, C_EQ, 0, dy, zero)
        bc1(m, True, f"flat_{name}")
        fpu(m, DIV, slope, dx, dy)
        m.label(f"flat_{name}")
    fpu(m, FLOOR, 18, y1)
    cvt_s_w(m, 18, 18)
    fpu(m, SUB, part, y1, 18)
    # First word: command, whether the long edge is on the left, the three y.
    move(m, V0, S4)
    fpu(m, C_LT, 0, zero, cross)
    bc1(m, False, "long_right")
    m.i(0x0F, 0, T3, 0x0080)
    m.r(0x25, rs=V0, rt=T3, rd=V0)
    m.label("long_right")
    for reg, y in ((T5, y1), (T6, y2), (T7, y3)):
        fpu(m, MUL, 18, y, four)
        fpu(m, TRUNC, 18, 18)
        mfc1(m, reg, 18)
        m.i(0x0C, reg, reg, 0x3FFF)
    m.r(0x25, rs=V0, rt=T7, rd=V0)
    sw(m, V0, 0, S2)
    m.r(0, rt=T6, rd=T6, sh=16)
    m.r(0x25, rs=T6, rt=T5, rd=T6)
    sw(m, T6, 4, S2)
    # The edges.
    fpu(m, MUL, 18, part, slope_h)
    fpu(m, MUL, 19, part, slope_m)
    fpu(m, SUB, 18, x1, 18)
    fpu(m, SUB, 19, x1, 19)
    for value, off in ((x2, 8), (slope_l, 12), (18, 16), (slope_h, 20), (19, 24), (slope_m, 28)):
        fpu(m, MUL, 20, value, whole)
        fpu(m, TRUNC, 20, 20)
        m.i(0x39, S2, 20, off)  # swc1
    # Colours, texture and depth: value at the edge, and how it changes.
    for n in range(8):
        a1, a2, a3, d2, d3, across, down, along = range(18, 26)
        for reg, corner in ((a1, T0), (a2, T1), (a3, T2)):
            lwc1(m, reg, 8 + 4 * n, corner)
        fpu(m, SUB, d2, a2, a1)
        fpu(m, SUB, d3, a3, a1)
        fpu(m, MUL, across, d2, dyh)
        fpu(m, MUL, 26, d3, dym)
        fpu(m, SUB, across, across, 26)
        fpu(m, MUL, across, across, inverse)
        fpu(m, MUL, down, d3, dxm)
        fpu(m, MUL, 26, d2, dxh)
        fpu(m, SUB, down, down, 26)
        fpu(m, MUL, down, down, inverse)
        fpu(m, MUL, along, across, slope_h)
        fpu(m, ADD, along, along, down)
        fpu(m, MUL, 26, part, along)
        fpu(m, SUB, a1, a1, 26)
        values = ((a1, 0), (across, 8), (along, 32), (down, 40))
        if n == 7:
            for k, (value, _) in enumerate((values[0], values[1], values[2], values[3])):
                fpu(m, TRUNC, value, value)
                m.i(0x39, S2, value, 160 + 4 * k)
            continue
        at = 32 + 2 * n if n < 4 else 96 + 2 * (n - 4)
        for (value, off), reg in zip(values, (T3, T4, T5, T6)):
            fpu(m, TRUNC, value, value)
            mfc1(m, reg, value)
        for (value, off), reg in zip(values, (T3, T4, T5, T6)):
            m.i(0x29, S2, reg, at + off + 16)  # sh: the lower half
            m.r(2, rt=reg, rd=reg, sh=16)
            m.i(0x29, S2, reg, at + off)
    m.i(0x09, S2, S2, 176)
    m.label("next_triangle")
    m.i(0x09, S1, S1, -1)
    m.fixups.append((len(m.words), "b", "triangles"))
    m.i(0x07, S1, 0, 0)  # bgtz
    m.i(0x09, S0, S0, 8)
    m.jr(RA)


def program(scene, blobs):
    data = {name: ENTRY for name, _ in blobs}
    rng = random.Random(64)
    functions = object_functions(rng)
    _, first_object = objects(rng)

    def build(m):
        m.jump(2, "start")
        m.label("mode")
        m.emit(0)
        for name in ("fields", "sp_done", "dp_done"):
            m.label(name)
            m.emit(0)
        for name in ("saved0", "saved1", "saved2"):
            m.label(name)
            m.emit(0)
        label = lambda name: m.labels.get(name, ENTRY)

        # Interrupts: counts what happened, and ends the idle loop.
        m.label("handler")
        m.li(K0, label("saved0"))
        for n, reg in enumerate((T0, T1, T2)):
            sw(m, reg, 4 * n, K0)
        m.li(K1, MI)
        lw(m, T0, 0x08, K1)
        for bit, name, register, value in (
            (0x08, "fields", VI + 0x10, 0), (0x01, "sp_done", SP_REG + 0x10, 0x08),
            (0x20, "dp_done", MI, 0x0800), (0x04, None, AI + 0x0C, 0), (0x10, None, PI + 0x10, 2),
        ):
            m.i(0x0C, T0, T1, bit)
            m.branch(4, T1, ZERO, f"not{bit}")
            m.li(T1, register)
            m.li(T2, value)
            sw(m, T2, 0, T1)
            if name:
                m.li(T1, label(name))
                lw(m, T2, 0, T1)
                m.i(0x09, T2, T2, 1)
                sw(m, T2, 0, T1)
            m.label(f"not{bit}")
        # Behind the idle loop, if it was in there.
        mfc0(m, T0, 14)
        m.li(T1, label("idle_from"))
        m.r(0x2B, rs=T0, rt=T1, rd=T2)
        m.branch(5, T2, ZERO, "resume")
        m.li(T1, label("idle_to"))
        m.r(0x2B, rs=T0, rt=T1, rd=T2)
        m.branch(4, T2, ZERO, "resume")
        mtc0(m, T1, 14)
        m.label("resume")
        m.li(K0, label("saved0"))
        for n, reg in enumerate((T0, T1, T2)):
            lw(m, reg, 4 * n, K0)
        m.emit(0x42000018)  # eret

        triangle_setup(m)

        # wait: until the word at $a0 is at least $a1.
        m.label("wait")
        m.li(T1, 0x34000400)
        m.li(T2, 0x34000401)
        m.label("wait_again")
        mtc0(m, T1, 12)
        m.nop()
        m.nop()
        lw(m, T0, 0, A0)
        m.r(0x2A, rs=T0, rt=A1, rd=T3)  # slt
        m.branch(4, T3, ZERO, "waited")
        m.label("idle_from")
        mtc0(m, T2, 12)
        m.label("idle")
        m.branch(4, ZERO, ZERO, "idle")
        m.label("idle_to")
        m.jump(2, "wait_again")
        m.label("waited")
        mtc0(m, T2, 12)
        m.jr(RA)

        # copy: $a2 bytes from $a0 to $a1.
        m.label("copy")
        for n in range(2):
            lw(m, T0 + n, 4 * n, A0)
        for n in range(2):
            sw(m, T0 + n, 4 * n, A1)
        m.i(0x09, A0, A0, 8)
        m.i(0x09, A2, A2, -8)
        m.fixups.append((len(m.words), "b", "copy"))
        m.i(0x07, A2, 0, 0)
        m.i(0x09, A1, A1, 8)
        m.jr(RA)

        m.label("start")
        m.li(T0, 0x34000000)  # both coprocessors, 32 full registers in the FPU
        mtc0(m, T0, 12)
        mtc0(m, ZERO, 13)
        m.li(T0, 0x01000800)
        m.emit(0x11 << 26 | 6 << 21 | T0 << 16 | 31 << 11)  # ctc1
        for reg, value in ((28, 0.0), (29, 1.0), (30, 4.0), (31, 65536.0)):
            m.li(T0, struct.unpack(">I", struct.pack(">f", value))[0])
            mtc1(m, T0, reg)
        # The handler, by way of a jump.
        m.li(T0, 0xA0000180)
        put_words = [0x3C1A0000 | label("handler") >> 16, 0x375A0000 | label("handler") & 0xFFFF, 0x03400008, 0]
        for n, word in enumerate(put_words):
            m.li(T1, word)
            sw(m, T1, 4 * n, T0)
        m.li(A0, data["objects"])
        m.li(A1, 0x80000000 | OBJECTS)
        m.li(A2, 1024 * 64)
        m.jump(3, "copy")
        m.li(T2, VI)
        for off, value in [
            (0x04, FB[0]), (0x08, 320), (0x0C, 2), (0x14, 0x03E52239), (0x18, 0x20D),
            (0x1C, 0x0C15), (0x20, 0x0C150C15), (0x24, 0x006C02EC), (0x28, 0x002501FF),
            (0x2C, 0x000E0204), (0x30, 0x200), (0x34, 0x400), (0x00, 0x00013016),
        ]:
            put(m, T2, off, value)
        m.li(T2, AI)
        put(m, T2, 0x10, round(48681812 / 32000) - 1)
        put(m, T2, 0x14, 15)
        put(m, T2, 0x08, 1)
        m.li(T2, MI)
        put(m, T2, 0x0C, 0x0AAA & ~0x0008)  # all interrupts but the one of the SI
        # RSP: program and data.
        m.li(T2, SP_REG)
        put(m, T2, 0x00, 0x1000)
        put(m, T2, 0x04, data["rsp_code"] & 0x1FFFFFFF)
        put(m, T2, 0x08, 0xFFF)
        m.label("rsp_code_copied")
        lw(m, T0, 0x18, T2)
        m.r(0)
        m.branch(5, T0, ZERO, "rsp_code_copied")
        m.r(0)
        put(m, T2, 0x00, 0)
        put(m, T2, 0x04, data["rsp_data"] & 0x1FFFFFFF)
        put(m, T2, 0x08, 0xFFF)
        m.label("rsp_data_copied")
        lw(m, T0, 0x18, T2)
        m.r(0)
        m.branch(5, T0, ZERO, "rsp_data_copied")
        m.r(0)
        m.i(0x09, ZERO, S7, 0)  # number of the picture
        m.i(0x09, ZERO, S6, 0)  # field at which the next one may begin

        m.label("picture")
        # Starts the RSP.
        m.li(T0, 0xA4080000)
        sw(m, ZERO, 0, T0)
        m.li(T0, SP_REG)
        put_value = 0x0001 | 0x0004 | 0x0008 | 0x0100
        m.li(T1, put_value)
        sw(m, T1, 0x10, T0)
        # Objects.
        for turn in range(ROUNDS):
            m.li(S0, first_object)
            m.li(S1, data["functions"])
            m.li(S5, 0x80000000 | OBJECTS)
            m.label(f"objects{turn}")
            lw(m, T0, 4, S0)
            m.r(0x21, rs=T0, rt=S1, rd=T0)
            lw(m, T9, 0, T0)
            move(m, A0, S0)
            m.i(0x0C, T9, T1, 0xFFC0)
            m.r(0x21, rs=S5, rt=T1, rd=A1)
            m.r(0x09, rs=T9, rd=RA)  # jalr
            m.nop()
            lw(m, S0, 0, S0)
            m.branch(5, S0, ZERO, f"objects{turn}")
        # The list for the RDP.
        m.li(S2, 0x80000000 | LISTS)
        m.li(GP, 0x80000000 | ENDS)
        m.li(T1, LIST_SIZE)
        for n in range(FRAMES.bit_length() - 1):
            m.i(0x0C, S7, T0, 1 << n)
            m.branch(4, T0, ZERO, f"list{n}")
            m.nop()
            m.r(0x21, rs=S2, rt=T1, rd=S2)
            m.i(0x09, GP, GP, 256 << n)
            m.label(f"list{n}")
            m.r(0, rt=T1, rd=T1, sh=1)
        m.li(T1, DPC)
        put(m, T1, 0x0C, 0x5)
        m.li(T0, 0x1FFFFFFF)
        m.r(0x24, rs=S2, rt=T0, rd=T0)
        sw(m, T0, 0, T1)
        sw(m, T0, 4, T1)
        # Vertices of this picture.
        m.i(0x0C, S7, T0, FRAMES - 1)
        m.r(0, rt=T0, rd=T0, sh=2)
        m.li(T1, data["frames"])
        m.r(0x21, rs=T0, rt=T1, rd=T1)
        lw(m, S3, 0, T1)
        # Where to draw to.
        m.i(0x0C, S7, T0, 1)
        m.li(T1, FB[0])
        m.branch(4, T0, ZERO, "first_image")
        m.li(T1, FB[1])
        m.label("first_image")
        m.li(T0, 0x3F10013F)
        sw(m, T0, 0, S2)
        sw(m, T1, 4, S2)
        m.i(0x09, S2, S2, 8)
        m.li(S5, data["batches"])
        m.label("batch")
        # Batch: bytes of commands, triangles, first word, commands, indices.
        lw(m, A2, 0, S5)
        lw(m, S1, 4, S5)
        lw(m, S4, 8, S5)
        lw(m, S0, 16, S5)
        m.branch(4, A2, ZERO, "list_done")
        lw(m, A0, 12, S5)
        # All is worked out once for each picture of the scene. After that only every fourth
        # batch is: the RSP does this work in a game.
        m.i(0x0A, S7, T0, FRAMES)
        m.branch(5, T0, ZERO, "make_batch")
        m.i(0x0C, GP, T1, 0xC)
        m.branch(4, T1, ZERO, "make_batch")
        m.nop()
        lw(m, S2, 0, GP)
        m.branch(4, ZERO, ZERO, "no_triangles")
        m.nop()
        m.label("make_batch")
        move(m, A1, S2)
        m.r(0x21, rs=S2, rt=A2, rd=S2)
        m.jump(3, "copy")
        m.branch(4, S1, ZERO, "no_triangles")
        m.jump(3, "triangles")
        m.label("no_triangles")
        sw(m, S2, 0, GP)
        m.i(0x09, GP, GP, 4)
        # The RDP may go on up to here. Data is in the cache: written back first.
        m.li(T0, 0x1FFFFFFF)
        m.r(0x24, rs=S2, rt=T0, rd=T0)
        m.li(T1, DPC)
        m.li(T2, 0x80000000)
        m.i(0x09, T2, T3, 0x2000)
        m.label("write_back")
        m.i(0x2F, T2, 1, 0)  # cache: index write back, data
        m.i(0x09, T2, T2, 16)
        m.branch(5, T2, T3, "write_back")
        sw(m, T0, 4, T1)
        m.i(0x09, S5, S5, 20)
        m.jump(2, "batch")
        m.label("list_done")
        m.i(0x09, S7, S7, 1)
        # Until RSP and RDP are done.
        m.li(A0, label("sp_done"))
        move(m, A1, S7)
        m.jump(3, "wait")
        m.li(A0, label("dp_done"))
        m.jump(3, "wait")
        m.li(T0, label("mode"))
        lw(m, T0, 0, T0)
        m.branch(5, T0, ZERO, "no_wait")
        m.i(0x09, S6, S6, 2)
        m.li(A0, label("fields"))
        move(m, A1, S6)
        m.jump(3, "wait")
        lw(m, T0, 0, A0)
        m.r(0x2A, rs=S6, rt=T0, rd=T1)
        m.branch(4, T1, ZERO, "no_wait")
        move(m, S6, T0)
        m.label("no_wait")
        # Shows the picture and plays the sound.
        m.i(0x09, S7, T0, -1)
        m.i(0x0C, T0, T0, 1)
        m.li(T1, FB[0])
        m.branch(4, T0, ZERO, "show_first")
        m.li(T1, FB[1])
        m.label("show_first")
        m.li(T2, VI)
        sw(m, T1, 4, T2)
        m.li(T2, AI)
        lw(m, T0, 0x0C, T2)
        m.branch(1, T0, 0, "no_sound")
        m.li(T1, SOUND)
        sw(m, T1, 0, T2)
        m.li(T1, SAMPLES * 4)
        sw(m, T1, 4, T2)
        m.label("no_sound")
        # How many pictures there were, for the one who measures.
        m.li(T0, 0xA00F0000)
        sw(m, S7, 0, T0)
        m.jump(2, "picture")

    # Labels are known after the first pass, data addresses after the second.
    m = Mips(ENTRY)
    build(m)
    offset = len(m.words) * 4 + 15 & ~15
    for name, blob in blobs:
        data[name] = ENTRY + offset
        offset += len(blob) + 15 & ~15
    for _ in range(2):
        labels = m.labels
        m = Mips(ENTRY)
        m.labels = dict(labels)
        build(m)
    return m.code(), data


def build_rom():
    rng = random.Random(64)
    functions = object_functions(rng)
    object_data, _ = objects(rng)
    scene = build_scene(FB, DEPTH)
    code, rsp_data = rsp_program(scene, RSP_OUT, SOUND, SAMPLES)
    blobs = [
        ("rsp_code", code.ljust(4096, b"\0")),
        ("rsp_data", bytes(4096)),
        ("functions", bytes(4 * len(functions))),
        ("frames", bytes(4 * FRAMES)),
        ("batches", bytes(20 * (len(scene.batches) + 1))),
        ("objects", object_data),
        ("function_code", b"".join(functions)),
        ("textures", scene.textures),
        ("commands", b"".join(batch.commands for batch in scene.batches)),
        ("indices", b"".join(batch.indices for batch in scene.batches)),
        ("vertices", b"".join(scene.frames)),
        ("rsp_vertices", scene.rsp_vertices),
    ]
    code_bytes, data = program(scene, blobs)
    # Now that all addresses are known, the tables with addresses in them.
    at = data["function_code"]
    table = b""
    for function in functions:
        table += struct.pack(">I", at)
        at += len(function)
    frames = b"".join(
        struct.pack(">I", data["vertices"] + n * len(scene.frames[0])) for n in range(FRAMES)
    )
    batches, commands = b"", b""
    command_at, index_at = data["commands"], data["indices"]
    for batch in scene.batches:
        placed = scene.place(batch.commands, data["textures"] & 0x1FFFFFFF)
        batches += struct.pack(
            ">5I", len(placed), len(batch.indices) // 8, batch.first_word, command_at, index_at
        )
        command_at += len(placed)
        index_at += len(batch.indices)
        commands += placed
    batches += bytes(20)
    done = dict(blobs)
    done.update(
        functions=table, frames=frames, batches=batches, commands=commands,
        rsp_data=rsp_data(data["rsp_vertices"] & 0x1FFFFFFF).ljust(4096, b"\0"),
    )
    payload = bytearray(code_bytes)
    for name, _ in blobs:
        payload = payload.ljust(data[name] - ENTRY, b"\0") + done[name]
    assert len(payload) + 0x400 < 0xF0000, len(payload)
    payload = payload.ljust(len(payload) + 63 & ~63, b"\0")
    head = bytearray(base.header())
    head[0x20:0x34] = b"NOSTYRA LOAD TEST".ljust(20, b" ")
    rom = bytearray(head)
    rom += base.loader(len(payload)).ljust(base.PAYLOAD_ROM - 0x40, b"\0")
    rom += payload
    return bytes(rom.ljust(len(rom) + 0xFFFF & ~0xFFFF, b"\0"))


def main():
    out_dir = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else HERE.parent
    rom = build_rom()
    path = out_dir / "nostyra-test-n64-load.z64"
    path.write_bytes(rom)
    print(f"{path}  {len(rom)} bytes  sha1 {hashlib.sha1(rom).hexdigest()}")


if __name__ == "__main__":
    main()
