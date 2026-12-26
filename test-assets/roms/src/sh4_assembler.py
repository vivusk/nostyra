"""A small SH-4 assembler for programs in text form (self-written, GPLv3, Python 3 only).

Used by build-nostyra-test-dreamcast-load.py. Knows the instructions that program needs.
`mov.l =value,rN` takes a constant from the next `.pool`, which has to lie behind a jump.
"""
import re
import struct

_R = r"r(\d+)"
_FR = r"fr(\d+)"
_FV = r"fv(\d+)"
_REGISTERS = {"sr": 0, "gbr": 1, "vbr": 2, "ssr": 3, "spc": 4}


def _two(base):  # op Rm,Rn
    return lambda m, n: base | int(n) << 8 | int(m) << 4


def _one(base):  # op Rn
    return lambda n: base | int(n) << 8


def _displaced(base, scale, is_store):
    def build(*parts):
        if is_store:
            m, disp, n = parts
        else:
            disp, m, n = parts
        disp = int(disp, 0)
        assert disp % scale == 0 and disp // scale < 16
        return base | int(n) << 8 | int(m) << 4 | disp // scale
    return build


def _vectors(m, n):
    assert int(m) % 4 == 0 and int(n) % 4 == 0
    return 0xF0ED | int(n) // 4 << 10 | int(m) // 4 << 8


