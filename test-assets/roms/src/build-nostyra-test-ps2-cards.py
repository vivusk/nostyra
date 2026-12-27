#!/usr/bin/env python3
"""Builds the Nostyra PlayStation 2 programs for memory cards: self-written, GPLv3, no
PS2SDK.

Each goes through the functions of the card service that is built into the console, checks
every answer, and leaves a small save on the card: nostyra-test-ps2-cards.elf with the
newer modules (rom0:XMCMAN and rom0:XMCSERV), nostyra-test-ps2-cards-old.elf with the older
ones (rom0:MCMAN and rom0:MCSERV). The answers that count as right are those that the
modules in a real BIOS dump gave in PCEE2.

They work only on a card that has no format yet, and stop with a red picture on any other,
so nobody's saves are in danger. Green means that everything was right. Which order was
wrong is in the debug block (ps2_card_program.py); its name: --names.

Usage: python build-nostyra-test-ps2-cards.py [output folder] [--names]
"""
import hashlib
import pathlib
import struct
import sys

from ps2_card_program import Cards, program
from ps2_test_elf import elf

CHANGED, NO_FORMAT, NO_ENTRY, DENIED, NOT_EMPTY, TOO_MANY = -1, -2, -4, -5, -6, -7
READ, WRITE, CREATE, FOLDER, HIDDEN = 1, 2, 0x200, 0x40, 0x2000
SAVE = "/NOSTYRA-TEST"
CONTENT = bytes(i * 7 & 255 for i in range(3000))
TIMES = (bytes([0, 1, 2, 3, 4, 5]) + struct.pack("<H", 2006)
         + bytes([0, 6, 7, 8, 9, 10]) + struct.pack("<H", 2007))


def entry(mode=0, own=0, name=b""):
    """What a list gives and a change takes."""
    return TIMES + struct.pack("<IHHII", 0, mode, 0, own, 0) + name.ljust(32, b"\0")


