"""The program of the Nostyra PSP load test: hand-assembled Allegrex code.

Part of build-nostyra-test-psp-load.py (self-written, GPLv3, Python 3 std-only). The mix of
instructions is close to what a real 3D game was measured to have: a third of them reads or
writes memory, many are calls with stack frames, some are for the FPU, a few for the VFPU.
"""
from psp_test_allegrex import (A0, A1, A2, A3, RA, S0, S1, S2, S3, S4, S5, S6, S7, T0, T1, T2,
                               T3, T4, T5, T6, T7, V0, ZERO, Allegrex)

V1, T8, T9, SP = 3, 24, 25, 29
ROW = 128  # bytes of a level
THING = 32


class Assembler(Allegrex):
    """More instructions. Jumps whose name ends in `_` leave their delay slot to the caller."""

    def bne_(self, rs, rt, target):
        self.fixups.append((len(self.words), "b", target))
        self.i(0x05, rs, rt, 0)

    def beq_(self, rs, rt, target):
        self.fixups.append((len(self.words), "b", target))
        self.i(0x04, rs, rt, 0)

    def jal_(self, target):
        self.fixups.append((len(self.words), "j", target))
        self.emit(0x03 << 26)

    def jr_(self, rs=RA):
        self.r(0x08, rs=rs)

    def jalr_(self, rs):
        self.r(0x09, rs=rs, rd=RA)

    def addu(self, rd, rs, rt):
        self.r(0x21, rs=rs, rt=rt, rd=rd)

    def subu(self, rd, rs, rt):
        self.r(0x23, rs=rs, rt=rt, rd=rd)

    def xor(self, rd, rs, rt):
        self.r(0x26, rs=rs, rt=rt, rd=rd)

    def slt(self, rd, rs, rt):
        self.r(0x2A, rs=rs, rt=rt, rd=rd)

    def srl(self, rd, rt, sh):
        self.r(0x02, rt=rt, rd=rd, sh=sh)

    def sra(self, rd, rt, sh):
        self.r(0x03, rt=rt, rd=rd, sh=sh)

    def mul(self, rd, rs, rt):  # mult ; mflo
        self.r(0x18, rs=rs, rt=rt)
        self.r(0x12, rd=rd)

    def lui(self, rt, value):
        self.i(0x0F, 0, rt, value)

    def lh(self, rt, off, base):
        self.i(0x21, base, rt, off)

    def lb(self, rt, off, base):
        self.i(0x20, base, rt, off)

    def sh(self, rt, off, base):
        self.i(0x29, base, rt, off)

    def sb(self, rt, off, base):
        self.i(0x28, base, rt, off)

    def lwc1(self, ft, off, base):
        self.i(0x31, base, ft, off)

    def swc1(self, ft, off, base):
        self.i(0x39, base, ft, off)

    def fpu(self, funct, fd, fs, ft=0, fmt=16):
        self.emit(0x11 << 26 | fmt << 21 | ft << 16 | fs << 11 | fd << 6 | funct)

    def add_s(self, fd, fs, ft):
        self.fpu(0, fd, fs, ft)

    def mul_s(self, fd, fs, ft):
        self.fpu(2, fd, fs, ft)

    def neg_s(self, fd, fs):
        self.fpu(7, fd, fs)

    def abs_s(self, fd, fs):
        self.fpu(5, fd, fs)

    def lt_s(self, fs, ft):
        self.fpu(0x3C, 0, fs, ft)

    def bc1f_(self, target):
        self.fixups.append((len(self.words), "b", target))
        self.emit(0x11 << 26 | 8 << 21)

    # The vector unit. Registers: matrix << 2 | column, | row << 5 for one number or | 0x20 for
    # rows instead of columns.
    def lvq(self, vt, off, base):
        self.emit(0x36 << 26 | base << 21 | (vt & 31) << 16 | off & 0xFFFC | vt >> 5 & 1)

    def svq(self, vt, off, base):
        self.emit(0x3E << 26 | base << 21 | (vt & 31) << 16 | off & 0xFFFC | vt >> 5 & 1)

    def lvs(self, vt, off, base):
        self.emit(0x32 << 26 | base << 21 | (vt & 31) << 16 | off & 0xFFFC | vt >> 5 & 3)

    def svs(self, vt, off, base):
        self.emit(0x3A << 26 | base << 21 | (vt & 31) << 16 | off & 0xFFFC | vt >> 5 & 3)

    def mtv(self, rt, vd):
        self.emit(0x48E00000 | rt << 16 | vd)

    def mfv(self, rt, vs):
        self.emit(0x48600000 | rt << 16 | vs)

    def vector(self, op, size, vd, vs, vt=0):
        self.emit(op | vt << 16 | (size - 1 >> 1) << 15 | vs << 8 | (size - 1 & 1) << 7 | vd)

    def vadd(self, size, vd, vs, vt):
        self.vector(0x60000000, size, vd, vs, vt)

    def vmul(self, size, vd, vs, vt):
        self.vector(0x64000000, size, vd, vs, vt)

    def vdot(self, size, vd, vs, vt):
        self.vector(0x64800000, size, vd, vs, vt)

    def vscl(self, size, vd, vs, vt):
        self.vector(0x65000000, size, vd, vs, vt)

    def vmov(self, size, vd, vs):
        self.vector(0xD0000000, size, vd, vs)

    def vidt(self, size, vd):
        self.vector(0xD0030000, size, vd, 0)

    def vsin(self, vd, vs):
        self.vector(0xD0120000, 1, vd, vs)

    def vcos(self, vd, vs):
        self.vector(0xD0130000, 1, vd, vs)

    def vrot(self, size, vd, vs, how):
        self.vector(0xF3A00000, size, vd, vs, how)

    def vmmul(self, vd, left, right):
        self.vector(0xF0000000, 4, vd, left | 0x20, right)

    def vtfm(self, vd, matrix, vector):
        self.vector(0xF1800000, 4, vd, matrix | 0x20, vector)

    def vf2iz(self, vd, vs, scale):
        self.vector(0xD2200000 | scale << 16, 1, vd, vs)

    # Functions.
    def enter(self, *saved):
        self.addiu(SP, SP, -48)
        self.sw(RA, 44, SP)
        for i, register in enumerate(saved):
            self.sw(register, 40 - 4 * i, SP)

    def leave(self, *saved):
        for i, register in enumerate(saved):
            self.lw(register, 40 - 4 * i, SP)
        self.lw(RA, 44, SP)
        self.jr_()
        self.addiu(SP, SP, 48)


