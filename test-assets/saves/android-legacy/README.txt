Android ARM64 SRAM regression fixtures from Nostyra's own nostyra-test ROMs.
Using the beta cores before removal, run nativeOpen, eight nativeFrame calls
and nativeFlush, then copy save/save.srm from the emulator.

BlastEm b910633a2564a167939891c1c66b8b8de0c6f22f with blastem-android.patch
nostyra-test.gen, fresh save, 16384 bytes. xxd -l 16 blastem-gen.srm
00000000: ffa5 ff00 ff00 ff00 ff00 ff00 ff00 ff00  ................
Seeding 40 a5 instead left that two-byte file unchanged. A fresh save after
60 frames was identical to the eight-frame dump. This differs from Genesis
Plus GX's compact counter and signature. Preserve the original without conversion.

Gearsystem 4443fc0e266a24ac77904b8bf2e2dfa28e11020d with gearsystem-sram.patch
nostyra-test.sms and nostyra-test.gg, both seeded with 40 a5, each emitted
32768 bytes starting with 41 a5 and padded with ff.
