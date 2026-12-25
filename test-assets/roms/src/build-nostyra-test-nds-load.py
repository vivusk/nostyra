#!/usr/bin/env python3
"""Builds nostyra-test-load.nds: a self-written, GPLv3 Nintendo DS program that works as hard
as a big game. For measuring emulators and comparing their pictures; see nds-load/arm9.c.
With --effects it builds nostyra-test-effects.nds, which also has sound and uses the rest of
the 3D hardware.

Needs clang with the ARM target and ld.lld (Apple's clang and the one of a Rust toolchain
do). Another compiler makes another ROM, so the one in the repository stays the reference.

Usage: python build-nostyra-test-nds-load.py [--effects] [out-file]
Environment: CLANG and LLD name other programs.
"""
import hashlib
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
SOURCE = HERE / "nds-load"
NAMES = {False: "nostyra-test-load.nds", True: "nostyra-test-effects.nds"}
COMMON = ["-O2", "-ffreestanding", "-fno-builtin", "-nostdlib", "-mfloat-abi=soft",
          "-fno-unwind-tables", "-mlong-calls", "-Wall", "-Wextra", "-Wno-parentheses",
          "-Wno-bitwise-op-parentheses", "-Wno-shift-op-parentheses", "-c"]
# Program: start-up code, sources, compiler flags, address, address of its fast memory.
PROGRAMS = {
    "arm9": ("start9.s", ["arm9.c", "work.c"],
             ["-target", "armv5te-none-eabi", "-mcpu=arm946e-s", "-mthumb"],
             0x02000000, 0x01FF8000),
    "arm7": ("start7.s", ["arm7.c"],
             ["-target", "armv4t-none-eabi", "-mcpu=arm7tdmi", "-mthumb"],
             0x037F8000, 0x037FF000),
}


def find_linker():
    if "LLD" in os.environ:
        return os.environ["LLD"]
    if shutil.which("ld.lld"):
        return "ld.lld"
    sysroot = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True,
                             check=True).stdout.strip()
    found = sorted(pathlib.Path(sysroot).glob("lib/rustlib/*/bin/gcc-ld/ld.lld*"))
    if not found:
        sys.exit("ld.lld not found: set LLD")
    return str(found[0])


def flatten(elf):
    """The loaded part of an ELF file, and its entry."""
    entry, table = struct.unpack_from("<II", elf, 0x18)
    size, count = struct.unpack_from("<HH", elf, 0x2A)
    parts = []
    for i in range(count):
        kind, offset, _, place, in_file = struct.unpack_from("<IIIII", elf, table + i * size)
        if kind == 1 and in_file:
            parts.append((place, elf[offset:offset + in_file]))
    first = min(place for place, _ in parts)
    image = bytearray(max(place + len(data) for place, data in parts) - first)
    for place, data in parts:
        image[place - first:place - first + len(data)] = data
    return entry, first, bytes(image)


def build(name, work, defines=(), folder=SOURCE):
    """One of the two programs from the C files of a folder; the rest is always the same."""
    start, sources, target, address, fast = PROGRAMS[name]
    sources = [source for source in sources if (folder / source).exists()]
    clang = os.environ.get("CLANG", "clang")
    objects = []
    for source in [start, *sources]:
        out = work / f"{name}-{source}.o"
        is_start = source == start
        flags = [*target, "-c"] if is_start else [*target, *COMMON, *defines]
        place = (SOURCE if is_start else folder) / source
        subprocess.run([clang, *flags, str(place), "-o", str(out)], check=True)
        objects.append(str(out))
    out = work / f"{name}.elf"
    subprocess.run([find_linker(), "--nmagic", "-T", str(SOURCE / "nds.ld"), f"--defsym=ORIGIN_ADDRESS={address:#x}",
                    f"--defsym=FAST_ADDRESS={fast:#x}", *objects, "-o", str(out)], check=True)
    program = flatten(out.read_bytes())
    assert program[1] == address, "the linker added something in front"
    return program


def crc16(data):
    crc = 0xFFFF
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ 0xA001 if crc & 1 else crc >> 1
    return crc


def pack(programs, title, code, first=0x200, logo=crc16(bytes(0x9C))):
    """A ROM file. Its programs begin at `first`; `logo` is the checksum of the empty logo."""
    rom = bytearray(0x200)
    rom[0:12] = title
    rom[0x0C:0x10] = code
    rom[0x10:0x12] = b"00"
    rom += bytes(first - len(rom))
    for at, (entry, address, image) in zip((0x20, 0x30), programs):
        struct.pack_into("<IIII", rom, at, len(rom), entry, address, len(image))
        rom += image + bytes(-len(image) % 0x200)
    struct.pack_into("<II", rom, 0x80, len(rom), 0x200)
    struct.pack_into("<H", rom, 0x15C, logo)
    struct.pack_into("<H", rom, 0x15E, crc16(rom[0:0x15E]))
    return rom


def write(out, rom):
    out.write_bytes(rom)
    print(f"wrote {out} ({len(rom)} bytes, sha1 {hashlib.sha1(rom).hexdigest()})")


def main():
    names = [name for name in sys.argv[1:] if name != "--effects"]
    has_effects = len(names) < len(sys.argv) - 1
    out = pathlib.Path(names[0]) if names else HERE.parent / NAMES[has_effects]
    defines = ["-DEFFECTS"] if has_effects else []
    with tempfile.TemporaryDirectory() as work:
        programs = [build(name, pathlib.Path(work), defines) for name in ("arm9", "arm7")]
    title, code = (b"NOSTYRA MORE", b"ZNSM") if has_effects else (b"NOSTYRA LOAD", b"ZNSL")
    write(out, pack(programs, title, code))


if __name__ == "__main__":
    main()
