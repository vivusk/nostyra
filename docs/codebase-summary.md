# Codebase summary

| Path | Purpose |
|------|---------|
| `apps/runner` | `nostyra-runner` binary (plays one ROM with one core) |
| `apps/launcher` | `nostyra-launcher` desktop app: React UI (`src/`) + Tauri backend (`src-tauri/`) |
| `crates/libretro-host` | core loading + hand-written libretro FFI |
| `crates/nostyra-core-kit` | What our own cores share: the libretro boundary (`Machine`, `export_libretro_core!`), save states (`SavedState`, `StateCodec`), the local time and the benchmark. To compare a core with the one it replaces: `cargo run --release -p libretro-host --example compare_cores -- <core> <core> <rom>` |
| `crates/nostyra-snes` | Our own SNES libretro core in Rust (`nostyra_snes_libretro`). Experimental: not in the core registry yet, Snes9x stays the SNES core. Cartridge chips are in `src/chips`: SA-1, SuperFX, DSP-1 to DSP-3, CX4, S-DD1, SPC7110 (with clock), OBC1, S-RTC and ST010 work without extra files; DSP-4, ST011 and ST018 run the user's own firmware (`dsp4.rom`, `st011.rom`, `st018.rom` in the libretro system directory, or appended to the ROM) and refuse to load without it. SA-1, SuperFX, DSP-1, CX4 and S-DD1 are checked with one real game each against Snes9x, DSP-3 against a published bus recording, the other chips only with self-written programs; Snes9x save states cannot be loaded, its `.srm` files can. Try it with `nostyra-runner --core`; speed: `cargo run --release -p nostyra-snes --example bench -- <rom>` |
| `crates/nostyra-nes` | Our own NES libretro core in Rust (`nostyra_nes_libretro`). Experimental: not in the core registry yet, Mesen stays the NES core. NTSC, PAL and Dendy consoles, Four Score, the common cartridge boards (`src/boards`) and their sound chips (`src/expansion_audio`); any other board is refused. Checked with 13 real games against Mesen and FCEUmm (NROM, MMC1, UxROM, CNROM, MMC3, MMC5, AxROM, MMC2, a VRC6 game converted to mapper 16, Namco 163, FME-7), the other boards only with self-written programs. Its `.srm` files work in both (exchanged each way with Zelda, Kirby's Adventure and Megami Tensei II). Try it with `nostyra-runner --core`; speed: `cargo run --release -p nostyra-nes --example bench -- <rom>` |
| `crates/nostyra-cpu-6502` | The NMOS 6502 for our own cores, with undocumented opcodes and a decimal mode that a machine switches on or off. Knows nothing about the NES: the machine implements its `Bus` |
| `crates/video-renderer` | wgpu frame presentation |
| `crates/hw-render-gl` | OpenGL backend for cores that render on the GPU: hidden SDL3 GL context, framebuffer, readback |
| `crates/cloud-sync` | Save manifests, backups, three-way sync, Google Drive and Local folder providers for desktop paths, Android document trees, and iOS security-scoped folders |
| `apps/launcher/src-tauri/src/mobile_game_session.rs` | Shared Android and iOS session, input, states, save checkpoints and rewind |
| `crates/ios-native-bridge` | Swift plugin for Files, security-scoped ROM/sync bookmarks, coordinated staging, Keychain storage (RA + Drive), native Metal/UIKit game screen, and the iOS game session C interface |
| `apps/launcher/src-tauri/src/mobile_library_scan.rs` | Android and iOS document trees feed the shared scanner through the native plugin, using the platform catalog and bundled DATs |
| `apps/launcher/src-tauri/src/mobile_local_folder_account.rs` | Verifies folder access and connects the Android SAF / iOS Files sync bridge to the active save owner |
| `crates/rewind-ring` | Memory-capped save-state history for rewind on desktop, Android, and iOS |
| `crates/audio-output` | SDL3 audio with dynamic rate control |
| `crates/input-mapping` | SDL3 gamepad/keyboard → libretro joypad + analog sticks, pointer state (DS touch screen, Wii Remote pointer) |
| `crates/storage-db` | launcher SQLite database: schema migrations + repositories |
| `crates/game-library` | ROM folder scan, header-aware CRC32/SHA1 (streamed for large files), No-Intro / Redump DAT matching (hash, disc serial, DS game code, GameCube / Wii game ID), multi-file disc games |
| `crates/disc-image` | disc images without loading them: cue/gdi/m3u sheets, sectors (raw, ISO, CHD incl. GD-ROM and DVD, DiscJuggler CDI, CISO `.cso`, LZ4 ZSO `.zso`), ISO9660 paths, PlayStation disc id + serial, PlayStation 2 disc id (`SYSTEM.CNF` `BOOT2` serial, `VMODE`), Dreamcast IP.BIN, PSP disc id (`PARAM.SFO`, `UMD_DATA.BIN`), PBP kind (PS1 / PSP), GameCube / Wii disc headers (ISO, CISO, GCZ, WIA, RVZ, WBFS) and `.dol` / `.elf` programs, serial rules per system |
| `crates/rom-patch` | soft-patching: IPS / UPS / BPS applied to the ROM in memory |
| `crates/http-download-util` | shared HTTPS client (timeouts, offline switch), size-capped downloads |
| `crates/config-layers` | gameplay settings: TOML layers (global → system → core → game), merge, validated writes |
| `crates/artwork-cache` | libretro-thumbnails lookup, cover/hero download, re-encode, atomic cache |
| `crates/netplay-wire` | netplay input on the wire (`NetplayInput`: buttons + 4 axes, ≤ 16 bytes), serde only, builds for wasm32 |
| `crates/netplay-session` | netplay (M20): room REST client (`rest`), session env, compatibility fingerprint, lobby protocol + state machine, save / state sync transfer, ggrs rollback driver and matchbox WebRTC socket thread (`native`, runner only) |
| `apps/netplay-server` | self-hosted signaling server (rooms, codes, tokens, TURN credentials, matchbox WebSocket signaling); never shipped in the zip |
| `deploy/netplay-server` | Docker compose (netplay-server + coturn), nginx snippet, `.env.example`; see [deployment guide](deployment-guide.md#netplay-server) |
| `crates/achievements` | RetroAchievements: vendored rcheevos behind a safe single-thread `rc_client` wrapper, HTTP transports (real + fake), login, credentials, offline unlock journal; used by the runner (session, overlay) and the launcher (Settings login, Achievements tab, startup journal flush) |
| `test-assets/achievements` | fake RetroAchievements sets for the test ROMs (one achievement + one leaderboard on each ROM's RAM frame counter), generated by `generate-fake-sets.py`; used by tests through `NOSTYRA_RA_FAKE_SERVER`, never by users |
| `test-assets/states` | Android and desktop save state fixtures for Snes9x and Genesis Plus GX |
| `test-assets/saves/android-legacy` | SRAM written by older Android beta cores for compatibility tests |
| `test-assets/roms` | self-written GPLv3 test ROMs (`nostyra-test.sfc`, `.nes`, `.gb`, `.gbc`, `.gba`, `.gen`, `.sms`, `.gg`, `.sg`, `.z64`), PlayStation test discs (`nostyra-test-psx*.cue/.bin/.m3u`), the Dreamcast test program and discs (`nostyra-test-dc.elf`, `nostyra-test-dc*.gdi/.cue/.m3u`), the PSP test program and containers (`nostyra-test-psp.elf/.iso/.cso`, `nostyra-test-psp/EBOOT.PBP`) the DS test ROMs (`nostyra-test.nds` homebrew, `nostyra-test-save.nds` retail-like with an EEPROM save), the GameCube / Wii test programs (`nostyra-test.dol`, `nostyra-test-wii.dol`), the Atari test ROMs (`nostyra-test.a26`, `.a78`, `nostyra-test-7800.bin`, `.o`, `.lnx`) and the PlayStation 2 test program + disc (`nostyra-test-ps2.elf`, `nostyra-test-ps2.iso`; its real-core tests need your BIOS, see [PlayStation 2](user-guide.md#sony-playstation-2)) |
| `third-party/libretro` | vendored `libretro.h` (MIT) |
| `third-party/rcheevos` | vendored [rcheevos](https://github.com/RetroAchievements/rcheevos) v12.5.0 (MIT), `include/` + `src/` unmodified, compiled by `crates/achievements/build.rs`; see its `SOURCE.txt` |
| `third-party/libretro-database` | bundled No-Intro DATs (SNES, NES, GB, GBC, GBA, N64, NDS, Mega Drive, Master System, Game Gear, SG-1000, Atari 2600, 7800, Lynx), the Redump PlayStation, PlayStation 2, Dreamcast, PSP, GameCube and Wii DATs + `metadat/` attribute DATs (CC-BY-SA-4.0), refreshed by `scripts/update-libretro-dat.*` |
| `assets/fonts` | Noto Sans Regular + Bold v2.015 (unhinted TTF, SIL OFL-1.1, `OFL.txt` alongside; source and hashes in `SOURCE.txt`), embedded in the runner for the achievement overlay text, rasterized with [fontdue](https://github.com/mooman219/fontdue) 0.9.4 (MIT OR Apache-2.0 OR Zlib) |
| `third-party/slang-shaders` | bundled CRT and LCD shader presets (crt-easymode, crt-geom, crt-lottes, zfast-lcd) from libretro/slang-shaders, unmodified; see its `SOURCE.txt` |
