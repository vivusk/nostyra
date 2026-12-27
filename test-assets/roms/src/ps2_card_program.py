"""An EE program that works through a table of orders for the console's other processor.

Part of build-nostyra-test-ps2-cards.py (self-written, GPLv3, Python 3 std-only). The
code is small and always the same: it starts the link between the two processors (SIF),
then takes one order of eight words after the other from TABLE. What is called with what,
and which results are right, is data that `Script` puts together.

The calls and packets are those that the headers of ps2sdk describe (sifcmd, sifrpc,
loadfile, libmc). Nothing waits for an interrupt: the program looks whether a packet has
come, which begins with its size and carries the number of its command in the third word.

Debug block at RAM 0x00108000: 'NSTY', the frame counter (0 until the table is done), the
number of the order under way, how many results were wrong, the first wrong order, and
what was there instead. The picture turns green if all was right, red if not.
"""
import struct

from ps2_test_elf import BASE, DEBUG_BLOCK, DMAC_GIF, GS_PRIV, UNCACHED, V1, gif_packet
from ps2_test_elf import RGBAQ_INDEX, switch_on_screen
from psp_test_allegrex import (A0, A1, RA, S0, S1, S2, S3, S4, S5, T0, T1, T2, T3, T4, T5,
                               T6, V0, ZERO, Allegrex)

TABLE = BASE + 0x1000
PICTURE = BASE + 0xE00
DATA = BASE + 0x10000
SEEN = DEBUG_BLOCK - 0x400  # the last packet that came
SENT = DEBUG_BLOCK - 0x300  # the packet to send, 0x80 further the list for the channel
CLIENTS = DEBUG_BLOCK - 0x200  # the places of services, 16 bytes each
SIF0 = 0xB000C000
GREEN, RED = 0x0040C020, 0x002020E0

END, CALL, BIND, EXPECT, STOP = range(5)
INIT, END_OF_CALL, BIND_SERVICE, CALL_SERVICE, OTHER_DATA = (
    0x80000002, 0x80000008, 0x80000009, 0x8000000A, 0x8000000C)
SYSCALL = 0x0000000C


def syscall(a, number):
    a.li(V1, number)
    a.emit(SYSCALL)
    a.nop()


def send(a):
    """`send`: the packet at SENT, 64 bytes, after T5 bytes from T4 to T6 there."""
    a.label("send")
    a.move(S4, RA)
    a.li(T0, UNCACHED | SENT)
    a.li(A0, UNCACHED | SENT + 0x80)
    a.li(A1, 2)
    a.bne(T5, ZERO, "send both")
    a.addiu(A0, A0, 16)
    a.li(A1, 1)
    a.label("send both")
    for at, reg in ((0x80, T4), (0x84, T6), (0x88, T5)):
        a.sw(reg, at, T0)
    a.sw(ZERO, 0x8C, T0)
    a.li(T1, SENT)
    a.sw(T1, 0x90, T0)
    a.li(T1, UNCACHED | CLIENTS)
    a.lw(T1, 0xFC, T1)  # where commands arrive there
    a.sw(T1, 0x94, T0)
    a.li(T1, 64)
    a.sw(T1, 0x98, T0)
    a.sw(T1, 0, T0)
    a.li(T1, 0x44)
    a.sw(T1, 0x9C, T0)
    syscall(a, 0x77)  # SifSetDma
    a.move(S3, V0)
    a.label("not sent")
    a.move(A0, S3)
    syscall(a, 0x76)  # SifDmaStat: below 0 once it has gone
    a.i(1, V0, 1, 0)  # bgez, the target is filled in here
    a.fixups.append((len(a.words) - 1, "b", "not sent"))
    a.nop()
    a.move(RA, S4)
    a.emit(RA << 21 | 8)  # jr ra
    a.nop()