def main(m, at):
    """s0: picture, s1: level, s2: its row, s3: the end of the list."""
    m.label("start")
    m.move(S0, ZERO)
    m.addiu(S1, ZERO, -1)
    m.label("picture")
    m.srl(T0, S0, 8)
    m.andi(T0, T0, 3)
    m.sll(T1, T0, 7)
    m.li(S2, at["levels"])
    m.addu(S2, S2, T1)
    m.beq(T0, S1, "same_level")
    m.move(S1, T0)
    m.lw(A0, 0, S2)
    m.move(A1, A0)
    m.srl(A2, A0, 1)
    m.jal("SetClockFrequency")
    m.label("same_level")
    m.lw(A0, 4, S2)
    m.jal("think")
    m.li(T0, at["think_result"])
    m.sw(V0, 0, T0)
    m.move(A0, S2)
    m.jal_("cloth")
    m.move(A1, S0)
    m.move(A0, S2)
    m.jal_("build")
    m.move(A1, S0)
    m.move(S3, V0)  # where the new list begins
    m.jal("DcacheWritebackAll")
    m.move(A0, ZERO)
    m.jal("DrawSync")  # the picture before is finished
    m.addiu(T0, S0, 1)
    m.andi(T0, T0, 1)
    m.li(T1, 0x88000)
    m.mul(T0, T0, T1)
    m.lui(A0, 0x0400)
    m.addu(A0, A0, T0)
    m.addiu(A1, ZERO, 512)
    m.addiu(A2, ZERO, 3)
    m.jal_("SetFrameBuf")
    m.addiu(A3, ZERO, 1)
    m.jal("WaitVblankStart")
    m.move(A0, S3)
    m.move(A1, ZERO)
    m.addiu(A2, ZERO, -1)
    m.jal_("ListEnQueue")
    m.move(A3, ZERO)
    m.addiu(S0, S0, 1)
    m.li(T0, at["frame_word"])
    m.sw(S0, 0, T0)
    m.j("picture")


