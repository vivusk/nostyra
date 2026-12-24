#!/usr/bin/env python3
"""Builds nostyra-test-srtc.sfc and nostyra-test-spc7110-rtc.sfc: tiny, self-written,
GPLv3 SNES test ROMs for the two cartridge clocks (S-RTC, and the RTC-4513 beside the
SPC7110). They let a test set and read the clock of any SNES core through battery RAM,
to compare what the cores keep in RETRO_MEMORY_RTC.

Same approach as build-nostyra-test-rom.py: no external toolchain, output byte-for-byte
reproducible, hand-assembled opcodes with mnemonics in comments.

Mailbox in battery RAM (written by the test through the host, once per frame):
- +$00  boot counter (+1 per reset).
- +$01  command: 1 = set the clock, 2 = read it; the ROM clears it when done.
- +$10  the digits to set: 12 for the S-RTC (seconds first, two digits each for second,
        minute, hour, day; month; year ones, tens, century), 16 for the RTC-4513 (its
        registers 0 to 15).
- +$20  the digits read: 13 for the S-RTC (with the weekday), 16 for the RTC-4513.

Format: 64 KiB HiROM, NTSC, 8 KiB battery RAM. The header names the chip: map mode $35 +
type $55 (S-RTC), $3A + $F9 (SPC7110 with clock).

Usage: python build-nostyra-test-snes-clock-roms.py [output folder]
"""
import hashlib
import pathlib
import sys

from mos6502_emitter import Asm, hi, lo

ROM_SIZE = 0x10000
ORIGIN = 0x8000
COUNTER, COMMAND, TO_SET, DIGITS_READ = 0x00, 0x01, 0x10, 0x20


def srtc_set(a, ram):
    for value in (0x0E, 0x00):        # command, then "write digits"
        a.emit(0xA9, value)           # LDA #value
        a.abs_op(0x8D, 0x2801)        # STA $2801
    a.emit(0xA2, 0x00)                # LDX #0
    a.label("set_digit")
    a.emit(0xBF, *ram(TO_SET))        # LDA ram+TO_SET,x (long)
    a.abs_op(0x8D, 0x2801)            # STA $2801
    a.emit(0xE8, 0xE0, 12)            # INX ; CPX #12
    a.branch(0xD0, "set_digit")       # BNE


def srtc_read(a, ram):
    a.emit(0xA9, 0x0D)                # LDA #$0D (read mode)
    a.abs_op(0x8D, 0x2801)            # STA $2801
    a.abs_op(0xAD, 0x2800)            # LDA $2800 (the mark before the digits)
    a.emit(0xA2, 0x00)                # LDX #0
    a.label("read_digit")
    a.abs_op(0xAD, 0x2800)            # LDA $2800
    a.emit(0x9F, *ram(DIGITS_READ))   # STA ram+DIGITS_READ,x (long)
    a.emit(0xE8, 0xE0, 13)            # INX ; CPX #13
    a.branch(0xD0, "read_digit")      # BNE


def rtc4513_start(a, command, name):
    """Selects the chip, sends the command and register number 0."""
    a.abs_op(0x9C, 0x4840)            # STZ $4840 (deselect)
    a.emit(0xA9, 0x01)                # LDA #1
    a.abs_op(0x8D, 0x4840)            # STA $4840 (select)
    for step, value in enumerate((command, 0x00)):
        a.emit(0xA9, value)           # LDA #value
        a.abs_op(0x8D, 0x4841)        # STA $4841
        rtc4513_wait(a, f"{name}_ready{step}")


def rtc4513_wait(a, name):
    a.label(name)
    a.abs_op(0xAD, 0x4842)            # LDA $4842 (bit 7: ready)
    a.branch(0x10, name)              # BPL


def rtc4513_set(a, ram):
    rtc4513_start(a, 0x03, "set")
    a.emit(0xA2, 0x00)                # LDX #0
    a.label("set_digit")
    a.emit(0xBF, *ram(TO_SET))        # LDA ram+TO_SET,x (long)
    a.abs_op(0x8D, 0x4841)            # STA $4841
    rtc4513_wait(a, "set_wait")
    a.emit(0xE8, 0xE0, 16)            # INX ; CPX #16
    a.branch(0xD0, "set_digit")       # BNE
    a.abs_op(0x9C, 0x4840)            # STZ $4840


def rtc4513_read(a, ram):
    rtc4513_start(a, 0x0C, "read")
    a.emit(0xA2, 0x00)                # LDX #0
    a.label("read_digit")
    a.abs_op(0xAD, 0x4841)            # LDA $4841
    a.emit(0x9F, *ram(DIGITS_READ))   # STA ram+DIGITS_READ,x (long)
    rtc4513_wait(a, "read_wait")
    a.emit(0xE8, 0xE0, 16)            # INX ; CPX #16
    a.branch(0xD0, "read_digit")      # BNE
    a.abs_op(0x9C, 0x4840)            # STZ $4840