def receive(a):
    """`receive`: waits for a packet, leaves its command in V0, and is ready again."""
    a.label("receive")
    a.move(S5, RA)
    a.label("next packet")
    a.li(T0, UNCACHED | SEEN)
    a.label("nothing yet")
    a.lw(T1, 8, T0)
    a.beq(T1, ZERO, "nothing yet")
    a.li(T2, SIF0)
    a.label("still coming")
    a.lw(T1, 0, T2)
    a.andi(T1, T1, 0x100)
    a.bne(T1, ZERO, "still coming")
    a.lw(S3, 8, T0)
    a.li(T2, UNCACHED | CLIENTS)
    a.lw(T1, 36, T0)  # of a service: where it is, and where its arguments go
    a.sw(T1, 0xF0, T2)
    a.lw(T1, 40, T0)
    a.sw(T1, 0xF4, T2)
    a.li(T1, OTHER_DATA)
    a.bne(S3, T1, "no question")
    # The other processor wants data out of this one's memory: it gets them, and with them
    # the packet that its library waits for.
    a.li(T3, UNCACHED | SENT)
    for at in (16, 20, 24, 28):
        a.lw(T1, at, T0)
        a.sw(T1, at, T3)
    a.sw(S3, 32, T3)
    a.li(T1, END_OF_CALL)
    a.sw(T1, 8, T3)
    a.lw(T4, 32, T0)
    a.lw(T6, 36, T0)
    a.lw(T5, 40, T0)
    a.sw(ZERO, 8, T0)
    a.jal("send")
    syscall(a, 0x78)
    a.li(T0, UNCACHED | SENT)
    a.li(T1, SEEN)
    a.sw(T1, 16, T0)
    a.j("next packet")
    a.label("no question")
    a.sw(ZERO, 8, T0)
    syscall(a, 0x78)  # SifSetDChain
    a.move(V0, S3)
    a.move(RA, S5)
    a.emit(RA << 21 | 8)
    a.nop()