def script(new):
    c = Cards(new)
    closed = 0x80 if new else 0  # the newer modules mark files that were closed

    def given(result, *call, **more):
        c.expect(f"result of {c.names[-1]}", call[0], result, **more)

    def look(name, result, free, has_format):
        back, more = c.info(name)
        given(result, back)
        c.expect(f"kind of card, {name}", more, 2)
        c.expect(f"free room, {name}", more + 4, free)
        if new:
            c.expect(f"format, {name}", more + 144, has_format)

    def named(result, function, path, **more):
        given(result, c.name_call(f"{function} {path} {more}", function, path, **more))

    def numbered(result, function, **more):
        given(result, c.numbers_call(f"{function} {more}", function, **more)[1])

    def write(content, chunk=0, result=None):
        given(len(content) if result is None else result,
              c.write(f"write {len(content)} bytes, {chunk} with the call", 0, content, chunk))

    def read(size, content, shift=0):
        """What comes straight to its place; the ends are left to the library."""
        back, to, more = c.read(f"read {size} bytes to {shift}", 0, size, shift)
        given(len(content), back)
        step = 64 if new else 16
        begin = min(-shift % step, len(content))
        whole = (len(content) - begin) // step * step
        c.expect_bytes("the content", to + begin, content[begin:begin + min(whole, 64)])
        return more

    def listed(path, entries, flags=0):
        """(name, size, mode) each."""
        back, table = c.list(f"list {path} {flags}", path, 4, flags)
        given(len(entries), back)
        for i, (name, size, mode) in enumerate(entries):
            at = table + i * 64
            c.expect(f"size of {name}", at + 16, size)
            c.expect(f"mode of {name}", at + 20, mode)
            c.expect_bytes(f"name {name}", at + 32, name.encode() + b"\0")

    def enter(path, result, now):
        table = c.place(b"\xEE" * 1024)
        named(result, "folder", path, table=table)
        c.expect_bytes(f"way after {path}", table, now.encode() + b"\0")

    numbered(0, "init")
    look("a card without a format", NO_FORMAT, 0, 0)
    c.stop_if_wrong()
    named(NO_FORMAT, "open", "/x", flags=READ)
    numbered(0, "format")
    look("an empty card", 0, 8000, 1)
    listed("/*", [])

    named(0, "open", SAVE, flags=FOLDER)
    named(NO_ENTRY, "open", SAVE, flags=FOLDER)
    look("a folder", 0, 7998, 1)
    named(NO_ENTRY, "open", SAVE + "/data", flags=READ)
    named(NO_ENTRY, "open", "/none/data", flags=CREATE | WRITE)
    named(0, "open", SAVE + "/data", flags=CREATE | WRITE | READ)
    write(CONTENT[:1500], chunk=5)
    write(CONTENT[1500:])
    write(b"")
    numbered(3000, "seek", origin=1)
    numbered(0, "seek", offset=-9000, origin=1)
    read(200, CONTENT[:200], shift=3)
    numbered(1000, "seek", offset=1000)
    read(1500, CONTENT[1000:2500])
    numbered(2950, "seek", offset=-50, origin=2)
    read(400, CONTENT[2950:])
    read(16, b"")
    named(DENIED, "open", SAVE + "/data", flags=WRITE)
    named(1, "open", SAVE + "/data", flags=READ)
    named(2, "open", SAVE + "/data", flags=READ)
    named(TOO_MANY, "open", SAVE + "/data", flags=READ)
    given(DENIED, c.write("write into a file open for reading", 1, b"x" * 20))
    named(DENIED, "delete", SAVE + "/data")
    numbered(0, "flush")
    for file in range(3):
        numbered(0, "close", file=file)
    numbered(DENIED, "close")
    look("a file", 0, 7994, 1)

    dots = [(".", 0, 0x8427), ("..", 0, 0x8427)]
    listed(SAVE + "/*", dots + [("data", 3000, 0x8417 | closed)])
    listed(SAVE + "/d?t*", [("data", 3000, 0x8417 | closed)])
    listed(SAVE + "/*", [], flags=1)
    enter(SAVE, 0, SAVE)
    enter("none", NO_ENTRY, SAVE)
    named(0, "open", "data", flags=READ)
    numbered(0, "close")
    enter("..", 0, "/")

    path = SAVE + "/data"
    named(0, "change", path, flags=0xF, table=c.place(entry(0x8419, own=0x5678)))
    back, table = c.list("list after a change", path, 1)
    given(1, back)
    c.expect_bytes("times", table, TIMES)
    c.expect("mode", table + 20, 0x8419)
    c.expect("own word", table + 24, 0x5678)
    named(DENIED, "open", path, flags=WRITE)
    named(0, "change", path, flags=4, table=c.place(entry(0x8417)))
    named(1, "change", SAVE + "/none", flags=4, table=c.place(entry(0x8417)))
    if new:
        named(0, "change", path, flags=0x10, table=c.place(entry(name=b"moved")))
        named(NO_ENTRY, "open", path, flags=READ)
        named(0, "change", SAVE + "/moved", flags=0x10, table=c.place(entry(name=b"data")))
        named(1, "room", SAVE)
    named(NOT_EMPTY, "delete", SAVE)
    named(NO_ENTRY, "delete", SAVE + "/none")

    named(0, "open", SAVE + "/sub", flags=FOLDER)
    named(0, "open", SAVE + "/sub/hidden", flags=HIDDEN | CREATE | WRITE)
    write(b"soon gone")
    numbered(0, "close")
    listed(SAVE + "/sub/h*", [("hidden", 9, 0xA497 if new else 0x8417)])
    named(0, "delete", SAVE + "/sub/hidden")
    named(0, "delete", SAVE + "/sub")
    named(0, "open", SAVE + "/data", flags=CREATE | WRITE)
    write(CONTENT)
    numbered(0, "close")
    look("the end", 0, 7994, 1)
    return c


def main():
    options = [a for a in sys.argv[1:] if a.startswith("--")]
    folders = [a for a in sys.argv[1:] if not a.startswith("--")]
    out_dir = pathlib.Path(folders[0] if folders else
                           pathlib.Path(__file__).resolve().parent.parent)
    for new, name in ((True, "nostyra-test-ps2-cards.elf"),
                      (False, "nostyra-test-ps2-cards-old.elf")):
        cards = script(new)
        data = elf(program(cards))
        (out_dir / name).write_bytes(data)
        print(f"{hashlib.sha1(data).hexdigest()}  {name}")
        if "--names" in options:
            for number, order in enumerate(cards.names):
                print(f"{number:X} {order}")


if __name__ == "__main__":
    main()