def build_program(ram_bank, open_ram, set_clock, read_clock):
    def ram(offset):
        address = 0x6000 + offset
        return lo(address), hi(address), ram_bank

    a = Asm(ORIGIN)
    a.label("reset")
    a.emit(0x78, 0x18, 0xFB)          # SEI ; CLC ; XCE  -> native mode
    a.emit(0xE2, 0x30)                # SEP #$30  -> 8-bit A/X/Y
    a.emit(0xA9, 0x80)                # LDA #$80
    a.abs_op(0x8D, 0x2100)            # STA $2100 (screen off)
    if open_ram:
        a.abs_op(0x8D, 0x4830)        # STA $4830 (SPC7110: battery RAM on)
    a.abs_op(0x9C, 0x4200)            # STZ $4200 (no NMI)
    a.emit(0xAF, *ram(COUNTER))       # LDA ram (long)
    a.emit(0x1A)                      # INC A
    a.emit(0x8F, *ram(COUNTER))       # STA ram (long)

    a.label("main")
    a.abs_op(0xAD, 0x4212)            # LDA $4212
    a.branch(0x30, "main")            # BMI main (wait for the end of vblank)
    a.label("wait_vblank")
    a.abs_op(0xAD, 0x4212)            # LDA $4212
    a.branch(0x10, "wait_vblank")     # BPL (wait for its start)
    a.emit(0xAF, *ram(COMMAND))       # LDA command
    a.emit(0xC9, 0x01)                # CMP #1
    a.branch(0xF0, "set")             # BEQ set
    a.emit(0xC9, 0x02)                # CMP #2
    a.branch(0xF0, "to_read")         # BEQ to_read
    a.jmp("main")                     # JMP main
    a.label("to_read")
    a.jmp("read")                     # JMP read
    a.label("set")
    set_clock(a, ram)
    a.jmp("done")                     # JMP done
    a.label("read")
    read_clock(a, ram)
    a.label("done")
    a.emit(0xA9, 0x00)                # LDA #0
    a.emit(0x8F, *ram(COMMAND))       # STA command
    a.jmp("main")                     # JMP main
    a.label("rti_stub")
    a.emit(0x40)                      # RTI (unused interrupts)
    return a.resolve(), a.labels


def build_rom(title, map_mode, chip, program):
    code, labels = program
    rom = bytearray(ROM_SIZE)
    rom[0x8000:0x8000 + len(code)] = code
    header = 0xFFC0
    rom[header:header + 21] = title.ljust(21)
    rom[header + 0x15] = map_mode
    rom[header + 0x16] = chip
    rom[header + 0x17] = 0x06         # 1 << 6 KiB = 64 KiB ROM
    rom[header + 0x18] = 0x03         # 1 << 3 KiB = 8 KiB battery RAM
    rom[header + 0x19] = 0x01         # North America (NTSC)
    stub, reset = labels["rti_stub"], labels["reset"]
    for off in range(0xFFE4, 0x10000, 2):
        rom[off:off + 2] = bytes([lo(stub), hi(stub)])
    rom[0xFFFC:0xFFFE] = bytes([lo(reset), hi(reset)])
    rom[header + 0x1C:header + 0x20] = bytes([0xFF, 0xFF, 0x00, 0x00])
    total = sum(rom) & 0xFFFF
    rom[header + 0x1C:header + 0x20] = bytes(
        [lo(total ^ 0xFFFF), hi(total ^ 0xFFFF), lo(total), hi(total)])
    return bytes(rom)


def main():
    here = pathlib.Path(__file__).resolve().parent.parent
    out = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else here
    # The battery RAM of the S-RTC's board is in banks $A0-$BF, the SPC7110's in bank 0.
    srtc = build_program(0xA0, False, srtc_set, srtc_read)
    rtc4513 = build_program(0x00, True, rtc4513_set, rtc4513_read)
    for name, rom in (
        ("nostyra-test-srtc.sfc", build_rom(b"NOSTYRA TEST S-RTC", 0x35, 0x55, srtc)),
        ("nostyra-test-spc7110-rtc.sfc",
         build_rom(b"NOSTYRA TEST RTC4513", 0x3A, 0xF9, rtc4513)),
    ):
        (out / name).write_bytes(rom)
        print(f"wrote {out / name} ({len(rom)} bytes, sha1 {hashlib.sha1(rom).hexdigest()})")


if __name__ == "__main__":
    main()