def program(script):
    """The loadable segment."""
    a = Allegrex(BASE)
    switch_on_screen(a)
    a.li(S2, UNCACHED | DEBUG_BLOCK)
    for at, value in enumerate((0x5954534E, 0, 0, 0, 0, 0)):
        a.li(T1, value)
        a.sw(T1, at * 4, S2)
    a.li(A0, 5)
    syscall(a, 0x17)  # DisableDmac
    a.li(T0, UNCACHED | SEEN)
    a.sw(ZERO, 8, T0)
    a.label("other starts")
    a.li(A0, 4)
    syscall(a, 0x7A)  # SifGetReg: has it started?
    a.li(T1, 0x20000)
    a.r(0x24, rs=V0, rt=T1, rd=T1)  # and
    a.beq(T1, ZERO, "other starts")
    a.li(A0, 2)
    syscall(a, 0x7A)
    a.li(T0, UNCACHED | CLIENTS)
    a.sw(V0, 0xFC, T0)
    syscall(a, 0x78)
    for option in (0, 1):
        if option == 1:  # not if whoever started this program has done it
            a.li(A0, 0x80000002)
            syscall(a, 0x7A)
            a.bne(V0, ZERO, "linked")
        a.li(T0, UNCACHED | SENT)
        for at, value in ((4, 0), (8, INIT), (12, option), (16, SEEN)):
            a.li(T1, value)
            a.sw(T1, at, T0)
        a.li(T5, 0)
        a.jal("send")
        a.jal("field")  # the first one is not answered
        a.jal("field")
    a.jal("receive")
    a.label("linked")
    a.li(S0, UNCACHED | TABLE)
    a.li(S1, 0)
    a.label("next")
    a.sw(S1, 8, S2)
    a.lw(T1, 0, S0)
    for kind, name in ((CALL, "call"), (BIND, "bind"), (EXPECT, "expect"), (STOP, "stop")):
        a.li(T2, kind)
        a.beq(T1, T2, name)
    a.j("done")

    a.label("call")  # service, function, from, bytes, to, room
    a.li(T0, UNCACHED | SENT)
    a.lw(T1, 4, S0)
    a.li(T2, UNCACHED | CLIENTS)
    a.r(0x21, rs=T1, rt=T2, rd=T1)
    a.lw(T6, 4, T1)
    a.lw(T2, 0, T1)
    a.sw(T2, 52, T0)
    a.li(T1, CALL_SERVICE)
    a.sw(T1, 8, T0)
    a.lw(T4, 12, S0)
    a.lw(T5, 16, S0)
    for from_, to in ((8, 32), (16, 36), (20, 40), (24, 44)):
        a.lw(T1, from_, S0)
        a.sw(T1, to, T0)
    a.li(T1, 1)
    a.sw(T1, 48, T0)
    a.jal("send")
    a.jal("receive")
    a.j("go on")

    a.label("bind")  # service, its number; a field between two questions, for whoever
    a.jal("field")  # is still busy with starting the service
    a.li(T0, UNCACHED | SENT)
    a.li(T1, BIND_SERVICE)
    a.sw(T1, 8, T0)
    a.lw(T1, 8, S0)
    a.sw(T1, 32, T0)
    a.li(T5, 0)
    a.jal("send")
    a.jal("receive")
    a.li(T0, UNCACHED | CLIENTS)
    a.lw(T2, 0xF0, T0)
    a.lw(T3, 0xF4, T0)
    a.beq(T2, ZERO, "bind")  # nobody has it yet
    a.lw(T1, 4, S0)
    a.r(0x21, rs=T1, rt=T0, rd=T1)
    a.sw(T2, 0, T1)
    a.sw(T3, 4, T1)
    a.j("go on")

    a.label("expect")  # at, value, which bits
    a.lw(T1, 4, S0)
    a.lw(T1, 0, T1)
    a.lw(T2, 8, S0)
    a.lw(T3, 12, S0)
    a.r(0x24, rs=T1, rt=T3, rd=T3)
    a.beq(T2, T3, "go on")
    a.lw(T2, 12, S2)
    a.bne(T2, ZERO, "not the first")
    a.sw(S1, 16, S2)
    a.sw(T1, 20, S2)
    a.label("not the first")
    a.addiu(T2, T2, 1)
    a.sw(T2, 12, S2)
    a.j("go on")

    a.label("stop")  # if something was wrong
    a.lw(T1, 12, S2)
    a.bne(T1, ZERO, "done")

    a.label("go on")
    a.addiu(S0, S0, 32)
    a.addiu(S1, S1, 1)
    a.j("next")

    a.label("done")
    a.li(T4, GREEN)
    a.lw(T1, 12, S2)
    a.beq(T1, ZERO, "right")
    a.li(T4, RED)
    a.label("right")
    a.li(T5, UNCACHED | PICTURE)
    a.sw(T4, RGBAQ_INDEX * 16, T5)
    a.label("show")
    a.jal("field")
    a.lw(T1, 4, S2)
    a.addiu(T1, T1, 1)
    a.sw(T1, 4, S2)
    a.li(T6, DMAC_GIF)
    a.li(T1, PICTURE)
    a.sw(T1, 0x10, T6)
    a.li(T1, 11)
    a.sw(T1, 0x20, T6)
    a.li(T1, 0x101)
    a.sw(T1, 0x00, T6)
    a.j("show")

    a.label("field")  # waits for the next one
    a.li(T0, GS_PRIV)
    a.li(T1, 8)
    a.sw(T1, 0x1000, T0)
    a.label("same field")
    a.lw(T1, 0x1000, T0)
    a.andi(T1, T1, 8)
    a.beq(T1, ZERO, "same field")
    a.emit(RA << 21 | 8)
    a.nop()

    send(a)
    receive(a)
    code = a.code()
    assert len(code) <= PICTURE - BASE, "the code overlaps the picture"
    table = script.table()
    # The table ends before the places at DEBUG_BLOCK - 0x400.
    assert TABLE + len(table) <= SEEN, "too many orders"
    out = code.ljust(PICTURE - BASE, b"\0") + gif_packet(GREEN)
    out = out.ljust(TABLE - BASE, b"\0") + table
    return out.ljust(DATA - BASE, b"\0") + bytes(script.data)


