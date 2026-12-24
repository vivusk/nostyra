#!/usr/bin/env python3
"""Builds nostyra-test-eeprom.nes: a tiny, self-written, GPLv3 NES test ROM whose save
is a serial EEPROM (Bandai LZ93D50 with a 24C02, as in a few Bandai games).

Same approach as build-nostyra-test-nes-rom.py: no external toolchain, output
byte-for-byte reproducible, hand-assembled 6502 opcodes with mnemonics in comments.

What the ROM does (it backs the save exchange between NES cores, which keep such an
EEPROM in different files):
- At reset it reads the whole EEPROM into work RAM $0300-$03FF, then sets $0010 to $5A.
- Pressing any joypad-1 button adds 1 to EEPROM byte 0 and writes a marker ($A5) to
  byte 1; then it reads the EEPROM into work RAM again. Without a button nothing is
  ever written, so a session without progress can be tested too.
- Video: the backdrop colour cycles through 12 hues, one step per pass (about a frame).

Format: NES 2.0, mapper 16 submapper 5 (LZ93D50 + 24C02), battery, 256 bytes of
PRG-NVRAM, 16 KiB PRG + 8 KiB zero-filled CHR.

Usage: python build-nostyra-test-nes-eeprom-rom.py [output.nes]
"""
import hashlib
import pathlib
import sys

from mos6502_emitter import Asm, hi, lo

PRG_SIZE = 0x4000
CHR_SIZE = 0x2000
ORIGIN = 0xC000

PPUCTRL, PPUMASK, PPUSTATUS, PPUADDR, PPUDATA = 0x2000, 0x2001, 0x2002, 0x2006, 0x2007
JOY1 = 0x4016
# $800D drives the EEPROM's wires; its data comes back in bit 4 of $6000-$7FFF.
WIRES, DATA_IN = 0x800D, 0x6000
CLOCK, DATA, RELEASE = 0x20, 0x40, 0x80
WRITE_TO, READ_FROM = 0xA0, 0xA1  # device address with the direction bit
MARKER = 0xA5
# Zero-page variables and the copy of the EEPROM.
BYTE, HUE, PRESSED, HELD, DONE, COPY = 0x00, 0x01, 0x02, 0x03, 0x10, 0x0300


def wires(a, *levels):
    for level in levels:
        a.emit(0xA9, level)           # LDA #level
        a.abs_op(0x8D, WIRES)         # STA $800D


def send(a, value):
    a.emit(0xA9, value)               # LDA #value
    a.jsr("send_byte")                # JSR send_byte


def eeprom_routines(a):
    a.label("start")                  # data falls while the clock is high
    wires(a, DATA | CLOCK, CLOCK, 0)
    a.emit(0x60)                      # RTS

    a.label("stop")                   # data rises while the clock is high
    wires(a, 0, CLOCK, DATA | CLOCK)
    a.emit(0x60)                      # RTS

    a.label("send_byte")              # A, highest bit first, then the chip's answer
    a.emit(0x85, BYTE)                # STA byte
    a.emit(0xA2, 0x08)                # LDX #8
    a.label("send_bit")
    a.emit(0x06, BYTE)                # ASL byte
    a.emit(0xA9, 0x00)                # LDA #0
    a.branch(0x90, "send_level")      # BCC send_level
    a.emit(0xA9, DATA)                # LDA #DATA
    a.label("send_level")
    a.abs_op(0x8D, WIRES)             # STA $800D (clock low, data set)
    a.emit(0x09, CLOCK)               # ORA #CLOCK
    a.abs_op(0x8D, WIRES)             # STA $800D (clock high)
    a.emit(0x29, DATA)                # AND #DATA
    a.abs_op(0x8D, WIRES)             # STA $800D (clock low)
    a.emit(0xCA)                      # DEX
    a.branch(0xD0, "send_bit")        # BNE send_bit
    wires(a, RELEASE | DATA, RELEASE | DATA | CLOCK, RELEASE | DATA)
    a.emit(0x60)                      # RTS

    a.label("receive_byte")           # into `byte`
    a.emit(0xA2, 0x08)                # LDX #8
    a.label("receive_bit")
    wires(a, RELEASE | DATA, RELEASE | DATA | CLOCK)
    a.abs_op(0xAD, DATA_IN)           # LDA $6000
    a.emit(0x29, 0x10)                # AND #$10
    a.emit(0xC9, 0x10)                # CMP #$10 (carry = the bit)
    a.emit(0x26, BYTE)                # ROL byte
    wires(a, RELEASE | DATA)
    a.emit(0xCA)                      # DEX
    a.branch(0xD0, "receive_bit")     # BNE receive_bit
    a.emit(0x60)                      # RTS

    a.label("read_all")
    a.jsr("start")
    send(a, WRITE_TO)
    send(a, 0x00)                     # from address 0
    a.jsr("start")
    send(a, READ_FROM)
    a.emit(0xA0, 0x00)                # LDY #0
    a.label("read_next")
    a.jsr("receive_byte")
    a.emit(0xA5, BYTE)                # LDA byte
    a.emit(0x99, lo(COPY), hi(COPY))  # STA copy,y
    a.emit(0xC8)                      # INY
    a.branch(0xF0, "read_end")        # BEQ read_end
    wires(a, 0, CLOCK, 0)             # go on: answer with a low bit
    a.jmp("read_next")
    a.label("read_end")
    wires(a, DATA, DATA | CLOCK, DATA)  # enough: answer with a high bit
    a.jsr("stop")
    a.emit(0x60)                      # RTS

    a.label("write_progress")
    a.jsr("start")
    send(a, WRITE_TO)
    send(a, 0x00)                     # to address 0
    a.abs_op(0xEE, COPY)              # INC copy
    a.abs_op(0xAD, COPY)              # LDA copy
    a.jsr("send_byte")
    send(a, MARKER)
    a.jsr("stop")
    a.emit(0x60)                      # RTS


