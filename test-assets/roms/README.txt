nostyra-test.sfc — Nostyra SNES test ROM
=========================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE). Redistribution in this
         repository and in CI is permitted by that license.
Source:  ./src/build-nostyra-test-rom.py (Python 3, no external toolchain;
         output is byte-for-byte reproducible)
Rebuild: python test-assets/roms/src/build-nostyra-test-rom.py

What it does (each feature backs a runner test):
- Video: backdrop color ramps with a frame counter (deterministic frames).
- Input: holding any joypad button sets the blue channel (unpressed: blue = 0).
- Audio: SPC700 plays a ~440 Hz square wave on voice 0.
- SRAM: 2 KiB battery RAM; byte 0 is a boot counter (+1 per reset), so a
  correctly persisted .srm increments across runs.

Format: 32 KiB LoROM, NTSC, header title "NOSTYRA TEST ROM", no copier header.
Note: Snes9x logs "LoROM: Corrupt" for this ROM. That label only means the
size is below 1 Mbit (Snes9x prints sizes in Mbit); the checksum is reported
OK and the ROM runs correctly.

Why not the 240p Test Suite (first choice in the M0 plan)?
- Its code is GPLv2-or-later (compatible), but the SNES build embeds artwork
  taken from commercial games (e.g. sonicback.bmp, fireshark.bmp, kiki.bmp),
  which the GPL notice cannot license. Project rule: no copyrighted assets in
  the repo. No prebuilt SNES ROM is published in its git repo either.
- Plan fallback applied: self-written minimal ROM. Developers may still use
  the 240p Test Suite locally for manual video/lag tests (do not commit it).

nostyra-test-srtc.sfc / nostyra-test-spc7110-rtc.sfc — Nostyra SNES clock test ROMs
===================================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-snes-clock-roms.py (Python 3, no external
         toolchain; output is byte-for-byte reproducible, the script prints both
         SHA1s)
Rebuild: python test-assets/roms/src/build-nostyra-test-snes-clock-roms.py
SHA1:    nostyra-test-srtc.sfc        fbb2f7f5a92d53c7947bdd04a5f70e954b9c1c36
         nostyra-test-spc7110-rtc.sfc 49ca007c0890821be26cc11220ab4bab7c85ce0c

What they do (they back the test that Snes9x and nostyra_snes keep their clocks
in separate files and share the battery RAM):
- Clock: the first declares an S-RTC, the second an SPC7110 with an RTC-4513.
- SRAM: 8 KiB battery RAM used as a mailbox: byte 0 is a boot counter (+1 per
  reset), byte 1 a command of the test (1 = set the clock from the digits at
  $10, 2 = read it to $20), cleared when done. The digits are listed in the
  build script.
- Video: black; no sound.

Format: 64 KiB HiROM, NTSC. No SPC7110 data: only its clock is used.

nostyra-test.nes — Nostyra NES test ROM
=======================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-nes-rom.py (Python 3, no external toolchain;
         output is byte-for-byte reproducible, the script prints its SHA1)
Rebuild: python test-assets/roms/src/build-nostyra-test-nes-rom.py

What it does (each feature backs a runner test on the mesen core):
- Video: the backdrop colour cycles through 12 hues, one step per frame.
- Input: holding any joypad-1 button switches to the brighter colour row.
- Audio: APU pulse 1 plays a ~440 Hz square wave.
- SRAM: 8 KiB battery PRG-RAM; byte 0 is a boot counter (+1 per reset),
  byte 1 a constant marker ($A5); nothing else is written.

Format: iNES, mapper 0 (NROM-128), 16 KiB PRG + 8 KiB zero-filled CHR (no
artwork), battery, vertical mirroring. 24 592 bytes.

nostyra-test-eeprom.nes — Nostyra NES test ROM with an EEPROM
=============================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-nes-eeprom-rom.py (Python 3, no external
         toolchain; output is byte-for-byte reproducible, the script prints its
         SHA1)
Rebuild: python test-assets/roms/src/build-nostyra-test-nes-eeprom-rom.py
SHA1:    e349021e6a91ebf64749a54d982a5cc3099f22c7

What it does (backs the save exchange between mesen, which keeps such an EEPROM
in <content>.eeprom256, and nostyra_nes, which offers it as battery RAM):
- Boot: copies the 256-byte serial EEPROM (24C02) to work RAM $0300-$03FF, then
  writes $5A to $0010.
- Input: each press of a joypad-1 button adds 1 to EEPROM byte 0 and writes the
  marker $A5 to byte 1. Without a press nothing is written.

Format: NES 2.0, mapper 16 submapper 5, 16 KiB PRG + 8 KiB zero-filled CHR (no
artwork), battery, 256 bytes PRG-NVRAM. 24 592 bytes.