class Script:
    """The orders, and the memory that they need."""

    def __init__(self):
        self.orders, self.data, self.names = [], bytearray(), []

    def order(self, name, *words):
        self.names.append(name)
        self.orders.append(struct.pack("<8I", *(w & 0xFFFFFFFF for w in
                                                (*words, *[0] * (8 - len(words))))))

    def table(self):
        return b"".join(self.orders) + bytes(32)

    def place(self, content, room=None):
        """Memory with `content` in it, at a multiple of 64. Gives its address."""
        self.data += bytes(-len(self.data) % 64)
        at = DATA + len(self.data)
        self.data += bytes(content).ljust(room or len(content), b"\0")
        return at

    def bind(self, service, number):
        self.order(f"bind {number:X}", BIND, service * 16, number)

    def call(self, name, service, function, sent, room=16):
        """Gives the addresses of what is sent and of what comes back."""
        sent = bytes(sent) + bytes(-len(sent) % 16)
        out, back = self.place(sent), self.place(b"\xEE" * room)
        self.order(name, CALL, service * 16, function, out, len(sent), back, room)
        return out, back

    def expect(self, name, at, value, bits=0xFFFFFFFF):
        self.order(name, EXPECT, UNCACHED | at, value & bits, bits)

    def expect_bytes(self, name, at, content):
        """`at` is a multiple of four."""
        for i in range(0, len(content), 4):
            part = content[i:i + 4]
            bits = (1 << 8 * len(part)) - 1
            self.expect(f"{name}, byte {i}", at + i, int.from_bytes(part, "little"), bits)

    def stop_if_wrong(self):
        self.order("stop", STOP)


# Which number a function of the card service has: in the older modules (MCMAN, MCSERV)
# and in the newer ones (XMCMAN, XMCSERV).
OLD = {"init": 0x70, "open": 0x71, "close": 0x72, "read": 0x73, "write": 0x74, "seek": 0x75,
       "list": 0x76, "format": 0x77, "info": 0x78, "delete": 0x79, "flush": 0x7A,
       "folder": 0x7B, "change": 0x7C, "unformat": 0x80}
NEW = {"init": 0xFE, "info": 0x01, "open": 0x02, "close": 0x03, "seek": 0x04, "read": 0x05,
       "write": 0x06, "flush": 0x0A, "folder": 0x0C, "list": 0x0D, "change": 0x0E,
       "delete": 0x0F, "format": 0x10, "unformat": 0x11, "room": 0x12}
MODULES, CARDS = 0, 1  # places of the two services


class Cards(Script):
    """Calls of the card service, as the library of ps2sdk (libmc) makes them."""

    def __init__(self, new):
        super().__init__()
        self.new, self.numbers = new, NEW if new else OLD
        self.bind(MODULES, 0x80000006)
        for module in ("SIO2MAN", "MCMAN", "MCSERV"):
            path = b"rom0:" + b"X" * new + module.encode()
            sent = bytes(8) + path.ljust(252, bytes(1)) + bytes(252)
            self.loaded = self.call(f"load {path.decode()}", MODULES, 0, sent, 16)[1]
        self.bind(CARDS, 0x80000400)

    def numbers_call(self, name, function, *, file=0, port=0, slot=0, size=0, offset=0,
                     origin=0, buffer=0, more=0, data=b"", room=16):
        sent = struct.pack("<8I", *(n & 0xFFFFFFFF for n in (
            file, port, slot, size, offset, origin, buffer, more))) + data.ljust(16, b"\0")
        return self.call(name, CARDS, self.numbers[function], sent, room)

    def name_call(self, name, function, path, *, port=0, slot=0, flags=0, most=0, table=0):
        sent = struct.pack("<5I", port, slot, flags & 0xFFFFFFFF, most & 0xFFFFFFFF, table)
        return self.call(name, CARDS, self.numbers[function],
                         sent + path.encode().ljust(1024, b"\0"))[1]

    def info(self, name, port=0):
        """Gives the addresses of the result and of kind, free room, and formatted."""
        more = self.place(b"\xEE" * 192)
        wanted = dict(size=1, offset=1, origin=1)
        back = self.numbers_call(name, "info", port=port, more=more, **wanted)[1]
        return back, more

    def write(self, name, file, content, chunk=0):
        """`chunk` bytes go with the call itself, as unaligned ones do."""
        out = self.place(content[chunk:]) if content[chunk:] else 0
        return self.numbers_call(name, "write", file=file, size=len(content) - chunk,
                                 origin=chunk, buffer=out, data=content[:chunk])[1]

    def read(self, name, file, size, shift=0):
        to = self.place(b"\xEE" * (size + 128)) + shift
        more = self.place(b"\xEE" * 192)
        back = self.numbers_call(name, "read", file=file, size=size, buffer=to, more=more)[1]
        return back, to, more

    def list(self, name, path, most, flags=0, port=0):
        table = self.place(b"\xEE" * 64 * most)
        return self.name_call(name, "list", path, flags=flags, most=most, table=table,
                              port=port), table