def build_program():
    a = Asm(ORIGIN)
    a.label("reset")
    a.emit(0x78, 0xD8)                # SEI ; CLD
    a.emit(0xA2, 0xFF, 0x9A)          # LDX #$FF ; TXS
    a.emit(0xA9, 0x00)                # LDA #0
    a.abs_op(0x8D, PPUCTRL)           # STA PPUCTRL (NMI off)
    a.abs_op(0x8D, PPUMASK)           # STA PPUMASK (backdrop only)
    a.emit(0x85, DONE, 0x85, HELD)    # STA done ; STA held
    a.emit(0xA9, 0x01, 0x85, HUE)     # LDA #1 ; STA hue
    a.abs_op(0x2C, PPUSTATUS)         # BIT PPUSTATUS
    for wait in ("vblank1", "vblank2"):
        a.label(wait)
        a.abs_op(0x2C, PPUSTATUS)     # BIT PPUSTATUS
        a.branch(0x10, wait)          # BPL wait
    a.jsr("read_all")
    a.emit(0xA9, 0x5A, 0x85, DONE)    # LDA #$5A ; STA done

    a.label("main")
    a.abs_op(0x2C, PPUSTATUS)         # BIT PPUSTATUS
    a.branch(0x10, "main")            # BPL main (once per vblank)
    a.emit(0xE6, HUE, 0xA5, HUE)      # INC hue ; LDA hue
    a.emit(0xC9, 13)                  # CMP #13
    a.branch(0xD0, "hue_ok")          # BNE hue_ok
    a.emit(0xA9, 0x01, 0x85, HUE)     # LDA #1 ; STA hue
    a.label("hue_ok")
    a.emit(0xA2, 0x3F)                # LDX #$3F
    a.abs_op(0x8E, PPUADDR)           # STX PPUADDR
    a.emit(0xA2, 0x00)                # LDX #0
    a.abs_op(0x8E, PPUADDR)           # STX PPUADDR (-> $3F00, backdrop)
    a.emit(0x09, 0x10)                # ORA #$10
    a.abs_op(0x8D, PPUDATA)           # STA PPUDATA
    a.abs_op(0x8E, PPUADDR)           # STX PPUADDR
    a.abs_op(0x8E, PPUADDR)           # STX PPUADDR (-> $0000)
    a.emit(0xA9, 0x01)                # LDA #1
    a.abs_op(0x8D, JOY1)              # STA $4016 (strobe on)
    a.emit(0xA9, 0x00)                # LDA #0
    a.abs_op(0x8D, JOY1)              # STA $4016 (strobe off)
    a.emit(0x85, PRESSED)             # STA pressed
    a.emit(0xA2, 0x08)                # LDX #8
    a.label("read_pad")
    a.abs_op(0xAD, JOY1)              # LDA $4016
    a.emit(0x29, 0x01)                # AND #1
    a.emit(0x05, PRESSED, 0x85, PRESSED)  # ORA pressed ; STA pressed
    a.emit(0xCA)                      # DEX
    a.branch(0xD0, "read_pad")        # BNE read_pad
    a.emit(0xA5, PRESSED)             # LDA pressed
    a.emit(0xC5, HELD)                # CMP held
    a.branch(0xF0, "main")            # BEQ main (no change)
    a.emit(0x85, HELD)                # STA held
    a.emit(0xC9, 0x01)                # CMP #1
    a.branch(0xD0, "main")            # BNE main (let go)
    a.jsr("write_progress")
    a.jsr("read_all")
    a.jmp("main")

    eeprom_routines(a)
    a.label("interrupt")
    a.emit(0x40)                      # RTI
    return a.resolve(), a.labels


def build_rom():
    code, labels = build_program()
    prg = bytearray(PRG_SIZE)
    prg[:len(code)] = code
    vectors = [labels["interrupt"], labels["reset"], labels["interrupt"]]
    prg[0x3FFA:0x4000] = b"".join(bytes([lo(v), hi(v)]) for v in vectors)
    header = bytearray(b"NES\x1a" + bytes(12))
    header[4], header[5] = 1, 1       # 16 KiB PRG, 8 KiB CHR
    header[6] = 0x02                  # battery; low digit of mapper 16
    header[7] = 0x18                  # high digit of mapper 16, NES 2.0
    header[8] = 0x50                  # submapper 5
    header[10] = 0x20                 # PRG-NVRAM: 64 << 2 = 256 bytes
    return bytes(header) + bytes(prg) + bytes(CHR_SIZE)


def main():
    default_out = pathlib.Path(__file__).resolve().parent.parent / "nostyra-test-eeprom.nes"
    out = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else default_out
    rom = build_rom()
    out.write_bytes(rom)
    print(f"wrote {out} ({len(rom)} bytes, sha1 {hashlib.sha1(rom).hexdigest()})")


if __name__ == "__main__":
    main()