def think(m, at):
    """Looks after a0 things in a list that jumps around in memory. Gives a number."""
    m.label("think")
    m.enter(S0, S1, S2)
    m.move(S1, A0)
    m.li(S0, at["things"])
    m.move(S2, ZERO)
    m.label("think_next")
    m.lw(T0, 24, S0)
    m.li(T1, at["kinds"])
    m.sll(T0, T0, 2)
    m.addu(T1, T1, T0)
    m.lw(T9, 0, T1)
    m.jalr_(T9)
    m.move(A0, S0)
    m.xor(S2, S2, V0)
    m.lw(S0, 28, S0)
    m.addiu(S1, S1, -1)
    m.bne_(S1, ZERO, "think_next")
    m.sll(T0, S2, 1)
    m.move(V0, S2)
    m.leave(S0, S1, S2)

    # Flies through a box and turns back at its sides.
    m.label("kind_flies")
    m.li(T0, at["numbers"])
    m.lwc1(8, 0, T0)  # time
    m.lwc1(9, 4, T0)  # half of the box
    m.move(V0, ZERO)
    for axis in range(3):
        m.lwc1(0, 4 * axis, A0)
        m.lwc1(1, 12 + 4 * axis, A0)
        m.mul_s(2, 1, 8)
        m.add_s(0, 0, 2)
        m.abs_s(3, 0)
        m.lt_s(9, 3)
        m.nop()
        m.bc1f_(f"inside_{axis}")
        m.swc1(0, 4 * axis, A0)
        m.neg_s(1, 1)
        m.mul_s(2, 1, 8)
        m.add_s(0, 0, 2)
        m.swc1(1, 12 + 4 * axis, A0)
        m.swc1(0, 4 * axis, A0)
        m.addiu(V0, V0, 1)
        m.label(f"inside_{axis}")
    m.jr_()
    m.nop()

    # Looks up bytes in a table, with a number that depends on the last one.
    m.label("kind_looks")
    m.lw(T0, 16, A0)
    m.li(T1, at["bytes"])
    m.addiu(T2, ZERO, 8)
    m.move(V0, ZERO)
    m.label("looks_next")
    m.andi(T3, T0, 0xFF)
    m.addu(T4, T1, T3)
    m.lbu(T5, 0, T4)
    m.srl(T6, T0, 3)
    m.sll(T7, T0, 5)
    m.xor(T0, T6, T7)
    m.addu(T0, T0, T5)
    m.slti(T8, T5, 64)
    m.beq_(T8, ZERO, "looks_large")
    m.addu(V0, V0, T5)
    m.addiu(V0, V0, 7)
    m.label("looks_large")
    m.addiu(T2, T2, -1)
    m.bne_(T2, ZERO, "looks_next")
    m.nop()
    m.jr_()
    m.sw(T0, 16, A0)

    # Copies something on the stack and sorts it there.
    m.label("kind_sorts")
    m.enter(S0, S1, S2, S3)
    m.move(S0, A0)
    m.lw(S1, 16, S0)
    m.li(A1, at["bytes"])
    m.andi(T0, S1, 0xF0)
    m.jal_("copy_shorts")
    m.addu(A1, A1, T0)
    m.addiu(T0, SP, 2)
    m.addiu(T1, SP, 16)
    m.label("sorts_next")
    m.lh(T2, 0, T0)
    m.move(T3, T0)
    m.label("sorts_back")
    m.lh(T4, -2, T3)
    m.slt(T5, T2, T4)
    m.beq_(T5, ZERO, "sorts_there")
    m.addiu(T3, T3, -2)
    m.sh(T4, 2, T3)
    m.bne_(T3, SP, "sorts_back")
    m.nop()
    m.addiu(T3, T3, -2)
    m.label("sorts_there")
    m.sh(T2, 2, T3)
    m.addiu(T0, T0, 2)
    m.bne_(T0, T1, "sorts_next")
    m.nop()
    m.lh(V0, 8, SP)
    m.addu(S1, S1, V0)
    m.addiu(S1, S1, 13)
    m.sw(S1, 16, S0)
    m.leave(S0, S1, S2, S3)
    m.label("copy_shorts")  # eight, from a1 to the caller's stack
    m.addiu(T2, SP, 0)
    m.addiu(T3, ZERO, 8)
    m.label("shorts_next")
    m.lbu(T4, 0, A1)
    m.addiu(A1, A1, 1)
    m.sh(T4, 0, T2)
    m.addiu(T3, T3, -1)
    m.bne_(T3, ZERO, "shorts_next")
    m.addiu(T2, T2, 2)
    m.jr_()
    m.nop()

    # Copies a block, by words and by bytes.
    m.label("kind_copies")
    m.lw(T0, 16, A0)
    m.li(T1, at["bytes"])
    m.li(T2, at["scratch"])
    m.andi(T3, T0, 0x3FC0)
    m.addu(T2, T2, T3)
    m.addiu(T4, ZERO, 4)
    m.label("copies_words")
    for i in range(4):
        m.lw(T5 + i if i < 3 else V1, 4 * i, T1)
    for i in range(4):
        m.sw(T5 + i if i < 3 else V1, 4 * i, T2)
    m.addiu(T1, T1, 16)
    m.addiu(T4, T4, -1)
    m.bne_(T4, ZERO, "copies_words")
    m.addiu(T2, T2, 16)
    m.addiu(T4, ZERO, 6)
    m.label("copies_bytes")
    m.lb(T5, 0, T1)
    m.addiu(T1, T1, 1)
    m.sb(T5, 0, T2)
    m.addiu(T4, T4, -1)
    m.bne_(T4, ZERO, "copies_bytes")
    m.addiu(T2, T2, 1)
    m.addiu(T0, T0, 64)
    m.sw(T0, 16, A0)
    m.jr_()
    m.move(V0, T5)