nostyra-test.gb / nostyra-test.gbc — Nostyra Game Boy / Game Boy Color test ROMs
==================================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-gb-rom.py (Python 3, no external toolchain;
         output is byte-for-byte reproducible, the script prints both SHA1s)
Rebuild: python test-assets/roms/src/build-nostyra-test-gb-rom.py
SHA1:    nostyra-test.gb  91e9250a51dc70052effac29faf180dfaa5285b6
         nostyra-test.gbc 7da657f63d47836df9acfed01f385a685b8f0ada

What they do (each feature backs a runner test on the mgba core):
- Video: the background colour changes every frame (DMG: BGP register; CGB:
  BG palette 0 colour 0).
- Input: holding any joypad button switches palette.
- Audio: channel 1 plays a ~440 Hz square wave.
- SRAM: 8 KiB battery RAM; byte 0 is a boot counter (+1 per reset), byte 1 a
  marker ($A5); a fresh cart (all $FF) is initialised on first boot.
- Clock: the .gb ROM is MBC3+TIMER+RAM+BATTERY and latches the clock every
  frame (mGBA keeps it in RETRO_MEMORY_RTC, saved by the runner as rtc.bin);
  the .gbc ROM is MBC1+RAM+BATTERY (no clock).

Format: 32 KiB, title "NOSTYRA TEST", CGB flag $00 (.gb) / $80 (.gbc). Only
the first 4 bytes of the Nintendo logo are present (what mGBA checks).

nostyra-test.gba — Nostyra Game Boy Advance test ROM
====================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-gba-rom.py (Python 3, no external toolchain;
         output is byte-for-byte reproducible, the script prints its SHA1)
Rebuild: python test-assets/roms/src/build-nostyra-test-gba-rom.py
SHA1:    0d3d359e9339c6b522794abe14736de476f1e313

What it does (each feature backs a runner test on the mgba core):
- Video: the backdrop colour takes the frame counter every VBlank.
- Input: holding any key sets the blue bits.
- Audio: DMG channel 1 plays a ~440 Hz square wave (PSG at 100 %).
- SRAM: battery SRAM at 0x0E000000; byte 0 is a boot counter, byte 1 a marker
  (0xA5). The game code "ZNOS" has no mGBA override, so mGBA detects SRAM on
  the first access (its save buffer is reported as 128 KiB until then).

Format: 64 KiB, ARM branch at the entry point, header byte 0xB2 = 0x96 and
complement checksum; the Nintendo logo area is zero.

Note (all three): with a user boot ROM / BIOS in the data folder's system/
directory (gb_bios.bin, gbc_bios.bin, gba_bios.bin; mGBA's "use BIOS" option
defaults to ON), the boot ROM checks the full logo and these ROMs hang. The
runner tests use empty temporary system directories.

nostyra-test-psx.cue/.bin, nostyra-test-psx-disc2.cue/.bin, nostyra-test-psx.m3u
====================================================================================
Nostyra PlayStation test discs

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-psx-disc.py (Python 3, no external toolchain;
         hand-assembled MIPS R3000; output is byte-for-byte reproducible, the
         script prints both SHA1s)
Rebuild: python test-assets/roms/src/build-nostyra-test-psx-disc.py
SHA1:    nostyra-test-psx.bin       a8757ddc911ec9ca13c6885a66700d86125a6ab8
         nostyra-test-psx-disc2.bin 65d41179d626e2d8b1d539aebd4475f973a8b11a

What they do (each feature backs a runner test on PCSX ReARMed, HLE BIOS):
- Video: 320x240 NTSC; every VBlank a full-screen fill takes 8 x the frame
  counter as red (consecutive frames differ); disc 2 adds a blue base.
- Input: pad 1 is read straight from the serial port each frame: Cross sets
  green, L2 sets blue.
- Audio: SPU voice 0 loops one ADPCM block (a loud square wave).
- Multi-disc: the .m3u lists both discs (serials NSTY-00001 / NSTY-00002).