_TABLE = [(re.compile(pattern + "$"), build) for pattern, build in [
    *[(rf"{name} {_R},{_R}", _two(base)) for name, base in {
        "mov": 0x6003, "add": 0x300C, "sub": 0x3008, "and": 0x2009, "or": 0x200B, "xor": 0x200A,
        "tst": 0x2008, "cmp/eq": 0x3000, "cmp/ge": 0x3003, "cmp/gt": 0x3007, "cmp/hs": 0x3002,
        "cmp/hi": 0x3006, "extu.b": 0x600C, "extu.w": 0x600D, "exts.b": 0x600E, "exts.w": 0x600F,
        "mul.l": 0x0007, "shld": 0x400D, "shad": 0x400C, "swap.w": 0x6009, "xtrct": 0x200D,
    }.items()],
    *[(rf"{name} {_R}", _one(base)) for name, base in {
        "dt": 0x4010, "shll": 0x4000, "shlr": 0x4001, "shll2": 0x4008, "shlr2": 0x4009,
        "shll8": 0x4018, "shlr8": 0x4019, "shll16": 0x4028, "shlr16": 0x4029, "movt": 0x0029,
        "cmp/pl": 0x4015, "cmp/pz": 0x4011, "rotr": 0x4005,
    }.items()],
    *[(rf"{name} @{_R}", _one(base)) for name, base in {
        "jsr": 0x400B, "jmp": 0x402B, "pref": 0x0083,
    }.items()],
    *[(name, lambda base=base: base) for name, base in {
        "nop": 0x0009, "rts": 0x000B, "rte": 0x002B, "sleep": 0x001B, "frchg": 0xFBFD,
    }.items()],
    *[(rf"mov.{size} @{_R},{_R}", _two(0x6000 | i)) for i, size in enumerate("bwl")],
    *[(rf"mov.{size} @{_R}\+,{_R}", _two(0x6004 | i)) for i, size in enumerate("bwl")],
    *[(rf"mov.{size} {_R},@{_R}", _two(0x2000 | i)) for i, size in enumerate("bwl")],
    *[(rf"mov.{size} {_R},@-{_R}", _two(0x2004 | i)) for i, size in enumerate("bwl")],
    *[(rf"mov.{size} @\(r0,{_R}\),{_R}", _two(0x000C | i)) for i, size in enumerate("bwl")],
    *[(rf"mov.{size} {_R},@\(r0,{_R}\)", _two(0x0004 | i)) for i, size in enumerate("bwl")],
    (rf"mov.l @\((\w+),{_R}\),{_R}", _displaced(0x5000, 4, False)),
    (rf"mov.l {_R},@\((\w+),{_R}\)", _displaced(0x1000, 4, True)),
    (rf"mov #(-?\w+),{_R}", lambda i, n: 0xE000 | int(n) << 8 | int(i, 0) & 0xFF),
    (rf"add #(-?\w+),{_R}", lambda i, n: 0x7000 | int(n) << 8 | int(i, 0) & 0xFF),
    *[(rf"{name} #(\w+),r0", lambda i, base=base: base | int(i, 0) & 0xFF) for name, base in {
        "and": 0xC900, "or": 0xCB00, "xor": 0xCA00, "tst": 0xC800, "cmp/eq": 0x8800,
    }.items()],
    (rf"ldc {_R},(sr|gbr|vbr|ssr|spc)", lambda n, c: 0x400E | int(n) << 8 | _REGISTERS[c] << 4),
    (rf"stc (sr|gbr|vbr|ssr|spc),{_R}", lambda c, n: 0x0002 | int(n) << 8 | _REGISTERS[c] << 4),
    (rf"sts.l pr,@-{_R}", _one(0x4022)),
    (rf"lds.l @{_R}\+,pr", _one(0x4026)),
    (rf"sts macl,{_R}", _one(0x001A)),
    (rf"lds {_R},fpul", _one(0x405A)),
    (rf"sts fpul,{_R}", _one(0x005A)),
    (rf"lds {_R},fpscr", _one(0x406A)),
    # Floating point.
    *[(rf"{name} {_FR},{_FR}", _two(base)) for name, base in {
        "fadd": 0xF000, "fsub": 0xF001, "fmul": 0xF002, "fdiv": 0xF003, "fcmp/gt": 0xF005,
        "fmov": 0xF00C,
    }.items()],
    (rf"fmac fr0,{_FR},{_FR}", _two(0xF00E)),
    (rf"fmov.s @{_R},{_FR}", _two(0xF008)),
    (rf"fmov.s @{_R}\+,{_FR}", _two(0xF009)),
    (rf"fmov.s {_FR},@{_R}", _two(0xF00A)),
    (rf"fmov.s {_FR},@-{_R}", _two(0xF00B)),
    *[(rf"{name} {_FR}", _one(base)) for name, base in {
        "fneg": 0xF04D, "fldi0": 0xF08D, "fldi1": 0xF09D, "fsqrt": 0xF06D, "fsrra": 0xF07D,
    }.items()],
    (rf"float fpul,{_FR}", _one(0xF02D)),
    (rf"ftrc {_FR},fpul", _one(0xF03D)),
    (rf"fsca fpul,dr(\d+)", _one(0xF0FD)),
    (rf"ftrv xmtrx,{_FV}", lambda n: 0xF1FD | int(n) // 4 << 10),
    (rf"fipr {_FV},{_FV}", _vectors),
]]

_BRANCHES = {"bt": 0x8900, "bf": 0x8B00, "bt/s": 0x8D00, "bf/s": 0x8F00, "bra": 0xA000, "bsr": 0xB000}


def assemble(text, base, symbols=None):
    """Machine code for `text` at address `base`, and all labels. `symbols` are known names."""
    symbols = dict(symbols or {})
    code, labels, fixups, waiting = bytearray(), {}, [], []

    def flush():
        if len(code) % 4:
            code.extend(struct.pack("<H", 9))
        places = {}
        for at, value, line in waiting:
            if value not in places:
                places[value] = len(code)
                fixups.append(("word", len(code), value, line))
                code.extend(bytes(4))
            distance = places[value] - ((at & ~3) + 4)
            assert 0 <= distance <= 1020, f"constant too far away: {line}"
            struct.pack_into("<H", code, at, struct.unpack_from("<H", code, at)[0] | distance // 4)
        waiting.clear()

    for raw in text.splitlines():
        line = re.sub(r"\s+", " ", raw.split(";")[0]).strip().replace(", ", ",")
        if not line:
            continue
        if line.endswith(":"):
            assert line[:-1] not in labels, f"twice: {line}"
            labels[line[:-1]] = len(code)
            continue
        name, _, rest = line.partition(" ")
        at = len(code)
        if name == ".pool":
            flush()
        elif name == ".align":
            while len(code) % int(rest):
                code.extend(struct.pack("<H", 9))
        elif name in _BRANCHES:
            fixups.append((name, at, rest, line))
            code.extend(struct.pack("<H", _BRANCHES[name]))
        elif match := re.fullmatch(r"mov\.l =(.+),r(\d+)", line):
            waiting.append((at, match[1], line))
            code.extend(struct.pack("<H", 0xD000 | int(match[2]) << 8))
        else:
            for pattern, build in _TABLE:
                if match := pattern.match(line):
                    code.extend(struct.pack("<H", build(*match.groups())))
                    break
            else:
                raise ValueError(f"not known: {line}")
    flush()
    names = {**symbols, **{label: base + at for label, at in labels.items()}}
    for kind, at, value, line in fixups:
        if kind == "word":
            struct.pack_into("<I", code, at, eval(value, {}, names) & 0xFFFFFFFF)
            continue
        distance = (labels[value] - at - 4) // 2
        reach, mask = (2048, 0xFFF) if kind in ("bra", "bsr") else (128, 0xFF)
        assert -reach <= distance < reach, f"too far: {line}"
        struct.pack_into("<H", code, at, _BRANCHES[kind] | distance & mask)
    return bytes(code), names