def cloth(m, at):
    """Waves a cloth: each corner through the vector unit. a0: level, a1: picture."""
    m.label("cloth")
    m.lw(T0, 8, A0)
    m.li(T1, at["corners"])
    m.andi(T2, A1, 1)
    m.sll(T2, T2, 16)
    m.li(T3, at["cloth_buffer"])
    m.addu(T3, T3, T2)
    m.li(T4, at["cloth_matrix"])
    for column in range(4):
        m.lvq(4 | column, 16 * column, T4)  # M100
    m.lvq(12, 64, T4)  # C300: speed, height, 1 / 64, 0
    m.lvq(13, 80, T4)  # C310: light

    m.emit(0x11 << 26 | 4 << 21 | A1 << 16)  # mtc1 a1, f0
    m.fpu(0x20, 0, 0, fmt=20)  # cvt.s.w
    m.emit(0x11 << 26 | T5 << 16)  # mfc1 t5, f0
    m.mtv(T5, 14)  # S320
    m.vmul(1, 14, 14, 12)  # angle of this picture
    m.lui(T8, 0xFF00)
    m.label("cloth_next")
    m.lvq(0, 0, T1)  # C000: x, y, phase, 1
    m.vadd(1, 1, 0x40, 14)  # S010: phase and time
    m.vsin(0x21, 1)  # S011
    m.vcos(0x41, 1)  # S012
    m.vmul(1, 0x40, 0x21, 0x2C)  # z
    m.vtfm(2, 4, 0)  # C020
    m.vmov(1, 0x61, 0x60)  # S013: 1
    m.vdot(3, 3, 1, 13)  # S030: light
    m.vf2iz(3, 3, 7)
    m.lw(T4, 16, T1)
    m.lw(T5, 20, T1)
    m.sw(T4, 0, T3)
    m.sw(T5, 4, T3)
    m.mfv(T6, 3)
    m.sra(T7, T6, 31)
    m.xor(T6, T6, T7)
    m.andi(T6, T6, 0x7F)
    m.addiu(T6, T6, 0x70)
    m.sll(T7, T6, 8)
    m.or_(T7, T7, T6)
    m.sll(T6, T6, 16)
    m.or_(T7, T7, T6)
    m.or_(T7, T7, T8)
    m.sw(T7, 8, T3)
    m.svs(2, 12, T3)
    m.svs(0x22, 16, T3)
    m.svs(0x42, 20, T3)
    m.addiu(T1, T1, 32)
    m.addiu(T0, T0, -1)
    m.bne_(T0, ZERO, "cloth_next")
    m.addiu(T3, T3, 24)
    m.jr_()
    m.nop()