Format: ISO9660 data track, MODE2/2352 Form 1 sectors (EDC/ECC zero), 64
sectors, SYSTEM.CNF + PS-X EXE. Sector 4 holds our own text "Nostyra test
disc - not licensed by Sony Computer Entertainment America", which Nostyra's
PlayStation check and region check look for (PCSX ReARMed logs "missing lic
sector?" and boots anyway). No Sony code or data is used. The runner tests
force the HLE BIOS (pcsx_rearmed_bios=HLE); a real BIOS only adds its boot
logo when enabled in the core.

nostyra-test-psx-cards.exe — Nostyra PlayStation memory card test program
=========================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ../../crates/nostyra-psx/tests/support/card_program.rs (Rust; hand-assembled
         MIPS R3000; output is byte-for-byte reproducible)
Rebuild: NOSTYRA_WRITE_CARD_PROGRAM=1 cargo test -p nostyra-launcher --lib
         mobile_psx_card_program (without the variable: checks the file)

What it does (backs the Android and iOS tests of both PlayStation cores):
- Save: each press of Cross on pad 1 reads a number from both memory cards (bytes
  0x2000-0x23FF) and writes the next one there. Without a press nothing is written.
- Rumble: the small motor of pad 1 turns while Cross is held.
- Video: black; no sound.

Format: PS-X EXE. No Sony code or data.

nostyra-test.gen — Nostyra Mega Drive / Genesis test ROM
========================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-mega-drive-rom.py (Python 3, no external toolchain;
         hand-assembled 68000; output is byte-for-byte reproducible, the script
         prints its SHA1)
Rebuild: python test-assets/roms/src/build-nostyra-test-mega-drive-rom.py
SHA1:    d9f6a72d1da7250037a2ccc389eb9da61f623a3f

What it does (each feature backs a runner test on Genesis Plus GX):
- Video: CRAM colour 0 (backdrop and every pixel of the all-zero planes) steps
  through an 8-colour ramp, one step per VBlank.
- Input: holding Up/Down/Left/Right/B/C on pad 1 adds blue (the runner tests
  press RetroPad B = Mega Drive B).
- Audio: PSG channel 0 plays a ~440 Hz square wave at full volume.
- SRAM: header "RA" battery RAM at 0x200001-0x203FFF; byte 0x200000 is a boot
  counter (+1 per reset), byte 0x200001 a marker (0xA5); a fresh cart (all 0xFF)
  is initialised on the first boot. Genesis Plus GX saves cart RAM up to its
  last non-0xFF byte, so save.srm is 2 bytes.

Format: 128 KiB raw image (No-Intro layout, "SEGA MEGA DRIVE " at 0x100), 3-button
pad, header checksum filled in, no BIOS needed. Committed as .gen so Markdown
tools never treat it as a document; the runner tests copy it to .md, .bin and
.smd (copier layout, made by system_catalog::raw_to_smd) in temp folders.

nostyra-test.sms / nostyra-test.gg / nostyra-test.sg — Nostyra Master System,
Game Gear and SG-1000 test ROMs
==============================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-sega-8bit-rom.py (Python 3, no external toolchain;
         hand-assembled Z80, one program for three targets; output is byte-for-byte
         reproducible, the script prints the SHA1s)
Rebuild: python test-assets/roms/src/build-nostyra-test-sega-8bit-rom.py
SHA1:    nostyra-test.sms bef1cd44322425a6ed41a4d5c8d606f1894598aa
         nostyra-test.gg  d8337b9eb2fd9aeaf49804aaf9b175c3bcad5239
         nostyra-test.sg  a823891f75a0e1ed5f3d8e7ce715b3cf11237c3c

What they do (each feature backs a runner test on Genesis Plus GX):
- Video: a colour that changes every frame. SMS / GG (mode 4): written to CRAM
  entry 0 (every pixel of the all-zero name table) and entry 16 (backdrop).
  SG-1000 (TMS9918): the register 7 backdrop, colours 8-15 only (colour 0 is
  transparent and looks like colour 1, black).
- Input: holding Up/Down/Left/Right/1/2 on pad 1 changes the colour (the runner
  tests press RetroPad B = button 1).
- Audio: PSG channel 0 plays a ~440 Hz square wave at full volume.
- Cart RAM (SMS / GG): the Sega mapper ($FFFC bit 3) maps battery RAM at $8000;
  byte 0 is a boot counter (+1 per reset), byte 1 a marker (0xA5); save.srm is 2
  bytes (Genesis Plus GX saves up to the last non-0xFF byte). A 32 KiB ROM gets
  no cart RAM from the core, so these ROMs are 64 KiB. The SG-1000 ROM (32 KiB)
  has no battery RAM: no save.srm is written.

Format: no copier header; SMS / GG carry a "TMR SEGA" header at 0x7FF0 (not needed
without a BIOS). Genesis Plus GX picks the system by file extension: the same
bytes renamed .bin boot as a Mega Drive game (black screen), so 8-bit files must
keep .sms / .gg / .sg.

nostyra-test.z64 — Nostyra Nintendo 64 test ROM
===============================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-n64-rom.py (Python 3, no external toolchain;
         hand-assembled MIPS R4300i with our own 0x40-0x1000 loader; output is
         byte-for-byte reproducible, the script prints its SHA1)
Rebuild: python test-assets/roms/src/build-nostyra-test-n64-rom.py
SHA1:    b0eea59fc49f27ec763c4fd3d4554cdbb520042e

What it does (each feature backs a runner test on Mupen64Plus-Next, with the
GLideN64 OpenGL renderer and with the Angrylion software renderer):
- Video: VI 320x240 RGBA5551, two framebuffers swapped every VI. An RDP command
  list sent straight to DPC_START/END fills the top half red and the bottom half
  blue whose green channel is the frame counter (mod 32): consecutive frames
  differ and an upside-down picture shows.
- Input: controller 1 is read through the PIF every frame: A held turns the top
  half green (the runner tests press RetroPad B = N64 A); stick X > +40 turns the
  bottom half white.
- Audio: AI DMA of a ~500 Hz square wave at 32 kHz.
- Save: EEPROM 4K (Advanced Homebrew Header "ED", save type 1). Block 0 byte 0 is
  a boot counter (+1 per boot), byte 1 a marker (0xA5); a blank EEPROM (all 0xFF)
  counts from 0, so the first boot writes 01 A5. Mupen64Plus-Next keeps EEPROM at
  offset 0 of its 296 960-byte save.srm.

Format: 16 KiB big-endian (.z64) image, entry 0x80000400, title "NOSTYRA TEST",
game code NEDE, no real CRC. Mupen64Plus HLE-boots the PIF and does not verify
the IPL3, so our 15-instruction loader at 0x40 PI-DMAs the payload (ROM 0x1000)
to RDRAM 0x400. It never runs on real hardware. libdragon was not used: its IPL3
(r5+, and an r4 splice) hangs Mupen's dynarec (mupen64plus-core issue #1185). The
runner tests make .v64 / .n64 copies (system_catalog::n64_to_order) in temp folders.

nostyra-test-n64-load.z64 — Nostyra Nintendo 64 load ROM
=========================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-n64-load-rom.py, n64_load_scene.py (what is drawn) and
         n64_load_rsp.py (program of the RSP); Python 3, no external toolchain, output is
         byte-for-byte reproducible, the script prints its SHA1
Rebuild: python test-assets/roms/src/build-nostyra-test-n64-load-rom.py
SHA1:    d6921f7df7de819a58e566fe5e0d667901dedb91

What it does: keeps the units of the console as busy as a demanding 3D game, to measure
the speed of an emulator (tests of nostyra-n64 use it, too). It draws 30 pictures per
second, each with about 4700 triangles and 310000 pixels: a landscape in fog, spheres, smoke
that shines through, small rectangles on top; with textures, bilinear filter, depth and
antialiasing. The CPU calls many small functions and sets up a quarter of the triangles
with the FPU, the RSP transforms and lights 3000 vertices and mixes 32 voices. Nobody uses
the triangles that the RSP sets up. Pictures are counted at RDRAM 0xF0000.

The word at offset 0x1008 of the file is 0. With 1 the program never waits for the next
picture, so that the units have no rest.

nostyra-test-dc.elf, nostyra-test-dc.gdi/.cue (+ "(Track 1-3)" files),
nostyra-test-dc-disc2.gdi (+ tracks), nostyra-test-dc.m3u — Nostyra Dreamcast test
program and discs
=================================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-dreamcast.py with ./src/dreamcast_test_sh4.py
         (SH-4 emitter, ELF writer) and ./src/dreamcast_test_disc.py (IP.BIN,
         ISO9660, GDI and cue writers); Python 3, no toolchain; output is
         byte-for-byte reproducible, the script prints every SHA1
Rebuild: python test-assets/roms/src/build-nostyra-test-dreamcast.py
SHA1:    nostyra-test-dc.elf            5f7631ab06e2fa0060a0c7c4354c27e02ca4ac2d
         nostyra-test-dc.gdi            7d16e1364c214e98db54327f6ea4095be0b34bd0
         nostyra-test-dc.cue            d243534e2a22abbe501cb25bbe6a5100b9e40dbf
         nostyra-test-dc (Track 3).bin  7c461f66799dac686cc29791d54431717d6f38cb
         nostyra-test-dc-disc2.gdi      1d1b8887856fb80b78804fad3df5b711d12bec0e
         nostyra-test-dc.m3u            26544f8b4d4ee5f271c49002f63633d77d4203a5

What it does (each feature backs a runner test on Flycast, OpenGL, HLE BIOS):
- Video: PVR framebuffer 640x480 RGB565 in VGA timing (no TA / 3D). After each
  frame the CPU fills the top half red and the bottom half blue whose green
  channel is the frame counter (mod 32): consecutive frames differ and an
  upside-down picture shows. Disc 2's program draws a magenta bottom.
- Input: the port-A controller is read every frame by Maple DMA (GET_CONDITION):
  A held turns the top half green (RetroPad B = Dreamcast A), the right trigger
  past half turns it yellow, stick X right turns the bottom half white.
- Audio: none written; Flycast still delivers 44.1 kHz silence (~735 frames per
  video frame).

Format: the ELF has one PT_LOAD at 0x8C010000 (Flycast's HLE BIOS copies it and
jumps there). The GDI is a TOSEC-style 3-track GD-ROM: track 1 data (2 KiB
sectors), track 2 audio, track 3 at LBA 45000 holding IP.BIN (hardware id SEGA
SEGAKATANA, product NSTY-00001 / NSTY-00002, area JUE, boot file 1ST_READ.BIN;
the bootstrap area stays zero: no Sega code or data) and a tiny ISO9660 volume
whose 1ST_READ.BIN is the program. The .cue lists the same tracks Redump-style
(density-area REMs); the .m3u lists both GDIs. They never run on real hardware.

nostyra-test-dc-load.elf — Nostyra Dreamcast load program
=========================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-dreamcast-load.py with ./src/dc-load/*.s (the
         program) and ./src/sh4_assembler.py; Python 3, no toolchain; output is
         deterministic.
Rebuild: python test-assets/roms/src/build-nostyra-test-dreamcast-load.py
SHA1:    nostyra-test-dc-load.elf 5002c1264f5b474a016cb10b0d4eaf559b75e0ff

A scene as heavy as a 3D game, to measure emulators and compare their pictures
(nostyra_dreamcast against Flycast): a floor and a sky, turning rings with light and
textures, pictures with holes, smoke in several layers, and work for the processor. The
load changes every 256 frames: usual (8,400 triangles, half a screen of smoke), heavy
(15,000 triangles, 1.5 screens, the processor busy for about 60 % of the time), the limits
(30,000 triangles, 3 screens, the processor always busy) and smoke (3,300 triangles, 6
screens). No input, no sound. The picture depends on the frame counter only.

nostyra-test-psp-load.elf — Nostyra PSP load program
====================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-psp-load.py with ./src/psp_load_program.py (the
         program), ./src/psp_test_allegrex.py and, for its patterns,
         ./src/build-nostyra-test-dreamcast-load.py; Python 3, no toolchain; output
         is deterministic.
Rebuild: python test-assets/roms/src/build-nostyra-test-psp-load.py
SHA1:    nostyra-test-psp-load.elf 6a435c492c84d1f404f6e2dab21f3095bec2f729

A scene as heavy as a 3D game, to measure emulators and compare their pictures
(nostyra_psp against PPSSPP): a town around the eye, most of it outside of the picture;
rings with two lights, worms with eight bones, a cloth that the vector unit waves, smoke in
layers, and work for the processor in a mix of instructions like that of a real game. One
picture for each sixtieth of a second. The load changes every 256 pictures: usual (222 MHz,
0.7 million instructions), heavy (222 MHz, 2.6 million), heavy (333 MHz, 4 million) and
smoke (222 MHz, 0.4 million, and 7 screens of dots). No input, no sound. The picture depends
on the number of pictures only.

nostyra-test-psp.elf, nostyra-test-psp.iso, nostyra-test-psp.cso,
nostyra-test-psp/EBOOT.PBP — Nostyra PSP test program and its containers
=================================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-psp.py with ./src/psp_test_allegrex.py
         (Allegrex/MIPS emitter, import stubs, ELF writer), ./src/psp_test_disc.py
         (PARAM.SFO, ISO9660, CSO, EBOOT.PBP writers) and
         ./src/psp_test_savedata.py (sceUtilitySavedata parameters); Python 3, no
         PSPSDK; output is byte-for-byte reproducible, the script prints every SHA1
Rebuild: python test-assets/roms/src/build-nostyra-test-psp.py
SHA1:    nostyra-test-psp.elf           591d2c9c31523641e98e2869b0c7e3f4f7900e04
         nostyra-test-psp.iso           fe820f87a06eac3be11396e0b0651193d6342f0a
         nostyra-test-psp.cso           d87314e0eb5973222e71a5cc0c6b063d3a9af83d
         nostyra-test-psp/EBOOT.PBP     cdcf24eaac8960573a579b6b24b7c0d7ae568e12

What it does (each feature backs a runner test on PPSSPP, software and OpenGL):
- Video: sceDisplaySetMode(0, 480, 272) + SetFrameBuf(VRAM, 512, 8888). Every
  frame the CPU fills the top half red and the bottom half blue whose green
  channel is the frame counter: consecutive frames differ and an upside-down
  picture shows.
- Input: sceCtrlPeekBufferPositive (analog sampling): Cross held turns the top
  half green (RetroPad B), stick X right turns the bottom half yellow.
- Audio: one stereo channel, a 512-frame square wave (~689 Hz) per frame.
- Save: at boot an AUTOSAVE through sceUtilitySavedata (no dialog, secureVersion
  1) writes PSP/SAVEDATA/NSTY00001DATA00/DATA.BIN + PARAM.SFO on the memory stick
  (Nostyra: the game's save folder).

Format: the ELF has one PT_LOAD at 0x08804000, no section headers (module info
found through p_paddr = its file offset), 5-word import stubs (sceDisplay,
sceCtrl, sceAudio, sceUtility). The ISO is a UMD-style ISO9660 volume (system id
"PSP GAME", UMD_DATA.BIN "NSTY-00001|…", PSP_GAME/PARAM.SFO category UG, title
"Nostyra Test PSP", PSP_GAME/SYSDIR/EBOOT.BIN = the plain ELF); the CSO is CISO v1
of the ISO (2 KiB blocks, raw deflate); EBOOT.PBP is a homebrew eboot (category
MG, DATA.PSP = the ELF, empty PSAR). Tests also build a DVD CHD of the ISO in code.
No Sony code or data; HLE boot only (no firmware).

nostyra-test.nds, nostyra-test-save.nds — Nostyra Nintendo DS test ROMs
========================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-nds.py with ./src/nds_test_arm9.py and
         ./src/nds_test_arm7.py (the two CPU programs) and ./src/arm_emitter.py
         (ARM assembler shared with the GBA builder); Python 3, no devkitARM;
         output is byte-for-byte reproducible, the script prints both SHA1s
Rebuild: python test-assets/roms/src/build-nostyra-test-nds.py
SHA1:    nostyra-test.nds      7e856d85444107df741ff3363fa4527123c14ee0
         nostyra-test-save.nds 367dee0d206481c9b195131055b100aa8624e75e

What they do (each feature backs a runner test on melonDS DS, built-in BIOS and
firmware, direct boot):
- Video: top screen red, bottom screen blue, the frame counter (3 bits) in the
  blue / red channel, a white 3D triangle (one vertex moving) in the top-left of
  the top screen (exercises the threaded 3D renderer).
- Input: any key held turns the top screen green. While the pen is down the
  ARM7 reads the touch-screen controller and the bottom screen shows the touch
  position (red = x / 8, green = y / 8): each quadrant gets its own tint.
- Audio: PSG channel 8 plays a ~440 Hz square wave.
- Save (nostyra-test-save.nds only): 8 KiB EEPROM (game code ZNSB is not in
  melonDS's ROM list); byte 0 is a boot counter, byte 1 a marker (0xA5), read and
  written by the ARM7 over AUXSPI.

Format: nostyra-test.nds is homebrew-style (8 KiB, ARM9 at ROM offset 0x200,
game code ZNSA). nostyra-test-save.nds is retail-like (32 KiB, ARM9 at 0x4000
starting with the decrypted secure-area marker 0xE7FFDEFF twice, entry at RAM +
0x20, logo CRC field 0xCF56): the layout of a decrypted cartridge dump, so it
passes the runner's encrypted-dump check and melonDS's own. The Nintendo logo
area is zero in both (no Nintendo code or data); they never run on hardware.

nostyra-test-load.nds — Nostyra Nintendo DS load ROM
====================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-nds-load.py and the C and assembly files in
         ./src/nds-load; needs clang with the ARM target and ld.lld. Another
         compiler makes another file, so this one stays the reference.
Rebuild: python test-assets/roms/src/build-nostyra-test-nds-load.py
SHA1:    nostyra-test-load.nds 2fe49fd026e044fe55cbb37729bd2427f25e25a4

Works both processors, the geometry engine and the renderer as hard as a big game
does, to measure emulators and compare their pictures (nostyra_nds against melonDS
DS). A new scene begins every 512 frames: a usual game (about 700 polygons, the
ARM9 asleep for a part of each frame), a heavy one (about 1650), one at the limits
of the hardware (about 1900 polygons, 5500 vertices, large translucent layers), and
the heavy one again. No input, no sound. The picture depends on the frame counter
only. At 0x023FF000 it keeps numbers to compare; see ./src/nds-load/hardware.h.

nostyra-test-effects.nds — Nostyra Nintendo DS effects ROM
==========================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  the same files as nostyra-test-load.nds, built with EFFECTS defined.
Rebuild: python test-assets/roms/src/build-nostyra-test-nds-load.py --effects
SHA1:    nostyra-test-effects.nds 82dff818aac0e09f82e499fef1f97499ceb35309

The load ROM with sound and the later parts of the 3D renderer, to measure what each
of them costs and to compare their pictures. A new scene begins every 256 frames:
heavy with sound, the same with shadows, fog, edge marking, smooth borders and wire
frames, the limits of the hardware with sound, the same with those effects, then the
usual game with the effects, in front of a plain and of a drawn rear plane. No input.

nostyra-test.dol, nostyra-test-wii.dol — Nostyra GameCube and Wii test programs
===============================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-gc.py with ./src/gc_test_program.py (the program),
         ./src/gc_test_video.py (VI setup, XFB drawing), ./src/gc_test_dol.py (DOL
         writer) and ./src/ppc_emitter.py (PowerPC assembler); Python 3, no
         devkitPPC / libogc; output is byte-for-byte reproducible, the script
         prints both SHA1s
Rebuild: python test-assets/roms/src/build-nostyra-test-gc.py
SHA1:    nostyra-test.dol     ddc0c3e3ee379be42e8b836481ec0dbb7ce4e8d6
         nostyra-test-wii.dol 2bf099fe233d688c4c208e9f3b216f2886020400

What they do (each feature backs a runner test on Dolphin, HLE boot, Null and
OpenGL renderers):
- Video: VI NTSC 480i, interlaced 640x480 YUY2 XFB written by the CPU: 8 colour
  bars, a frame block that turns white / blue on alternate VI fields (Dolphin
  presents only changed XFBs, so the picture changes every field) and a pad block,
  red, green while GameCube A is held.
- Input: SI channel 0 polls a GameCube pad every field; the raw IN_HI / IN_LO words
  (buttons, sticks, analog triggers) are mirrored into MEM1.
- Audio: AI DMA loop of a 48 kHz square wave (+-0x2000) from the text section (no DSP
  microcode).
- Reset: the PI reset-button state is latched into MEM1 (Dolphin's retro_reset taps
  the reset button; the program has no reboot handler).
- MEM1 debug block at 0x80200000 (read by the tests through RETRO_MEMORY_SYSTEM_RAM):
  "NSTY", VI field counter, SI words, HID4 as set at boot (non-zero in Wii mode),
  PI interrupt cause, reset-seen flag. Offsets: gc_test_program.py and the runner
  suite apps/runner/src/gamecube_wii_real_core/mod.rs.

Format: DOL with one text section at 0x80003100 (entry), 32-byte aligned (Dolphin
refuses unaligned sections). The Wii file is the same program plus one
never-executed `mtspr HID4, r0` word, which makes Dolphin and Nostyra's scanner
treat it as a Wii executable. The GC DOL boots with a PAL/EUR default region in
Dolphin (reports 50 fps while its VI runs NTSC). The Wii DOL never drives the
Bluetooth stack, so the emulated Wii Remote is never polled. No Nintendo code or
data; they never run on real hardware.

nostyra-test-ps2.elf, nostyra-test-ps2.iso — Nostyra PlayStation 2 test program and disc
==========================================================================================

Author:  Nostyra contributors (self-written, 2026)
License: GPL-3.0-or-later (full text in ./LICENSE).
Source:  ./src/build-nostyra-test-ps2.py with ./src/ps2_test_elf.py (EE program on
         the Allegrex/MIPS emitter of psp_test_allegrex.py, plain ELF32 writer) and
         ./src/psp_test_disc.py (ISO9660 writer); Python 3, no PS2SDK; output is
         byte-for-byte reproducible, the script prints both SHA1s and the RA hash
Rebuild: python test-assets/roms/src/build-nostyra-test-ps2.py
SHA1:    nostyra-test-ps2.elf  b69182c7f31cf2609d9af0151d3d7306c82cbf66
         nostyra-test-ps2.iso  aeaa1084e31df8eae43a97385b3d060b7746c311

What it does (each feature backs a runner test on PCEE2, booted through the user's
own BIOS dump: there is no HLE BIOS, so those tests run only where
NOSTYRA_PS2_BIOS_DIR names a folder with a dump; never in the repo or CI):
- Video: SetGsCrt NTSC + GS privileged registers (SMODE2, DISPFB1, DISPLAY1,
  BGCOLOR, PMODE); every VSINT (CSR bit 3, acknowledged by writing it) a
  full-screen sprite is DMA'd to the GIF with a colour that ramps per frame, so the
  picture is non-black and consecutive frames differ.
- RAM: 'NSTY' + the frame counter at EE RAM 0x00108000 (read by the tests through
  RETRO_MEMORY_SYSTEM_RAM and by the fake achievement set at RA $108004).
- No input and no audio (IOP modules are out of scope): the suites assert picture,
  counter, states, reset and the core's files only.

Format: the ELF has one RWX PT_LOAD at 0x00100000 (entry), no section headers,
1 328 bytes. The ISO is a DVD-style ISO9660 volume (PVD system id PLAYSTATION,
volume NOSTYRA_TEST_PS2, SYSTEM.CNF `BOOT2 = cdrom0:\NSTR_000.01;1` + VER + VMODE
NTSC, serial NSTR-00001, the ELF as NSTR_000.01) with root L/M path tables and a
2 MiB zero padding: the PS2 kernel's cdvd driver walks the path table and reads
ahead past the image end, and without both the ELF never starts (M18 spike). The
CHD / CSO / ZSO twins are built from the ISO in test code. RetroAchievements hash
(md5 of "NSTR_000.01" + the ELF) 11f4d27b1591e25cdb2edf0b0e0fdd6b. No Sony code or
data; it never ran on real hardware.

nostyra-test-ps2-cards.elf, nostyra-test-ps2-cards-old.elf — PlayStation 2 memory cards
=======================================================================================

Licence: GPL-3.0-or-later, like the rest of Nostyra; self-written, no PS2SDK
Source:  ./src/build-nostyra-test-ps2-cards.py with ./src/ps2_card_program.py and
         ./src/ps2_test_elf.py; byte-for-byte reproducible, prints both SHA1s
Rebuild: python test-assets/roms/src/build-nostyra-test-ps2-cards.py
SHA1:    nostyra-test-ps2-cards.elf      92a09ece69fd4feecf96b3c717e88a464eeefd6d
         nostyra-test-ps2-cards-old.elf  88e43322845a5a59dfe926a20a92711d79287cad

What they do: go through the functions of the memory card service that is built into the
console (format, open, read, write, seek, list, change, delete, folders), check every
answer, and leave NOSTYRA-TEST/data (3000 bytes) on the card. The first uses the newer
modules (rom0:XMCMAN, rom0:XMCSERV), the other the older ones (rom0:MCMAN, rom0:MCSERV).
The answers that count as right are those of these modules in PCEE2. Green: everything
was right. Red: something was not.
They only work on a card without a format, and stop with red at any other before they
write anything.
RAM: at EE 0x00108000 'NSTY', the frame counter, the order it is at, how many answers
were wrong, the first wrong order, and what was there instead. The build script's
--names lists the orders.
Used by the tests of crates/nostyra-ps2. No Sony code or data; they never ran on real
hardware.

Frame counters in RAM (RetroAchievements tests, M15)
=====================================================

Every RA-capable test program keeps a frame counter at a fixed RAM address, which
the fake achievement sets in ../achievements (generate-fake-sets.py) read at its
RetroAchievements address: NES zero page $01 (hue 0..11), SNES WRAM $7E0000, GB/GBC
HRAM $FF80 (since the first builds); copied from the CPU register every frame since
M15 phase 07: Mega Drive $FF0000 and $FF0001, SMS/GG/SG-1000 $C000, GBA IWRAM
0x03000000, PS1 0x800F0000, N64 RDRAM 0xF0000, Dreamcast 0x8C0F0000, PSP the word
after the tone buffer (0x08805F50), NDS main RAM 0x023F0008, PS2 (M18) EE RAM
0x00108004 (RA $108004; the 'NSTY' magic word precedes it at 0x00108000).
Atari 2600 / 7800 / Lynx (M17): nostyra-test.a26, .a78, -7800.bin, .o, .lnx
===========================================================================

Built by src/build-nostyra-test-atari-roms.py (programs: src/atari_test_programs.py,
shared 6502 emitter src/mos6502_emitter.py, also used by the NES builder).
- 2600: 4 KiB at $F000, real NTSC frame (3 VSYNC + 37 VBLANK + 192 + 30 lines), COLUBK
  luminance steps per frame; fire / up / console Reset (SWCHB bit 0) pick other hues;
  TIA channel 0 tone; frame counter in RIOT RAM $80.
- 7800: 16 KiB at $C000; the .a78 has the 128-byte A78 header, -7800.bin is the same
  image headerless. MARIA DMA on with empty display lists, BACKGRND per frame and
  input (one-button mode), TIA tone, frame counter at $1800. Boots without a BIOS.
- Lynx .o: BS93 homebrew loaded at $0200 (no encryption needed). Lynx .lnx: 64-byte
  LNX header (rotation left, 93C46 EEPROM) + 64 KiB bank 0 booted by the pre-encrypted
  first-stage loader of cc65 (libsrc/lynx/bootldr.s, Karri Kaksonen, zlib licence; the
  52 bytes and the licence text are in src/lynx_boot_loader.py), which copies the test
  program to $FB68. Display at $C000; pens 0 / 15 get a free-running green level, all
  pens red (joystick: blue) per end-of-frame flag; Mikey channel 0 output toggled by
  the CPU for a tone; frame counter at zero page $82. Frame timer 2 = 84 lines (one
  Lynx frame per 60 Hz Handy frame, measured).

Own code and data apart from the cc65 loader bytes; no Atari BIOS or game data.
RetroAchievements counters: 2600 RA $00, 7800 RA $1800, Lynx RA $0082.
