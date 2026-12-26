#!/usr/bin/env python3
"""Builds nostyra-test-chips.nds: a self-written, GPLv3 Nintendo DS program that saves a game
on every kind of chip; see nds-chips/arm7.c. The one in the repository has a chip of 8 KiB;
the tests change the description of the chip in it.

With --kind it builds the ROM for one of the others, for example to try them elsewhere.
Needs the same programs as build-nostyra-test-nds-load.py.

Usage: python build-nostyra-test-nds-chips.py [--kind <name>] [--code <game code>] [out-file]
"""
import argparse
import importlib.util
import pathlib
import struct
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("load", HERE / "build-nostyra-test-nds-load.py")
load = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(load)

# As on cards that were sold: the ARM9's program begins at 0x4000 with 2 KiB of their own.
# Emulators take others for programs without a chip.
FRONT = struct.pack("<II", 0xE7FFDEFF, 0xE7FFDEFF).ljust(0x800, b"\0")
FIRST = 0x4000
LOGO_CHECKSUM = 0xCF56

PAGES, ERASES, INFRARED = 1, 2, 4
# Size, bytes of an address, bytes per write, and how it is written.
KINDS = {
    "eeprom-512": (0x200, 1, 16, 0),
    "eeprom-8k": (0x2000, 2, 32, 0),
    "eeprom-64k": (0x10000, 2, 128, 0),
    "eeprom-128k": (0x20000, 3, 256, 0),
    "fram-32k": (0x8000, 2, 0x1000, 0),
    "flash-256k": (0x40000, 3, 256, PAGES),
    "flash-512k": (0x80000, 3, 256, ERASES),
    "flash-1m": (0x100000, 3, 256, PAGES),
    "flash-512k-infrared": (0x80000, 3, 256, PAGES | INFRARED),
}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--kind", choices=KINDS, default="eeprom-8k")
    parser.add_argument("--code", default="ZNSC")
    parser.add_argument("out", nargs="?", default=str(HERE.parent / "nostyra-test-chips.nds"))
    given = parser.parse_args()
    start, sources, target, address, fast = load.PROGRAMS["arm9"]
    load.PROGRAMS["arm9"] = (start, sources, target, address + len(FRONT), fast)
    with tempfile.TemporaryDirectory() as work:
        programs = [load.build(name, pathlib.Path(work), folder=HERE / "nds-chips")
                    for name in ("arm9", "arm7")]
    entry, _, image = programs[0]
    programs[0] = (entry, address, FRONT + image)
    rom = load.pack(programs, b"NOSTYRA SAVE", given.code.encode(), FIRST, LOGO_CHECKSUM)
    size, width, page, kind = KINDS[given.kind]
    struct.pack_into("<IBBHI", rom, rom.index(b"CHIP") + 4, size, width, 0, page, kind)
    load.write(pathlib.Path(given.out), rom)


if __name__ == "__main__":
    main()