def call_list(m, address_register):
    """Lets the list call another one. It is known to be in the first 16 MB of memory."""
    m.sll(T7, address_register, 8)
    m.srl(T7, T7, 8)
    m.lui(T8, 0x0A00)
    m.or_(T7, T7, T8)
    m.sw(T7, 0, S1)
    m.addiu(S1, S1, 4)


def build(m, at):
    """Makes the list of a picture. a0: level, a1: picture. Gives its address."""
    m.label("build")
    m.enter(S0, S1, S2, S3, S4, S5, S6, S7)
    m.move(S0, A0)
    m.move(S7, A1)
    m.li(S1, at["lists"])
    m.andi(T0, S7, 1)
    m.sll(T1, T0, 16)
    m.addu(S1, S1, T1)
    m.sw(S1, 0, SP)
    m.li(T2, 0x88000)
    m.mul(T3, T0, T2)
    m.lui(T4, 0x9C00)
    m.or_(T3, T3, T4)
    m.sw(T3, 0, S1)  # picture
    m.li(T4, 0x9D040200)
    m.sw(T4, 4, S1)  # 512 dots, in video memory
    m.li(T4, 0x10080000)
    m.sw(T4, 8, S1)
    m.addiu(S1, S1, 12)
    m.li(T0, at["setup"])
    call_list(m, T0)
    # The eye turns a little.
    m.li(S5, at["eye"])
    m.jal_("turn")
    m.move(A0, S5)
    m.lui(A2, 0x3C00)
    m.jal_("put_matrix")
    m.lui(A3, 0x3D00)
    # Things that only have a list: s2 of them.
    m.lw(S2, 12, S0)
    m.li(S3, at["scenery"])
    m.label("scenery_next")
    m.lw(T0, 0, S3)
    call_list(m, T0)
    m.addiu(S2, S2, -1)
    m.bne_(S2, ZERO, "scenery_next")
    m.addiu(S3, S3, 4)
    # Rings.
    m.lw(S2, 16, S0)
    m.li(S3, at["rings"])
    m.label("rings_next")
    m.jal_("turn")
    m.move(A0, S3)
    m.lui(A2, 0x3A00)
    m.jal_("put_matrix")
    m.lui(A3, 0x3B00)
    m.lw(T0, 36, S3)
    call_list(m, T0)
    m.lw(T0, 40, S3)
    call_list(m, T0)
    m.addiu(S2, S2, -1)
    m.bne_(S2, ZERO, "rings_next")
    m.addiu(S3, S3, 48)
    # Worms with eight bones.
    m.lw(S2, 20, S0)
    m.li(S3, at["worms"])
    m.label("worms_next")
    m.move(S4, ZERO)
    m.label("bones_next")
    m.move(A0, S3)
    m.jal_("bend")
    m.move(A1, S4)
    m.sll(T0, S4, 3)
    m.sll(T1, S4, 2)
    m.addu(T0, T0, T1)
    m.lui(A2, 0x2A00)
    m.addu(A2, A2, T0)
    m.jal_("put_matrix")
    m.lui(A3, 0x2B00)
    m.addiu(S4, S4, 1)
    m.slti(T0, S4, 8)
    m.bne_(T0, ZERO, "bones_next")
    m.nop()
    m.jal_("turn")
    m.move(A0, S3)
    m.lui(A2, 0x3A00)
    m.jal_("put_matrix")
    m.lui(A3, 0x3B00)
    m.lw(T0, 36, S3)
    call_list(m, T0)
    m.lw(T0, 40, S3)
    call_list(m, T0)
    m.addiu(S2, S2, -1)
    m.bne_(S2, ZERO, "worms_next")
    m.addiu(S3, S3, 48)
    # The cloth, from this picture's buffer.
    m.li(T0, at["cloth_look"])
    call_list(m, T0)
    m.li(T0, at["cloth_buffer"])
    m.andi(T1, S7, 1)
    m.sll(T1, T1, 16)
    m.addu(T0, T0, T1)
    m.lui(T2, 0x0800)
    m.xor(T0, T0, T2)
    m.lui(T1, 0x0100)
    m.or_(T0, T0, T1)
    m.sw(T0, 0, S1)
    m.addiu(S1, S1, 4)
    m.lw(T3, 24, S0)  # strips
    m.li(T4, 0x04040000 | 2 * 32)
    m.label("strips_next")
    m.sw(T4, 0, S1)
    m.addiu(T3, T3, -1)
    m.bne_(T3, ZERO, "strips_next")
    m.addiu(S1, S1, 4)
    # Smoke.
    m.li(T0, at["smoke_look"])
    call_list(m, T0)
    m.li(S5, at["smoke_buffer"])
    m.andi(T1, S7, 1)
    m.sll(T1, T1, 14)
    m.addu(S5, S5, T1)
    m.lui(T2, 0x0800)
    m.xor(T0, S5, T2)
    m.lui(T1, 0x0100)
    m.or_(T0, T0, T1)
    m.sw(T0, 0, S1)
    m.lw(S2, 28, S0)
    m.sll(T1, S2, 1)
    m.lui(T0, 0x0406)
    m.or_(T0, T0, T1)
    m.sw(T0, 4, S1)
    m.addiu(S1, S1, 8)
    m.lw(S3, 32, S0)
    m.label("smoke_next")
    m.lw(T0, 0, S3)  # place
    m.lw(T1, 4, S3)  # speed
    m.mul(T1, T1, S7)
    m.addu(T0, T0, T1)
    m.srl(T0, T0, 6)
    m.andi(T0, T0, 0x3FF)
    m.addiu(T0, T0, -260)
    m.lh(T2, 8, S3)  # height
    m.lh(T3, 10, S3)  # size
    m.lw(T4, 12, S3)  # colour
    m.sw(ZERO, 0, S5)
    m.sw(T4, 4, S5)
    m.sh(T0, 8, S5)
    m.sh(T2, 10, S5)
    m.sh(ZERO, 12, S5)
    m.addiu(T5, ZERO, 128)
    m.sh(T5, 16, S5)
    m.sh(T5, 18, S5)
    m.sw(T4, 20, S5)
    m.addu(T0, T0, T3)
    m.addu(T2, T2, T3)
    m.sh(T0, 24, S5)
    m.sh(T2, 26, S5)
    m.sh(ZERO, 28, S5)
    m.addiu(S2, S2, -1)
    m.addiu(S3, S3, 16)
    m.bne_(S2, ZERO, "smoke_next")
    m.addiu(S5, S5, 32)
    m.lui(T0, 0x0F00)
    m.sw(T0, 0, S1)
    m.lui(T0, 0x0C00)
    m.sw(T0, 4, S1)
    m.lw(V0, 0, SP)
    m.leave(S0, S1, S2, S3, S4, S5, S6, S7)

    # A matrix from two angles, a size and a place. a0: angles, speeds, size, 0, place.
    # Gives its address in a1.
    m.label("turn")
    m.lvq(12, 0, A0)  # C300: two angles, two speeds
    m.emit(0x11 << 26 | 4 << 21 | S7 << 16)  # mtc1 s7, f0
    m.fpu(0x20, 0, 0, fmt=20)
    m.emit(0x11 << 26 | T0 << 16)  # mfc1 t0, f0
    m.mtv(T0, 14)
    m.vscl(2, 13, 0x4C, 14)  # C310: speeds * time
    m.vadd(2, 12, 12, 13)
    m.lvs(15, 32, A0)  # S330: size
    m.vrot(4, 0, 12, 24)  # C000: cosine, 0, -sine, 0
    m.vidt(4, 1)
    m.vrot(4, 2, 12, 2)  # C020: sine, 0, cosine, 0
    m.lvq(3, 16, A0)  # C030: the place
    m.vidt(4, 4)
    m.vrot(4, 5, 0x2C, 9)  # C110: 0, cosine, sine, 0
    m.vrot(4, 6, 0x2C, 22)  # C120: 0, -sine, cosine, 0
    m.vidt(4, 7)
    m.vmmul(8, 0, 4)  # M200 = M000 * M100
    m.vscl(4, 8, 8, 15)
    m.vscl(4, 9, 9, 15)
    m.vscl(4, 10, 10, 15)
    m.label("store_matrix")
    m.li(A1, at["matrix"])
    m.svq(8, 0, A1)
    m.svq(9, 16, A1)
    m.svq(10, 32, A1)
    m.jr_()
    m.svq(11, 48, A1)

    # The matrix of bone a1 of the worm a0: it sways from side to side.
    m.label("bend")
    m.sll(T0, A1, 6)
    m.sll(T1, S7, 2)
    m.addu(T0, T0, T1)
    m.andi(T0, T0, 0x3FF)
    m.li(T1, at["numbers"])
    m.emit(0x11 << 26 | 4 << 21 | T0 << 16)  # mtc1 t0, f0
    m.fpu(0x20, 0, 0, fmt=20)
    m.lwc1(1, 8, T1)
    m.mul_s(0, 0, 1)
    m.emit(0x11 << 26 | T0 << 16)
    m.mtv(T0, 12)  # S300: angle
    m.vsin(13, 12)  # S310
    m.lvs(14, 12, T1)  # S320: how far it bends
    m.vmul(1, 13, 13, 14)
    m.vrot(4, 8, 13, 4)  # C200: cosine, sine, 0, 0
    m.vrot(4, 9, 13, 17)  # C210: -sine, cosine, 0, 0
    m.vidt(4, 10)
    m.vidt(4, 11)
    m.vmul(1, 11, 13, 14)  # S230: and to the side
    m.j("store_matrix")

    # Writes a matrix a1 of 4 x 3 numbers into the list, with the commands a2 and a3.
    m.label("put_matrix")
    m.sw(A2, 0, S1)
    m.addiu(S1, S1, 4)
    m.addiu(T0, ZERO, 4)
    m.label("columns_next")
    m.lw(T1, 0, A1)
    m.lw(T2, 4, A1)
    m.lw(T3, 8, A1)
    m.srl(T1, T1, 8)
    m.or_(T1, T1, A3)
    m.srl(T2, T2, 8)
    m.or_(T2, T2, A3)
    m.srl(T3, T3, 8)
    m.or_(T3, T3, A3)
    m.sw(T1, 0, S1)
    m.sw(T2, 4, S1)
    m.sw(T3, 8, S1)
    m.addiu(S1, S1, 12)
    m.addiu(T0, T0, -1)
    m.bne_(T0, ZERO, "columns_next")
    m.addiu(A1, A1, 16)
    m.jr_()
    m.nop()


def program(base, stubs, at):
    """The code, and the places of its functions."""
    m = Assembler(base)
    m.labels.update(stubs)
    for part in (main, think, cloth, build):
        part(m, at)
    return m.code(), m.labels
