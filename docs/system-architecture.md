# Nostyra — System Architecture

Last updated: 2026-12-28 · Status: M0–M4 + M6–M20 implemented (Windows, macOS, Android, iOS and web; manual checks pending; M16 = web edition, M17 = Atari 2600 / 7800 / Lynx, M18 = PlayStation 2 on PCEE2, M19 = cloud saves, M20 = online co-op netplay, §3.8)

## 1. High-Level View

```
┌──────────────── nostyra (launcher, Tauri 2) ────────────────┐      ┌──────────── nostyra-runner (per game) ────────────┐
│ React UI: Home · Library · What's New · Detail · Settings   │      │ winit window + wgpu renderer (+ librashader)      │
│        │ tauri::command / events                            │ IPC  │ libretro-host ──dlopen──► <core>_libretro.dll/.so │
│ Rust backend: game-library · artwork-cache · storage-db     │◄────►│ audio-output (SDL3 + dynamic rate control)        │
│               config-layers · core-manager · runner-spawner │ JSON │ input-mapping (SDL3 gamepad + keyboard)           │
└─────────────────────────────────────────────────────────────┘ lines│ overlay layer: OSD + pause menu         [M3]      │
                                                                     └───────────────────────────────────────────────────┘
```

**Why two processes**
- Core crash (C code) cannot take down the launcher.
- Emulation loop is isolated from webview scheduling → stable latency.
- Runner is usable standalone: `nostyra-runner --core <path> --rom <path> [--system <id>]` (shortcuts, Steam "Non-Steam game"); without `--system` the ROM is classified like the scanner does (§5.1).

### 1.1 Web edition (M16, Nostyra Online)
```
nostyra.com/play (static files, Chrome / Edge)
┌ page: React UI (same components) ── api/*.ts ── src/backend → @nostyra/backend = backend/web/ (alias) ┐
│   commands in TS (names = Tauri commands) · web-event-bus (same event names / payloads)               │
│   ├─ db worker: sqlite-wasm, OPFS (desktop migrations)   ├─ scan worker: FileReaderSync → wasm classify │
│   ├─ sync worker: cloud-sync as wasm (crates/web-cloud-sync), suspended by JSPI                       │
│   ├─ wasm (crates/web-bindings): identity, DAT, naming, config layers, sidecars, patches             │
│   └─ player: one same-origin iframe per game (player.html + EmulatorJS 4.2.3 core, or                │
│              nostyra-player.html + our own core)                                                     │
└──── FSA handles (IndexedDB): ROM folders (read) · Data folder (OPFS or picked) · sync folder ─────────┘
```
- **Seam:** `api/*.ts` keep their exports and call `invoke` / `listen` / `open` / `assetUrl` of
  `src/backend/index.ts` (contract `backend-contract.ts`), which imports `@nostyra/backend`;
  `vite --mode web` aliases that to `backend/web/` so the web bundle has no `@tauri-apps/*`
  (`check-web-bundle.*` greps it). Desktop-only commands answer "Desktop app only"; the UI
  hides / disables features by `capabilities` flags.
- **Shared rules, not shared processes:** everything that decides a file name or an identity
  (content id, `<rom key> [ID]`, DAT match, disc grouping, config layers + input schema, state
  sidecars, pending-session records) is Rust compiled to wasm, so both editions land on the
  same paths. Details of each part: §5.2.
- **File ownership in a shared Data folder:** shared = `saves/<sys>/<entry>/{save.srm, rtc.bin}`,
  everything our own cores write there (states `nostyra-*` included), `config/core-choices/*.json`,
  `config/**.toml`, `system/` (BIOS), `sessions/pending/*-web.json` (written by the web, imported
  by the desktop). Web-only in the same folders: `web-slot0..9.*`, `web-auto.*`, `save.web.srm`
  (size mismatch), `*.crswap` (browser swap, ignored / cleaned by the desktop); both editions write replaced saves to `cloud/backups/`. Never shared: the
  desktop `nostyra.db` and artwork cache (the web has its own DB and cache in OPFS). No lock between
  the editions (atomic writes, last write wins); one web tab via Web Lock `nostyra-online`.

### 1.2 Mobile sessions

Android uses JNI in `android_game_session_jni`. iOS calls the C ABI
in `ios_game_session_ffi` through the Swift package's `NostyraFFI` target
(`crates/ios-native-bridge/ios/`).
Both use `mobile_game_session` on a single emulation thread. The session owns
the core, state slots, rewind history, input and achievement processing.
Swift consumes borrowed BGRA pixels and interleaved stereo samples before
the next frame. It frees owned error and notice strings with `nostyra_string_free`.
Both platforms preserve the `android-accounts` and `android-states` directory names.

The core of a session is the user's choice for the system (§5.1, *Core choice*;
`mobile_platform_catalog::chosen_mobile_core`), limited to what the app ships:
`ANDROID_OWN_CORES` and `IOS_OWN_CORES` list our cores in the two apps. A choice
this device does not have stays stored, our core plays and the start message says
so once. Our cores use the desktop files on every platform: `nostyra-slotN.*` and
`nostyra-auto.*` in the save folder, never a container. The native game screen asks the
session for the picture file of a slot (`StateSlots::thumbnail`), so pictures follow the same names.

- `mobile_game_saves` applies the desktop save rules (§5.1, *One save, two cores*) to a session: file names of the core,
  the newer of `save.srm` and an EEPROM mirror, a copy before another core plays
  (`<file>.before-import-<core>[-<account>]`, with the account where accounts share the folder;
  another core's copies from before the first sign-in count for every account).
- `mobile_save_checkpoint` writes these files together. Its `pending` marker is JSON with the
  name, presence and time of every file, so recovery needs no core and puts the old times back
  (the newer copy of a save wins, so times are data). The two-byte marker of earlier versions
  is still read. An older app version refuses a JSON marker and loses nothing.
- Memory cards that our cores write themselves (card 2 of Nostyra PS1 and the card of Nostyra GameCube,
  `CoreSpec.visible_save_file`; the Dreamcast's, `card_file_endings`) are written by the app too: at every checkpoint (5 s),
  when the app leaves the foreground and at the end. The core alone writes it one or two seconds after the game has
  saved, too late for an app that is killed. The file is compared with the core's memory each time, because the core and
  a loaded state change them as well. A card the core cannot read is left alone, and the player is told at the start.
- Sticks (`mobile_pad_input`, `AnalogPad`): the **ANALOG** switch plugs in libretro device 517 for both PlayStation
  cores. Only PCSX ReARMed also needs the L3 + R3 chord (`mobile_analog_pad_needs_chord`). With the switch off, a state
  loaded in our core keeps the mode the game had chosen, but the core reads centred sticks: the app passes the axes on
  only while the switch is on, also when the game has turned the sticks on itself.
- Rumble: the session reports the motors of port 1. `GameRumble.kt` / `DeviceMotors.kt` and `RumbleSchedule.swift` /
  `GameRumble.swift` send them to a controller that has motors, else to the phone if it has one. An order lasts 1000 ms and is renewed
  after 500 ms; pause, menu, rewind, background and end stop it. Never felt on real hardware yet.
- Our own cores stay mapped on Android until the app ends (`stays_mapped`): their Rust runtime registers a function for
  the end of the game thread, and Android calls it even if the library is gone, which crashed the app.
- `GameFrameClock` (`GameSpeed.kt`) paces the frames, with 200 ms of sound ready in the `AudioTrack`. At normal speed the
  clock lets a game be late by up to that much and then catches up; it starts over only when the buffer is full. Else a
  few slow frames at the start would cost the cushion for the whole game.
- `GameScreenLayout` chooses the arrangement from the size it is measured with. `Configuration` leaves out the system
  bars before Android 15, which makes an almost square window look wide.
- The host frees its copy of the game file once one of our own cores has loaded it (`CoreSpec::copies_game_file`).
- An interrupted checkpoint blocks sync until the game is saved again. A core that writes its
  save by itself (Handy, Mesen with an EEPROM) lifts the block with a clean exit.
- The ROM is staged as `content.<ext>`, so our NES and Atari cores cannot see a `(Europe)` in
  its file name. They go by the header (NES 2.0, A78) or, on the 2600, by the length of the picture alone.

#### iOS native game screen

`crates/ios-native-bridge/ios/` splits pure layout/input geometry (`NostyraGameLogic`,
tested on macOS via `swift test`) from UIKit integration (`NostyraPlugin`).
`startGame` presents `GameViewController` fullscreen over the Tauri WebView.
`GameEmulationThread` (QoS `.userInteractive`) owns all `nostyra_game_*` calls,
paces frames with `mach_absolute_time`/`mach_wait_until` against `nostyra_game_fps()`
(avoiding 120 Hz/50 Hz drift from `CADisplayLink`), drops video while keeping audio
when >1 frame behind, and blits BGRA textures directly to a `CAMetalLayer`
(`GameMetalView`, nearest-neighbor sampler) without touching UIKit off the main thread.
`GameAudioOutput` feeds `AVAudioEngine` + `AVAudioSourceNode` from a ~100 ms ring
buffer (`GameAudioRingBuffer`) using `.ambient` session category (respects the mute
switch) and pauses on interruptions or headphone disconnects. On `willResignActive`
and `didEnterBackground`, gameplay pauses and checkpoints synchronously via
`nostyra_game_flush()`. Touch controls (`GamePadOverlayView`) share the Android
portrait/landscape/tablet geometry and hide automatically when a `GCController`
gamepad connects.

#### iOS packaging, privacy & release

`apps/launcher/src-tauri/gen/apple/PrivacyInfo.xcprivacy` declares `NSPrivacyTracking = false`,
empty `NSPrivacyCollectedDataTypes`, and the four empirically used required-reason API categories
(`FileTimestamp` `C617.1`, `SystemBootTime` `35F9.1`, `DiskSpace` `E174.1`, `UserDefaults` `CA92.1`).
`Info.plist` sets `ITSAppUsesNonExemptEncryption = false` (standard HTTPS + local AES-GCM cache
protection only), `UIRequiredDeviceCapabilities = [arm64, metal]`, and `CFBundleDisplayName = Nostyra`;
release entitlements are empty (`<dict/>`). iOS releases are built locally with
`scripts/build-ios-release.sh` (verifying signatures, entitlements, core pins, the exact set of core frameworks, and absence of
`ios-bench` / desktop OAuth secrets / test ROMs) and uploaded manually via Transporter or Xcode
Organizer; GitHub Actions workflows never build iOS.

#### Android beta

The Tauri launcher uses Android's Storage Access Framework to scan selected ROM
folders. A native Android activity hosts the libretro session in the app process.
Android bundles ARM64 builds of our own cores and of the desktop's standard cores, except for the systems that only
our own cores play there (Nintendo DS, Nintendo 64, Dreamcast, PSP, GameCube, Wii and PlayStation 2).
The catalog flag `mobile_core_shares_states` selects desktop slot files in the game's
save folder for Snes9x (SNES), Genesis Plus GX (Sega) and our own cores. The other cores use
account-specific containers under `android-states/`.

Cartridge save and RTC writes use a recoverable checkpoint before sync.
Android uses one destination at a time. Google Drive and Local folder both cover in-game saves across supported systems, including clocks, Lynx EEPROM,
the memory cards of PlayStation, Dreamcast, GameCube and PlayStation 2, `wii-saves.bin`, and the saves on the PSP's memory stick (only those: no add-ons,
and one save as one unit, see *One save of a memory stick* in §5.1). Phones automatically sync numbered slots 0–9 and the resume point (`auto.*`)
for Snes9x and Genesis Plus GX, and those of our own cores (`nostyra-slotN.*`, `nostyra-auto.*`) for every system
they play, whichever core is chosen. Local slots are
shared across accounts, except for Lynx, PlayStation and PSP, whose save folders are per account. Web states and other cores’ states stay outside
Android sync. A base manifest also lists cloud files that were out of scope, on phones and on a
desktop with **Also sync save states** off; its `late_names` field records which groups were in
scope, so a file the device has never downloaded is pulled, not deleted in the cloud
(`BaseManifest::knows`). Bases of versions up to 0.7.x lack the field: there a file counts as
known only if the base recorded its local size and time. A state that was changed while the
setting was off and differs from the cloud's is a conflict for the user.

Every exit writes the resume point, so two devices often have one each. If only resume points are in
conflict, the newer one wins on every device without a question (`resume_point_conflicts.rs`: time
in the sidecar, else of the file) and the other goes to the backups. With an in-game save in conflict
as well, the user decides about all of them together. Before play (`SyncOptions::pull_only`) the
executor applies the in-game saves first and downloads states in a second run, so a pull that is
stopped by the 15 s budget has brought the saves; the states left out are in the base as files that
could not be placed.

Google Play services authorizes Drive accounts and Android Keystore protects RetroAchievements credentials.

For Local folder, `SyncTreePlugin.kt` runs document operations on a background executor.
`android_sync_tree.rs` transfers data through private scratch files. The Rust document
provider journals metadata replacements before truncation. The save owner includes
the provider and a stable identity, so confirming a switch preserves pending saves
for the previous owner. See [Android save sync](deployment-guide.md#android-save-sync).

## 2. Repository Layout (Cargo workspace)

```
nostyra/
├── apps/
│   ├── launcher/              # Tauri 2: src-tauri/ (Rust) + src/ (React)       [M1]
│   ├── runner/                # bin: nostyra-runner                             [M0]
│   └── netplay-server/        # bin: signaling server (rooms, tokens, TURN creds, matchbox WS); VPS only [M20]
├── crates/
│   ├── libretro-host/         # libretro FFI, core loading, callbacks           [M0]
│   ├── nostyra-core-kit/      # shared by our own cores: libretro boundary, save states, benchmark; see §3.9
│   ├── nostyra-snes/          # our own SNES core as a libretro cdylib (experimental); see §3.9
│   ├── nostyra-nes/           # our own NES core as a libretro cdylib (experimental); see §3.10
│   ├── nostyra-cpu-6502/      # 6502 for our own cores (NES, Atari); see §3.10
│   ├── nostyra-gb/            # our own Game Boy / Color core as a libretro cdylib (experimental); see §3.11
│   ├── nostyra-gb-sound/      # sound chip shared by nostyra-gb and nostyra-gba
│   ├── nostyra-gba/           # our own Game Boy Advance core as a libretro cdylib (experimental); see §3.12
│   ├── nostyra-sega/          # our own Sega 8/16-bit core as a libretro cdylib (experimental); see §3.13
│   ├── nostyra-atari/         # our own Atari 2600 and 7800 core as a libretro cdylib (experimental); see §3.14
│   ├── nostyra-lynx/          # our own Atari Lynx core as a libretro cdylib (experimental); see §3.15
│   ├── nostyra-psx/           # our own PlayStation core as a libretro cdylib (experimental); see §3.16
│   ├── nostyra-nds/           # our own Nintendo DS core as a libretro cdylib (experimental); see §3.17
│   ├── nostyra-n64/           # our own Nintendo 64 core as a libretro cdylib (experimental); see §3.18
│   ├── nostyra-dreamcast/     # our own Dreamcast core as a libretro cdylib (experimental); see §3.19
│   ├── nostyra-jit-kit/       # writers of machine code (ARM64, x86-64, WebAssembly) and memory for it, shared by nostyra-dreamcast, nostyra-gamecube and nostyra-ps2
│   ├── nostyra-psp/           # our own PSP core as a libretro cdylib (experimental); see §3.20
│   ├── nostyra-gamecube/      # our own GameCube and Wii core as a libretro cdylib (experimental); see §3.21
│   ├── nostyra-ps2/           # our own PlayStation 2 core as a libretro cdylib (experimental); see §3.22
│   ├── video-renderer/        # wgpu frame upload, scaling, shaders             [M0/M3]
│   ├── hw-render-gl/          # OpenGL backend of the hw-render API: hidden SDL3 GL context, FBO, readback [M10]
│   ├── audio-output/          # SDL3 audio stream, resampler, DRC               [M0]
│   ├── rewind-ring/           # rewind history: memory-capped ring of compressed state deltas [M3]
│   ├── input-mapping/         # SDL3 devices → RETRO_DEVICE_JOYPAD / ANALOG (sticks, triggers), pointer state (DS touch, Wii IR), config bindings [M0/M4/M10/M11/M13/M14]
│   ├── ipc-protocol/          # launcher↔runner message types (serde); feature `native` = OS data roots, logs, on-disk game entry lookup; pure part (names, layout, sidecars, `web-*` state stems, pending sessions) builds for wasm32 [M1/M16]
│   ├── storage-db/            # SQLite schema, migrations, repositories        [M1]
│   ├── game-library/          # scanner (walkdir + rayon), storage-db writes, per-system catalogs; identity, metadat index and disc grouping rules via rom-identity; DAT-pending `.bin` resolution [M1/M13/M14/M16/M17]
│   ├── rom-identity/          # identity without a DB (desktop + web wasm32): header-aware hashing (streamed > 32 MiB), single-ROM ZIP, disc identity, DS code, GC/Wii game ID, DAT parse + match, metadat index + metadata lookup, multi-file disc grouping (pure over content-file-source), state content tag, DAT-gated `.bin` lookup + hint [M16/M17]
│   ├── content-file-source/   # std-only: every identity file read + `canonical` path form (OS by default; the web installs a virtual File System Access source per call, case-insensitive like Windows) [M16]
│   ├── web-bindings/          # wasm-bindgen surface for the web edition (catalog + DAT/thumbnail names, scan verdicts, identify + DAT facts + metadat, disc grouping, zip, patch, naming, config text); built by scripts/build-web-wasm.* [M16]
│   ├── rom-patch/             # IPS/UPS/BPS soft-patching (in memory)           [M2]
│   ├── core-manager/          # buildbot core download + atomic install; core system files (all or nothing) [M1/M12]
│   ├── runner-session/        # Tauri-free runner spawn/events/play-time import [M1]
│   ├── cloud-sync/            # cloud saves: sync units, manifests, three-way planner, executor, storage providers [M19]
│   ├── web-disk/              # std-like files, clock and random numbers: std itself on native, calls to the page in wasm [M19]
│   ├── web-cloud-sync/        # cloud-sync for the web edition: JSON requests in, answers out, no wasm-bindgen; built by scripts/build-web-wasm.* [M19]
│   ├── ios-native-bridge/     # Tauri plugin that registers the native iOS game screen (iOS only)
│   ├── http-download-util/    # shared HTTPS client (offline switch), capped copy [M2]
│   ├── artwork-cache/         # libretro-thumbnails index, download, re-encode   [M2]
│   ├── config-layers/         # TOML layers global→system→core→game, merge, write; binding names; staged dir replace; feature `fs` = file I/O, pure parse/merge/edit builds for wasm32 [M3/M4/M12/M16]
│   ├── system-catalog/        # std-only registry: systems, cores, ROM classification, header rules, BIOS status, touch-screen / aiming-pointer rule, web (EmulatorJS) core per system, per-extension probes [M6, M8, M13, M14, M16, M17]
│   ├── disc-image/            # cue/gdi/m3u, CHD (CD + GD-ROM + DVD), CDI, CSO, sector reader, ISO9660 paths, PARAM.SFO, PS1 id + serial, DC IP.BIN, PSP disc id, GC/Wii disc headers (ISO/GCM/CISO/GCZ/WIA/RVZ/WBFS) + DOL/ELF HID4 scan, serial rules, DiscImageProbe, track list + absolute-LBA reads [M8/M11/M12/M14/M15]
│   ├── netplay-wire/          # serde-only `NetplayInput` (buttons u16 + 4 axes i16), `WIRE_VERSION`, `NETPLAY_PORTS = 4`; builds for wasm32 [M20]
│   ├── netplay-session/       # netplay: room REST client (`rest`), session env, fingerprint, lobby protocol + state machine, sync transfer, ggrs driver + matchbox socket thread (`native`, runner only) [M20]
│   └── achievements/          # rcheevos FFI (private `ffi`, the only unsafe), safe single-thread rc_client wrapper, transports (ureq | fake), credentials, offline journal, hashing readers, memory regions, hardcore rules, snapshot schema [M15]
├── assets/fonts/              # Noto Sans Regular + Bold (OFL-1.1), embedded in the runner for the achievement overlay [M15]; Japanese letters of the PSP core; system letters of the GameCube core
├── third-party/libretro/      # vendored libretro.h (MIT)
├── third-party/rcheevos/      # vendored rcheevos v12.5.0 include/ + src/ (MIT, unmodified), built by crates/achievements/build.rs (cc) [M15]
├── third-party/libretro-database/ # No-Intro DATs (SNES [M1], NES [M6], GB/GBC/GBA [M7], Sega [M9], N64 [M10], NDS Decrypted [M13]), Redump PS1 [M8] + Dreamcast [M11] + PSP [M12] + GameCube / Wii [M14] + PlayStation 2 [M18], No-Intro Atari 2600 / 7800 / Lynx [M17] + metadat attribute DATs (developer, publisher, genre, releaseyear, maxusers) [M2], CC-BY-SA-4.0
├── deploy/netplay-server/     # Docker compose (server + coturn), nginx snippet, .env.example [M20]
├── docs/                    # plans/ is local-only (git-ignored)
```

## 3. Runner Internals

### 3.1 Main loop (single emulation thread)
```
loop {
  pump window + SDL events  → update input state
  core.retro_run()          → callbacks fill: frame buffer, audio samples, input polls
  renderer.present(frame)   → wgpu, FIFO (vsync mode) or mailbox/immediate (audio-sync mode)
  audio.push(samples)       → resample with ratio adjusted by buffer fill (DRC)
}
```
- Sync mode auto-selected from display refresh (winit `refresh_rate_millihertz`): vsync base ratio `base = (display_hz / core_fps) × (core_rate / round(core_rate))` (mode selection + vsync DRC only).
  - `|base − 1| ≤ 0.01` → **vsync mode**: timing master = display vsync (Fifo); DRC `ratio = base × (1 + d·(fill − target)/target)`, clamped ±d (d ≈ 0.5%), keeps buffer at target (~64 ms).
  - Otherwise (e.g. 59/61/120/144 Hz, or refresh unknown) → **audio-sync mode**: emulation at core fps, block until queued ≤ target; audio ratio = `core_rate / round(core_rate)` only (no display factor; optional DRC around it). Present once per emulated frame: Immediate → Mailbox → Fifo (warn if display_hz ≤ core_fps; audio wait throttles). `--audio-sync` forces it.

- Run-ahead (M3, `latency.run_ahead_frames` 0–2, single instance): per due frame the real frame runs (video off, audio on) → `serialize` (`RUNAHEAD_SAME_INSTANCE` context, reused buffer) → N−1 hidden frames (AV off) → 1 frame video on / audio off → present → `unserialize`. Catch-up ticks run plain frames for all but the last due frame. SRAM tick, audio pacing and rewind capture see only real-timeline frames. Bypassed while fast-forward, rewind or the pause menu is active; refused for cores with the `INCOMPLETE` serialization quirk and switched off for the session on a serialize error (OSD "Run-ahead unavailable"). Debug log every 10 s: avg/max emulate time per tick (`emulate_time_stats`).
- Serialize plumbing (`libretro-host`): `serialize_into` / `unserialize_from` reuse one buffer, cache `serialize_size` **per savestate context** (M17, `state_size_cache.rs`: `StateSizes{normal, fast}`, `CoreSession::state_size_in(context)` asks `retro_serialize_size` inside `with_context(context)`, so a core whose fast state differs in size works in run-ahead / rewind — ProSystem 49 221 B normal / 83 968 B fast, Stella 1 001 B / 1 MiB; the exact-size check of `unserialize_from` uses the same entry; `reset` keeps both; re-queried for `CORE_VARIABLE_SIZE`), honour `SET_SERIALIZATION_QUIRKS` (`MUST_INITIALIZE` → `SerializeNotReady`), answer `GET_SAVESTATE_CONTEXT` (`NORMAL` for slots, `RUNAHEAD_SAME_INSTANCE` for run-ahead/rewind); `AvEnable{video,audio}` replaces the single skip flag.
- Achievement hooks (M15, only while an achievement session runs, §3.7): `rc_client_do_frame` after every real-timeline frame (`RealTimeline::after_real_frame`) and every fast-forward frame (skipped + preview); run-ahead's hidden frames never reach it (rollback = the real state, so no achievement progress in run-ahead snapshots). `rc_client_idle` on every paused and rewinding redraw; `rc_client_reset` from the menu reset; disc swap → own hash → `begin_change_media`. No session (logged out, disabled, unsupported system) = no hook cost.
- Soft-patching (runner start): `rom-patch::find_patches_for_rom` builds the chain beside the ROM — `<rom stem>.bps`, `.bps1`, `.bps2`, … then `.ups…`, then `.ips…` (unnumbered file optional, numbering stops at the first gap) — and `apply_patch_chain` applies it in order (any failure → unpatched, never half-patched); the patched bytes go to the core via `SessionConfig::rom_data` (cores needing the full path ignore it, with a warning). UPS/BPS verify CRC32s (retried on the headerless image for 512-byte copier headers); a failing chain is logged and the game starts unpatched. Saves stay keyed by ROM name (shared with the unpatched game).

### 3.2 libretro callback context
libretro callbacks are plain C fns without user-data pointers. `libretro-host` stores the active session in a thread-local on the emulation thread (`thread_local! { static CTX: Cell<*mut HostContext> }`), set for the whole session lifetime (load → unload), since env callbacks also fire during `retro_set_environment`/`retro_load_game`. No Mutex (callbacks run inside `retro_run` → deadlock risk). `CoreSession` is `!Send`. One core instance per process — matches the runner model; enforced by a process-wide flag (second load → `SessionAlreadyActive`). Hence the **single-thread rule** for new cores: input and audio callbacks answered off the session thread see no context (input 0, audio dropped), so a core with its own emulation threads runs in its single-thread mode — Dolphin (M14) with the fixed option `dolphin_main_cpu_thread=disabled` (CPU + GPU emulation inside `retro_run`; `serialize` with the GL context current). PPSSPP's render thread only needs the process-wide FBO name (§3.3). Dual core = backlog (process-wide input snapshot + thread-safe audio sink).
Memory maps (M15, `environment_memory_maps.rs`): env 36 `SET_MEMORY_MAPS` deep-copies the descriptors and their `addrspace` strings into `HostContext` (`MemoryMapSnapshot`, `generation()` bumped per call; a core may free its array right after the call); env 42 `SET_SUPPORT_ACHIEVEMENTS` is accepted and only logged (only Snes9x and melonDS DS send it). `CoreSession::{memory_maps, memory_info(id)}` expose them to the achievement session.
Core logging: `retro_log_printf_t` is variadic, so a tiny C shim (`vsnprintf`) formats messages and forwards them to `tracing` (target `core`).
Call order: `retro_set_environment` → `retro_init` → `retro_set_video_refresh/audio/input` → `retro_load_game` → `retro_get_system_av_info` (→ hardware context + `context_reset` for GPU cores, §3.3).

### 3.3 Video
- Software frames: `RGB565` (Snes9x default), `XRGB8888`, `0RGB1555` → converted to RGBA8 on CPU (SNES ≤ 512×478, NES 256×240, GB/GBC 160×144 (256×224 with a Super Game Boy border), GBA 240×160: tiny frames).
- **Hardware rendering (M10)** — cores that draw on the GPU (`SET_HW_RENDER`; Mupen64Plus-Next / GLideN64, Flycast since M11, PPSSPP since M12):
  - *API* (`libretro-host::hw_render`, backend-agnostic, no GL/Vulkan types): `HwContextKind` (`OpenGl` compat, `OpenGlCore{major,minor}`, GLES, `Vulkan`, `Other`), `HwRenderRequest` (kind, depth, stencil, `bottom_left_origin`, …), trait `HwRenderProvider { supports, preferred, create(request, max_w, max_h) }` and trait `HwRenderContext { make_current, framebuffer_id, proc_address, deliver_frame(w, h, &mut dyn VideoSink) }`. `SessionConfig.hw_render: Option<&dyn HwRenderProvider>` only has to live during `load`; the session (`HostContext`) owns the created context.
  - *Environment* (`environment_hw_render.rs`): `SET_HW_RENDER` → `supports`? store the request and fill `get_current_framebuffer` / `get_proc_address` : refuse (the core's `retro_load_game` fails → `HostError::HwRenderUnavailable` → exit 6); `GET_PREFERRED_HW_RENDER` → `preferred`. `video_refresh` with `RETRO_HW_FRAME_BUFFER_VALID` (`(void*)-1`) only marks a frame pending.
  - *Call order* (`core_session_hw_render.rs`, RetroArch's): `retro_load_game` (SET_HW_RENDER) → `retro_get_system_av_info` → `create` at the av **maximum** size → make current → `context_reset` → per frame: make current before **every** core entry (`retro_run`, `serialize`, `unserialize`, `reset`) → after `retro_run` `deliver_frame` of the pending frame → teardown: make current → `context_destroy` (only if `context_reset` ran) → `retro_unload_game` → `retro_deinit` → drop the context → unload the library. A core that asked for a context but never got `context_reset` (failed create) skips `retro_deinit` (GLideN64 crashes there through unresolved GL symbols; the runner exits anyway). FFI calls never hold a `&mut HostContext` (the core re-enters `get_current_framebuffer` from `retro_run` / `retro_serialize`).
  - *OpenGL backend* (`crates/hw-render-gl`, `unsafe` allowed): `SdlGlProvider` serves `OpenGl` with a **compatibility-profile** context (Mupen asks for type `OPENGL`, not `OPENGL_CORE`) and `OpenGlCore ≤ 3.3` with a core one; SDL (video) is initialised lazily in `create`, so software cores never start SDL video. `GlOffscreenContext` = hidden 1×1 SDL3 window (never shown or swapped), swap interval 0, one FBO for the session (RGBA8 texture + `DEPTH24_STENCIL8` renderbuffer, stable id: cores cache it), one pixel-pack buffer. `deliver_frame` = synchronous `glReadPixels` → PBO → map → `VideoFrame { Rgba8888, bottom_up }`, then restores the PBO / read-framebuffer / pack-alignment bindings it touched (a bound PBO would redirect GLideN64's own RDRAM copies). Sync readback costs p95 0.91 ms at 960×720 (spike), so no async ring. `probe_gl_context()` tells tests whether a GL 3.3 context can be made.
  - *Presentation*: the readback lands in the usual `RgbaFrameBuffer` (converter flips `bottom_up` rows, forces alpha 0xFF), so the wgpu presenter, shaders, overlay, thumbnails and headless runs are unchanged. While a GL session is active wgpu never uses its GL backend (`WGPU_BACKEND=gl` → warning, `PRIMARY`); on Windows DX12 presents beside the hidden GL window.
  - *Runner*: one `HwRenderSetup` (wraps `SdlGlProvider`) per run, built before `CoreSession::load` (windowed, headless and `--print-config`) and dropped after the session. Debug builds read `NOSTYRA_FORCE_NO_GL=1` to make `create` fail (process tests for exit 6); release builds ignore it. Window: 3× base height, or 720 logical px when that exceeds 1080 (N64 base 960×720 → 720), capped at 90 % of the monitor.
  - *Framebuffer growth (M11)*: the FBO is allocated at the av maximum (Flycast: square, 1706×1706 at 1280×960). A `SET_SYSTEM_AV_INFO` whose maximum exceeds it calls the required `HwRenderContext::resize` inside the core call (`environment_av_info.rs`; the context is current): `gl_target_resize.rs` swaps the immutable colour texture, re-stores the depth/stencil renderbuffer and the PBO, keeps the **FBO id** (cores cache it) and restores every binding it touched. `SET_GEOMETRY` never resizes; frames are read back at the `video_cb` size. `HwRenderContext::size` is required too. Flycast asks `OPENGL_CORE 3.2` (served by the 3.3 core context; a compat answer would also work).
  - *Core shutdown (M11)*: `RETRO_ENVIRONMENT_SHUTDOWN` is accepted; the next `run_frame` returns `HostError::CoreShutdown(<last core message>)` (Flycast after a fatal emulator error, e.g. "Failed to locate bootfile"), so the runner ends with exit 5 and the reason instead of showing a frozen frame.
  - *PPSSPP (M12)*: asks `OPENGL_CORE 3.1` (served by the 3.3 core context) and renders from its own emulator thread: `get_current_framebuffer` called off the session thread answers a process-wide FBO name (`publish_session_framebuffer`; one session per process), else PPSSPP would draw into the hidden window. A refused `SET_HW_RENDER` that the core survives in software is logged as a warning (`runner_session_config.rs`); `ppsspp_backend=none` (software) is a test-only `--core-option`, never a user fallback (no GL → exit 6 as for N64 / DC). After a failed context creation the core is **kept loaded** (`CoreLibrary::keep_loaded`: no `retro_unload_game` / `retro_deinit`, library leaked) and the runner reports exit 6, then hard-exits (`process_hard_exit.rs`: `TerminateProcess` / `_exit`), because a normal exit with such a core loaded crashes. PPSSPP sends no shutdown message, so `HostError::CoreShutdown` carries the core's last error-level log line (`environment_core_messages.rs`, process-wide: cores log from their own threads), e.g. "[Boot] Failed to load executable: …".
  - *Dolphin (M14)*: asks `OPENGL_CORE 3.3` (= `MAX_CORE`, no host GL change; the driver context stays exactly 3.3, so no compute / SSBO → no bounding box / GPU texture decode, documented limit), renders on the session thread (single core, §3.2), EFB 1× (`dolphin_efb_scale=1`, 640×528; spike readback p95 1× 2.89 ms vs 2× 7.01 ms). New `CoreSpec` flags (default false, all three true only for `DOLPHIN`):
    - `hw_render_required`: Dolphin survives a refused `SET_HW_RENDER` and silently runs its Null backend (black picture). `runner_session_config::fatal_hw_refusal(required, refused, has_context)` turns "loaded, no context, a request was refused" into `HostError::HwRenderUnavailable` with a generic text ("this core needs OpenGL 3.3 hardware rendering…", never the refused kind: the last refused request is `Vulkan`) → `CoreSession::abandon_core` (no `retro_unload_game` / `retro_deinit`, library kept) → exit 6 + hard exit. Unflagged cores keep the PPSSPP warning. `dolphin_renderer=Null` (tests only) sends no request, so it is never refused. Debug hook `NOSTYRA_FORCE_NO_GL=refuse` makes `supports()` false (process test). The flag also gates states (`core_session_core_rules.rs`): a flagged session without a hw context has `states_available() == false`; `serialize_into` / `unserialize_from` → `HostError::StatesNeedHwContext` and `current_state_size` → 0 **without any core call** (Dolphin segfaults in `retro_serialize_size` under Null / Software). The runner refuses cleanly before that: startup resume / `--load-state` (`StartupTarget::states_available`), F4 / menu load, F1 / menu / headless save ("Save states unavailable without hardware rendering"), exit auto-save skipped; run-ahead / rewind are already refused (`Serialized`).
    - `keep_library_loaded`: `FreeLibrary` after any `retro_unserialize` (and after a failed boot) hangs the session thread's exit, so `SessionConfig::keep_library_loaded` keeps the library mapped from the start of `CoreSession::start` (unload + deinit still run). Its DLL-detach / static-destructor phase can also hang a normal process exit, so `main` ends every session of such a core with `process_hard_exit::exit_now` (Windows `TerminateProcess`, Unix `_exit`) after the unload, save writes, IPC `Stopped` and the pending play-session record; `loaded_session_run` flags it just before `CoreSession::load`, so a failed load counts too.
    - `strict_state_version`: see the state guard (§5.1, GameCube / Wii).
  - *Teardown watchdog (M14, all cores)*: `process_hard_exit/teardown_watchdog.rs` (open core issue #520: unload hang). `TeardownGuard` arms on drop and is declared after the value owning the session on each path (after `CoreSession::load` with `EXIT_RUNTIME` for `?` early returns; re-bound after `app.finish()` (now `&mut self`) on the window path and to 0 at the end of `headless_runner::run`); `main` disarms before its own `reporter.finished`. After `TEARDOWN_TIMEOUT` (10 s; debug `NOSTYRA_TEST_TEARDOWN_TIMEOUT_MS` / `_DELAY_MS`) it logs a warning, reports `finished(code, "core teardown timed out")` through the shared `SessionReporter` (`Arc`, started state read at fire time, an atomic "reported" flag so only one side reports: IPC `Stopped` + pending play-session record) and calls `exit_now(code)`; code = the run's own (0 on a normal quit). Not armed during a failed load (keep-loaded covers Dolphin there).
  - *PCEE2 (M18, PlayStation 2)*: asks `RETRO_ENVIRONMENT_SET_HW_SHARED_CONTEXT` (`44 | EXPERIMENTAL`; libretro.h reuses 44 for the plain `SET_SERIALIZATION_QUIRKS`, so after the experimental-bit strip the two are indistinguishable — `environment_callback.rs` answers the shared-context request **before** the strip: false + one info line, `environment_hw_render::shared_context_refused`, no state change), then "tries anyway": captures the frontend's WGL context, creates its **own shared 4.6 context for its GS thread**, asks `OPENGL_CORE 3.3` (accepted on today's context) and delivers frames through `get_current_framebuffer` on the session thread — no host shared-context work. `pcsx2_renderer=opengl` fixed; with GL refused or no provider the core falls back to its own Vulkan readback device (software `video_refresh`, XRGB8888, one extra frame of latency, correct picture), so `hw_render_required` stays false (PPSSPP-style warning only, never exit 6). Upscale 1× (`pcsx2_upscale_multiplier=1`: spike GL 1× run_frame p95 11.7 ms / readback 10.5 ms; 2× p95 31 ms). `pcsx2_skip_duplicate_frames=disabled` (the default makes one `retro_run` wait for a unique GS frame = 2 fields), `pcsx2_frame_limiter=frontend`. `SET_GEOMETRY` 640×480 → 640×448 / 512×448 at boot never resizes the window (same 4:3). Max av 2732×2048 (FBO ~22 MB), 59.94 fps, 48 kHz.
  - *Next backends*: another GL core needs no host change beyond what it asks for (`OpenGlCore` above 3.3 → raise `MAX_CORE` after testing; Dolphin's bounding box would need it). Vulkan (ParaLLEl-RDP, Dolphin) = a new `HwRenderProvider` crate plus the `SET_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE` / `GET_HW_RENDER_INTERFACE` env ids; a zero-copy backend hands a GPU texture to a GPU-side sink through the same `deliver_frame` seam instead of reading back. Context loss / re-init is not handled (we never re-init video).
- **Two screens (M13, melonDS DS)**: software `XRGB8888`, both DS screens composited by the core into one frame (top-bottom 256×384 → window 480×720 by the start-up rule). R3 switches the core's layout (`SET_GEOMETRY` → 512×192 left-right and back). On a base-geometry aspect change the runner resizes a normal window to the start-up size for the new shape (`emulation_main_loop/window_resize_on_geometry.rs`: `resize_target` pure, `apply_geometry` from the av-change hook; `runner_window::window_size_for` shared with start-up); fullscreen / maximised windows, an unchanged aspect (relative < 1e-3) or an unknown previous aspect only re-fit the picture. Generic for every core (others keep one aspect). `SET_ROTATION` stays unhandled (rotated layouts are not offered).
- Upload to wgpu texture, draw fullscreen quad; scaling modes: aspect-correct (8:7 PAR → 4:3), integer scale, stretch.
- Frame texture stored as `Rgba8Unorm`; the plain quad samples an `Rgba8UnormSrgb` view.
- Shader stage (M3): `ShaderStage::{Plain, Chain}`. `video.shader` (`none` | bundled preset | absolute `.slangp`) → librashader `runtime-wgpu` filter chain built on a worker thread (newest request wins); the old chain / plain quad keeps rendering until `poll_shader_load` swaps it in. Build or wgpu validation error → plain quad + OSD "Shader failed". The chain renders through a non-sRGB view of the surface (RetroArch-style UNORM back buffer). The device requests only the optional features the adapter offers. librashader's pipeline cache needs `PIPELINE_CACHE` (Vulkan only), so it is effectively off on DX12/Metal.
- Bundled presets (`config_layers::BUNDLED_PRESETS`, file paths from `bundled_preset_rel_path`, upstream layout): `crt/` (crt-easymode, crt-geom, crt-lottes) and `handheld/` (zfast-lcd, M7).
- Bundled presets lookup (runner): `--shaders-dir` (launcher passes `<resource_dir>/shaders`) → `NOSTYRA_SHADERS` → `shaders/` beside the exe → repo `third-party/slang-shaders` (debug builds only).
- Overlay layer (M3): one CPU-rasterised RGBA canvas at output resolution (OSD status in the 5×7 font ×1/×2/×3 by output height; pause menu and achievement overlay in Noto Sans; thumbnails blitted CPU-side), uploaded only when it changes and alpha-blended **after** the shader pass, so OSD text and the pause menu are never CRT-filtered.
- Achievement overlay (M15): per redraw one canvas = pause menu (with the Achievements page) **or** the composed overlay (`achievement_overlay/overlay_composer.rs`: status line + popups + trackers / indicators), repainted only when the output size, picture rect, status text or a layer revision changes (`None` when nothing shows). Unicode text through `video-renderer` `TtfText` (fontdue 0.9.4, embedded Noto Sans Regular / Bold parsed once per process on first need, glyph cache keyed (face, px, char) bounded 4096, NFC before layout, `.notdef` box for missing glyphs, ellipsis / wrap) blended with `OverlayCanvas::blend_mask`; badges 64×64 RGBA blitted nearest-neighbour. Sizes scale with output height (popup text h/40, list h/45).

### 3.4 Audio
- Core output: int16 stereo at the core's rate (Snes9x ~32040.5 Hz fractional, Mesen 48 000 Hz, mGBA 131 072 Hz GB/GBC and 65 536 Hz GBA, Genesis Plus GX 44 100 Hz at 59.92 fps, 735/736 frames per video frame; Mupen64Plus-Next 44 100 Hz at 60 fps NTSC). `audio_sample_batch` reports frames consumed even with no sink installed (Mupen pushes audio while `retro_serialize` runs to a safe point and loops until accepted). Device: 48 kHz typical.
- Unlock chime (M15, `audio-output::SoundEffectStream`): 300 ms A5→E6 sine synthesized at 48 kHz mono, fixed gain, on its **own** `SDL_OpenAudioDeviceStream` on the default device (binding a second stream to the runner's device fails; SDL mixes the two logical devices); muted with `achievements.sound = false` and while fast-forwarding.
- SDL3 `AudioStream` opened at `round(core_rate)` resamples to device; ratio set per frame via `SDL_SetAudioStreamFrequencyRatio` = mode base × DRC (vsync: display-factor base; audio-sync: `core_rate/round(core_rate)`; see §3.1). Device paused until first prefill reaches target. No custom resampler unless quality/latency insufficient.

### 3.5 Input
- SDL3 gamepad (uses SDL controller DB; Steam Input passthrough on Deck).
- Bindings (M4): one logical layer, action → 0–2 physical inputs per device, read from config at start (§3.6 sections `input_keyboard`, `input_gamepad`, `hotkeys_keyboard`, `hotkeys_gamepad`). Bound by **position**: keyboard names = winit `KeyCode` variant names (physical scancode), pad names = own snake_case positional names (`south east west north back guide start left_stick … left_trigger right_trigger`), shown with Xbox or Sony labels. `config-layers::input_binding_names` owns every name, the defaults (M3 layout: arrows, Z/X/A/S = B/A/Y/X, Q/W = L/R, Enter = Start, Right Shift = Select; pad south/east/west/north = B/A/Y/X, shoulders, Start, Back = Select, D-pad) and the pad label table; `input-mapping` converts names (`key_names`, `gamepad_input_names`) and builds `InputBindings` (key/pad → joypad mask, key/pad → hotkey; `keyboard_state` keeps the held-key set). Keyboard drives port 1 only; `input_gamepad` applies to every pad. Triggers count past half travel (usable as game buttons or hold hotkeys); left stick → D-pad (`stick_dpad`) for systems without analog sticks.
- Analog sticks (M10; `SystemSpec.analog_sticks: AnalogSticks` since M13 — `None` (default), `Both` = N64, Dreamcast, PSP, GameCube, Wii, PlayStation 2, `RightOnly` = NDS; one enum in `system-catalog`, re-exported by `input-mapping`, `AnalogInputs.sticks`): SDL sticks go **raw** to `RETRO_DEVICE_ANALOG` (index 0 left, 1 right; `-32768` clamped to `-32767`; +Y down as in SDL and libretro) and no host deadzone is applied (the core's own, Mupen 15 % radial). `input_mapping::analog_stick_mode`: `left_stick_dpad` (left stick → D-pad unless `Both`) and `raw_stick_axes` (`RightOnly` → `[0, 0, rx, ry]`: the DS keeps its D-pad on the left stick and gets only the right stick raw, for the core's touch cursor). `PAD_ACTIONS` gained 8 stick actions in M10 and `l3` / `r3` (stick clicks, RetroPad ids 14 / 15, `JoypadButton::{L3, R3}` in `joypad_button.rs`) in M13 → 24 total, in libretro id order: the 16 buttons (`… l2 r2 l3 r3`), then `lstick_up/down/left/right`, `rstick_up/down/left/right`; `l3` / `r3` default to the pad's `left_stick` / `right_stick`, keyboard unbound; keyboard defaults I/K/J/L and T/G/F/H, pad defaults unbound (the pad's sticks already feed the axes). A held key or button gives full deflection and wins over the axis; opposite directions cancel (`input_mapping::analog_stick_input`; action bits: buttons low 16, sticks above, `game_action_bits`). Systems without analog sticks list no stick actions in `pad_actions`, so Controls hides them (SNES still 12 rows) and their analog reply is 0. N64: right stick = C-buttons (core option, threshold 0x4000), Z on `l2` = left trigger, so the hold-hotkey yield rule takes LT from rewind; RT keeps fast-forward.
- Sticks and actions per core: `CoreSpec.analog_sticks` replaces the system's value and `CoreSpec.extra_pad_actions` adds to `SystemSpec.pad_actions` (desktop only; the web edition reads the system's list, phones have rules of their own). `analog_sticks_for` and `pad_actions_for` give what reaches the core that plays: the main loop, netplay start and the netplay fingerprint use them. `pad_actions_of_every_core` gives the rows of the Controls editor. Conflicts between buttons and hotkeys are resolved with the actions of the core that plays. Only Nostyra PS1 differs from its system today: PCSX ReARMed on the desktop still gets the left stick as the D-pad and no raw sticks.
- Rumble (`CoreSpec.rumble`: Nostyra PS1, N64, Dreamcast, GameCube and PS2): `libretro-host/src/environment_rumble.rs` answers `GET_RUMBLE_INTERFACE` for such a core and refuses it for all others. The runner reads `CoreSession::rumble(port)` once per redraw (`emulation_main_loop/rumble_glue.rs`) and tells the SDL pads (`input-mapping/src/pad_rumble.rs`). A pad is told 1000 ms and reminded after 500 ms, so it stops by itself if the runner hangs. Pausing menu, rewind and the end stop it. Online every pad here shakes for the local player only, for a spectator not at all. No setting turns it off. Never felt on a real controller yet.
- Analog triggers (M11, `SystemSpec.analog_triggers`, Dreamcast and GameCube = true; `SdlGamepadManager::new` takes `AnalogInputs { sticks, triggers }`): `RETRO_DEVICE_ANALOG` index 2 (`RETRO_DEVICE_INDEX_ANALOG_BUTTON`) ids L2 / R2 answer the pressure of the pad inputs bound to `l2` / `r2` (`input_mapping::analog_trigger_input`: a trigger gives its travel 0..0x7FFF, a button full travel; a rebind keeps working), and full travel when only the digital bit is held (keys); the digital L2 / R2 bits stay (cores fall back to them). A trigger held when the pause menu closes reads 0 until released. Other systems answer 0 on index 2, as before. Dreamcast pad: `b a y x start` + D-pad + `l2 r2` + left stick (labels A / B / X / Y / LT / RT); both triggers are game buttons, so the hold hotkeys yield on the pad (keyboard keeps them).
- Pointer / touch screen (M13): `RETRO_DEVICE_POINTER` (6, ids X / Y / PRESSED / COUNT / IS_OFFSCREEN) is answered on port 0 only for systems with `SystemSpec.touch_screen: Option<TouchScreenRule>` (others → 0, as for every unknown device). `input_mapping::PointerState { x, y, pressed, offscreen }` (`reply(index, id)`; `fraction_to_pointer` maps 0..1 to −0x7FFF..0x7FFF). Runner `emulation_main_loop/pointer_events.rs`: window events only store the cursor (physical px) and the left button (`CursorMoved`, `MouseInput(Left)`; `CursorLeft`, `Focused(false)` and opening the pause menu release; presses while the menu is open are ignored); once per redraw `update_pointer` maps the cursor over `game_viewport()` (the whole composited frame, which the core expects) with the current `av_info().geometry`, so resizes and layout swaps apply without a mouse move. **Pressed only inside the touch rect**: `touch_rect(rule, w, h)` in frame fractions (`DsBottomScreen`: 2:3 → bottom half, 8:3 → right half, else the whole frame), so a press on the DS top screen is not a touch (the core would clamp it to the bottom edge) and dragging out of the rect releases. The OS cursor stays visible. Pad touch is the core's own joystick cursor (right stick + R2, `touch_mode=auto`: last used of pointer / stick wins); the cursor position is core frontend state, not in the savestate (after a load it stays, under run-ahead N it moves N+1× per frame).
- Wii Remote IR (M14): `TouchScreenRule::WiiRemoteIr` on `WII.touch_screen` (field name kept; `TouchScreenRule::aims()` = true) → the same `MousePointer` + port-0 gating; `touch_rect` = the whole frame. Dolphin `dolphin_ir_mode=2` reads `RETRO_DEVICE_POINTER` X / Y (index 0) on the Wiimote's port (P1 → 0) only; PRESSED / COUNT / IS_OFFSCREEN are never read. Aiming rules (`emulation_main_loop/pointer_aim.rs`): cursor over the picture → X / Y over the whole frame; off the picture or out of the window → `offscreen` and x / y = the cursor clamped to the nearest picture edge (no snap to the centre: Dolphin ignores `IS_OFFSCREEN`, so the IR parks at the edge); the OS cursor is hidden only while aiming over the picture with the pause menu closed (the game draws its own pointer; the default `ir_yaw/pitch` make the two drift apart), shown again by `release_pointer` (menu open, focus loss, cursor left). Mouse buttons map to nothing (A / B stay on pad / keyboard). With Dolphin player 2 has no IR and pad-only players cannot aim (right stick = Remote tilt in mode 2); with Nostyra GameCube the right stick points, too (§3.21). DS touch behaviour is unchanged.
- GameCube / Wii pads (M14, `port_devices` `[JOYPAD, JOYPAD, NONE, NONE]`, 2 players): GC = A / B / X / Y, Start, D-pad, `r` = Z, `l2` / `r2` = analog L / R (`analog_triggers`, index 2), `l3` / `r3` = their digital light press, left stick + C-stick (`AnalogSticks::Both`). Wii (`dolphin_wiimote_default_device=nunchuk` turns the same JOYPAD into Remote + Nunchuk): A / B, Nunchuk C / Z = `x` / `y`, 1 / 2 = Start / Select, − / + = L / R, shakes = `l2` / `r2` (digital), Home = `r3`, Nunchuk stick = left, Remote tilt = right. Both systems list `l2` + `r2`, so the pad's LT / RT hold hotkeys yield (`input_conflicts`); `dolphin_hotkey_sideways_toggle` is off (L3 is a game input). Labels come from `pad_labels` (Controls shows `A` rather than `A (A)` when the names match).
- NDS pad (M13): `b a y x select start` + D-pad + `l r` + `r2` ("Touch (stick cursor)") + `l3` ("Microphone (blow)", `mic_input=blow`, hold) + `r3` ("Swap screens") + `rstick_*` ("Cursor …"). R2 is a game button, so the pad's RT fast-forward hold yields (`input_conflicts`, silent); LT rewind and the keyboard hotkeys stay. melonDS DS has no lid here; Nostyra DS has one.
- PSP pad (M12): `b a y x select start` + D-pad + `l r` + left stick (labels ✕ / ○ / □ / △ / L / R / Stick …; PPSSPP's own 0.15 deadzone), no analog triggers; L2 / R2 stay the fast-forward / rewind hold hotkeys.
- Controller port devices (M11, `CoreSpec.port_devices`): the runner calls `retro_set_controller_port_device` for each listed port right after `CoreSession::load` (`CoreSession::set_controller_port_devices`); empty list = no call (existing cores unchanged). Flycast and Dolphin `[JOYPAD, JOYPAD, NONE, NONE]`: without the four calls it connects no pad and no VMU; a `retro_reset` keeps them.
- Fixed inputs (never bindable, rejected by validation and by the launcher): **Esc** (opens / Back in the pause menu, cancels launcher capture), pad **Guide** (opens / Back), and the Select+Start 0.5 s chord on the physical `back` + `start` buttons — so `back` / `start` are refused in `hotkeys_gamepad` (still bindable as game actions). Menu navigation (arrows / Enter / Esc / Backspace; D-pad / south / east) and window close / Alt+F4 are fixed too.
- Conflict rules: per-key validation (unknown name, a fixed input, > 2 entries, wrong type, wrong device) drops that key with a warning naming the layer. After the merge one owner, `config-layers::resolve_input_conflicts` (used by runner and launcher), applies: input on a hotkey and a game action → **hotkey wins** (removed from the action, warning); input on two hotkeys → first in `HOTKEYS` order (`pause_menu save_state select_slot load_state toggle_fullscreen fast_forward_hold rewind_hold turbo_a_toggle toggle_lid`) wins; one input on two game actions is allowed (presses both). The launcher never writes a conflict: `assign_binding` steals the input from its previous holder in the same write.
- Pause menu (M3): Esc, the `pause_menu` binding (default F10; any key or pad input bound to it also acts as Back while the menu is open, after fixed navigation), pad Guide, or Select+Start held 0.5 s (both buttons reach the core during the hold). While open: no `retro_run` (no rewind capture / run-ahead / SRAM tick), queued audio dropped, game input released, last frame presented with its shader under a 60 % dim + panel on the overlay layer (Noto Sans, size from the output height, shrunk until the panel fits; rounded bordered panel, header / footer dividers, highlight pill with accent bar; `menu_panel_painter`, `menu_rows_painter`). Menu = pure state machine (`pause_menu/`) emitting actions: resume, save / load slot (2×5 grid, thumbnails decoded once per open, a menu save updates its cell from memory, overwrite confirm), live options (shader async, scaling, run-ahead, rewind; session-only until "Save for this game" / "Save as default" writes the keys that differ from the resolved config to the game / global layer, "Reset game settings" removes the menu option keys (`MENU_OPTION_KEYS`) from the game layer), reset game (M4: Yes / No question, default No; Yes = SRAM flush → `retro_reset` while paused → rewind history cleared → menu closes, OSD "Game reset"; SRAM and resume point untouched), quit (Yes / No question, default No, Back = No; Yes = window close path). Input goes to the menu before game bindings; keys / pad buttons still held on resume are swallowed / hidden from the core until released; menu repeat 400 ms then 80 ms. Close = pacer reset + audio re-prefill. Play time keeps counting while paused.
- Hotkeys (M0, rebindable on keyboard and pad since M4): default F1 save state, F2 select slot (opens the pause menu straight on the slot grid in `SlotMode::Select`: arrows / D-pad + Enter / A make the slot active and resume with "Slot N · Has state / Empty", Esc / B resume unchanged; previous / next slot hotkeys removed 2026-11-04, old `prev_slot` / `next_slot` config keys are dropped as unknown), F3 load state, F11 fullscreen, F10 pause menu, Esc fixed (M3; Esc no longer quits: quit is in the menu behind a Yes / No question, or close the window / Alt+F4 with no prompt, SRAM flushed); slot + result shown in the window title and, for F1–F3, as an on-screen status ("Slot 3 · Saved", 5×7 pixel font on a dimmed box, bottom-left of the game viewport, 3 s) on the overlay layer (the core frame stays clean). Pad hotkeys fire on press edges (trigger crossings included) through one ordered event stream that reaches the pause menu first; hotkey-bound pad inputs never reach the core. Default pad hotkeys: right trigger fast-forward, left trigger rewind, the rest unbound.
- Fast-forward (held, `fast_forward_hold`): default `` ` `` key (physical key left of 1) or gamepad R2 past half travel (R2 is not an SNES button by default). While held the loop emulates uncapped with frame skip: for 50 ms per redraw the core runs with `GET_AUDIO_VIDEO_ENABLE` = 0 (snes9x skips PPU/APU rendering; frames it still sends are discarded), then one rendered frame is presented (~20 fps preview, few vsync waits); audio goes to a null sink, the title shows "Fast-forward"; on release the wall-clock pacer is reset (no catch-up), the drained audio queue is cleared and re-prefilled to target, and DRC resumes. The same fast-forward branch bypasses the §3.1 frame-due/DRC path.
- Turbo A (`turbo_a_toggle`, press; default keyboard P, pad unbound): toggles auto-fire of RetroPad A on port 0 (`input_mapping::TurboButton`, OR-ed into the snapshot at poll): 3 frames pressed / 3 released (`TURBO_HALF_PERIOD_FRAMES`). The phase counts real-timeline frames only (bumped in `RealTimeline::after_real_frame` and per fast-forward frame), so run-ahead's ahead frames all see the next real frame's phase (exact for run-ahead 1; at 2 the predicted picture may lag one frame at a phase edge, rolled back anyway); restarts with a press when switched on; off at session start, not saved. OSD "Turbo A: On" / "Off".
- Lid (`toggle_lid`, press; unbound on keyboard and pad): folds or opens a console with a lid (`CoreSpec::lid`, §3.17), like the item in the pause menu. Other cores ignore it. OSD "Lid closed" / "Lid open".
- Rewind (held, M3, `rewind_hold`; only with `rewind.enabled`): default Backspace or gamepad L2 past half travel. Every 2nd real-timeline frame (`REWIND_GRANULARITY`) the state (`RUNAHEAD_SAME_INSTANCE` context, reusing run-ahead's serialize of the same frame) goes into `RewindRing`: newest raw state + LZ4 blocks of `newer XOR older`, oldest evicted over `rewind.buffer_mb` (default 64 MiB ≈ 650 s on the test ROM; §3.6). While held, run-ahead and fast-forward are bypassed; per capture due at core fps the ring steps back, the state is restored and one frame runs with video only; OSD "Rewinding" / "Rewind: start of buffer". Release resets pacing like fast-forward. Off for cores with `INCOMPLETE` quirk (OSD on first press) or after a serialize failure; a slot load clears the history.
- Save-state thumbnails (M3): after `slotN.state` + `slotN.json` are written, the clean core frame (no OSD, no shader) is PNG-encoded at native size on a `state-thumbnails` worker thread and written atomically as `slotN.png`; joined on exit. `--load-state N` restores slot N before the first frame (windowed and headless); hidden `--headless-save-slot N` saves after the last headless frame (tests).
- Resume point (M4): reserved pseudo-slot `auto` (`ipc_protocol::StateSlotId::Auto`, files `auto.state/json/png`, never touched by F1–F3 / the slot grid). `EmulationApp::finish()` saves it on every clean exit before the final SRAM flush when `resume.auto_save` is on, the window opened, the loop ended without error and ≥ 600 real-timeline frames ran. Periodic resume point (2026-11-04, `periodic_resume_save` + `emulation_main_loop/periodic_resume_glue`): after each redraw's frames (never under the pause menu) the `auto` slot is also saved every 60 s of wall-clock time (180 s on `psp` / `dreamcast` / `gc` / `wii` / `ps2`), same gates (`resume.auto_save`, states available, ≥ 600 real frames, no pending `--load-state`); wall-clock so fast-forward does not save more often. SRAM + clock are flushed first (sidecar `sram_crc32` matches the `.srm`), the core is serialized on the frame thread (`SaveStateSlots::prepare` → `StateFiles`), sidecar + state + PNG are written in order by the state-thumbnail worker (`queue_files`); `finish()` waits for that queue (`wait_idle`) before the synchronous exit save, so an older periodic point never lands after it. A failed periodic save is logged and waits for the next interval. (`auto_save_on_exit` policy; failure only logged, exit code unchanged; ~6–12 ms debug build). Sidecars (every slot) add optional `sram_crc32` (live SRAM = bytes flushed next) and `rom_patch_crc32` (CRC of the soft-patch chain found — files concatenated in order, so one patch = its file CRC — applied or not). `--load-state auto` / `--headless-save-slot auto`; a failed resume boots fresh with OSD "Could not resume" (success: "Resumed").
- Keyboard events come from winit (window focus); gamepads from SDL (`SDL_WINDOWS_ENABLE_MESSAGELOOP=0`; the video subsystem starts only for an OpenGL core, §3.3, and its hidden window's messages are pumped by winit). Both merge into one snapshot per frame (buttons + 4 axes per port).

### 3.6 Config layers (M3, `crates/config-layers`)
- Files under `<data>/config/`: `global.toml`, `system/<system>.toml`, `core/<core id>.toml`, `game/<system>/<rom key> [<ID>].toml` (same name as the save folder, §5.1). Precedence: CLI flags > game > core > system > global > built-in defaults. Merge = `toml::Table` deep-merge, then `#[serde(default)]` structs; an invalid value is dropped (warning naming the layer) and that key falls back; an unreadable / non-TOML layer is skipped.
- **Graphics** (`video.graphics`: `low`, `normal`, `high`; `GraphicsQuality`): one setting for all systems. `system_catalog::graphics_option` says which option of a core it stands for, and most cores have none: Nostyra PS2 takes `low` and `normal` (§3.22), Nostyra GameCube takes `high` as `2x`, below a resolution that the player chose. A `PlayerOption` with `setting` is a row of the pause menu that reads and writes that key in place of `core_options.<key>`. Phones pass on `low` only, and Settings offers `high` only on the desktop. Netplay rooms ignore it, as they do every option of the player.
- Menu option keys (`MENU_OPTION_KEYS`): `video.shader`, `video.scaling` (`aspect`/`integer`/`stretch`), `latency.run_ahead_frames` (0–2), `rewind.enabled`, `rewind.buffer_mb` (16–512). Defaults: shader `none`, `aspect`, run-ahead 0, rewind off, 64 MiB. A core may start with another rewind size on the desktop (`CoreSpec::rewind_buffer_mb`; `nostyra_n64`: 256 MiB): it lies below every layer, so any value of the player wins, and runner and launcher put it in the same way (`GameRules`). Settings names it next to the built-in default, a game's Settings show the one in effect. The pause menu's "Save for this game / as default" and "Reset game settings" act on these keys and on the options of the core that plays.
- Core options: `[core_options]`, `<libretro option key> = "<value>"`. The menu shows those in `CoreSpec::player_options`, the runner gives the core only values listed there (`runner_core_options`), before `--core-option`. An option the core reads while it runs applies at once, any other from the next start. A netplay room ignores them: all players need the same options.
- Resume keys (M4): `resume.auto_save` (bool, default `true`, read by the runner), `resume.mode` (`ask` / `always` / `never`, default `ask`, read by the launcher).
- Binding sections (M4), all two-level so the flat dotted-key model is unchanged: `[input_keyboard]` / `[input_gamepad]` (actions `b y select start up down left right a x l r l2 r2` + 8 stick actions, M10), `[hotkeys_keyboard]` / `[hotkeys_gamepad]` (the 9 hotkeys). Value = array of 0–2 input names; `[]` = explicitly unbound, absent = inherit; arrays replace on merge, so a game override of one action leaves the others inherited. Built-in defaults (`defaults_table()`) are merged as the lowest layer and never written to `global.toml`; "Reset to defaults" deletes keys. `resolve_config_with_warnings` / `resolve_layers_with_warnings` also return conflict warnings; `set_layer_values` writes several keys in one validated, atomic write. Modules: `input_binding_names`, `input_binding_schema`, `input_conflicts`, `known_key_checks`, `resume_config_schema`.
- System id = the game's registry system (runner `--system`, launcher `games.platform_id`). Core id = `core_layer_id()` (lower-cased `library_name` on the runner, the registry `CoreSpec.id` of the core that plays the game on the launcher: `nostyra_snes`, `snes9x`, `mesen`; a launcher/runner parity test per core keeps them equal). A core that plays several systems shares one `core/<id>.toml`; per-system settings go in `system/<id>.toml`. The game layer path has one owner, `ipc_protocol::game_config_path_for_game`.
- Writes (`set_layer_value`): atomic, unknown keys kept, empty tables pruned, comments **not** preserved (plain `toml`). The runner reads the layers only at start; the pause menu writes the game / global layer, the launcher writes global (Settings) and game (Detail → Settings). Concurrent writes: last write wins.
- Achievements (M15, `achievements_config.rs`): `[achievements]` `enabled` (true), `hardcore` (false), `sound` (true), `leaderboard_popups` (true), `patched_rom_fallback` (true, follow-up §3.7). **Global layer only**: `resolve_layers_with_warnings` strips the table from every system / core / game layer (warning); the launcher refuses a game-scope write and hides the keys from the game view. `hardcore` is honoured only while `achievements::hardcore_ui_enabled()` (§3.7).
- Shared with the web edition (M16 phase 07, pure, no `fs`): `input_catalog()` (Controls catalog), `plan_assign` (assign with steal, `BindingRefused`), `gameplay_config_view` (gameplay / controls split of a scope), `settable_key_refusal`, `reset_controls_edits`; the launcher commands are thin file adapters over them, `web-bindings` the text adapters.
- `nostyra-runner --print-config` prints the resolved JSON incl. binding sections and `resume` (needs `--core` + `--rom`); a launcher test asserts its own resolution (gameplay view ∪ input view) equals it, with a game override and a hand-made hotkey/game conflict.

### 3.7 RetroAchievements (M15, `crates/achievements` + runner `achievement_session/`, `achievement_overlay/`)
- **Library**: rcheevos v12.5.0 vendored unmodified, built with `cc` (defines `RC_CLIENT_SUPPORTS_HASH`, `RC_HASH_NO_ENCRYPTED`; MSVC `/wd4244 /wd4245`); hand-written `extern "C"` declarations, every `#[repr(C)]` mirror checked against C `sizeof` / `offsetof` by a probe library (`ffi_layout_tests`). The crate root is `#![deny(unsafe_code)]` with `#[allow(unsafe_code)] mod ffi` only; trampolines run under `catch_unwind`.
- **One thread rule**: `AchievementClient` (`!Send`) owns the `rc_client_t` on the session thread; every rc_client call, callback, event, memory read and log happens there. HTTP runs on one FIFO worker thread (`request_http_worker.rs`): `server_call` registers the C callback in a session-thread registry `RequestId → PendingCallback` and sends only `Send` data `(id, url, body)`; the worker returns `(id, status, body)`; results are drained before each `do_frame` / `idle`; late / unknown ids are dropped. Transport failure → status −2 with a short body (`offline` / `timeout`, shown as the error text). Badge / icon GETs are low-priority background jobs (run only while the request queue is empty), never through `server_call`. Tests use `RequestDispatch::Inline` (fake answers inside `server_call`, so a set is loaded before frame 1's `do_frame`).
- **Session start** (`achievement_session_start.rs`): `achievements.enabled` → credentials (`NOSTYRA_RA_USER` / `NOSTYRA_RA_TOKEN` read and **removed** from the process env at the top of `main`, else `<data>/achievements/credentials.json`) → `hash_request(spec, path, patched)` (no `ra_console_id` → no session; PS1 `.pbp` → "not available for this format" popup, session inert) → hardcore = `config.hardcore ∧ hardcore_ui_enabled()` (else `rc_client_set_hardcore_enabled(0)`) → user agent `Nostyra/<ver> (<OS> <maj>.<min>) <core stem>/<core ver> rcheevos/12.5` → token login → journal replay job on the worker. Debug builds read `NOSTYRA_RA_FAKE_SERVER=<dir>` (canned `<kind>.json` / `<kind>.status`, `game-hash.txt` = the only known hash) for process tests.
- **Set load waits for memory**: rc_client validates every memref once when a set loads, so `begin_identify_and_load_game` starts on the first frame hook whose regions are `Ready`. `LazyMemoryRegions` (before every `do_frame`): `rc_libretro_memory_init` over the map snapshot, else `SYSTEM_RAM` / `SAVE_RAM` (ids 0 / 2 only; VIDEO_RAM never; GB / GBC / GBA never fall back); rebuilt when the map generation or the ptr / size of ids 0 / 2 changes (mGBA sends maps during frame 1; GPGX shrinks SAVE_RAM); 300 frames without regions → "Achievements unavailable with this core" + unload. Reads are raw (no byteswap). A core that completes its memory in the background is asked for just the bytes of each read, and the check of ids 0 / 2 does not make it finish (§3.18). The info callback reaches the core through a scoped thread-local (`InfoScope`), never a stored pointer.
- **Hashing** (`content_hash.rs`, `ffi/hash_*_reader.rs`): `rc_client_set_hash_callbacks` installs a Rust file reader (std::fs, Unicode paths) and CD reader over `disc-image` (`disc_track_access.rs`: track list for cue / gdi / CHD CD+GD+DVD / CDI / CSO / ISO, rc special tracks → `TrackSelector`, 2048-byte user data at absolute LBA incl. the GD-ROM 45000 offset). Cartridges hash the patched bytes the core runs; discs by path; `.m3u` → first disc; PSP `.pbp` whole file. Disc swap hashes the new disc itself (`content_hash`) and calls `rc_client_begin_change_media` (the identify-and-change variant ignores custom readers).
- **Events** (`achievement_event_routing.rs`, order per pump: request observations → completions → events): unlock → overlay popup + chime + IPC `AchievementUnlocked` + snapshot rewrite; load OK → pending progress applied, snapshot, IPC `AchievementsLoaded`, placard; leaderboard / tracker / challenge / progress → overlay (leaderboards run in hardcore only in v12.5.0); token rejected (login or load) → popup "please log in again in Settings" + IPC `AchievementsLoginExpired` + session stopped; server error / disconnect / reconnect → popups (deduped, queue cap 32).
- **Offline journal** (`pending_unlock_journal.rs`, `<data>/achievements/pending/<unix ms>-<rand>.json`: kind, ids, score, hardcore, game hash, user, unix time): written when the award / leaderboard request is observed **sent**, removed when its answer is delivered or permanently refused (well-formed JSON error < 500; "already unlocked" = delivered); retryable answers (−2, 408, ≥ 500, non-JSON) keep it; a token rejection keeps it and stops the pass. Leftovers are rebuilt with the `rc_api` award / submit builders (+ `seconds_since_unlock`) and replayed at session start (worker) and launcher start (background thread; skipped offline, logged out or while a game runs); other users' entries are kept.
- **Offline sessions** (follow-up, `offline_cache_transport.rs`, `offline_response_cache.rs`, `offline_cache_file_names.rs`, `offline_cache_state.rs`; runner `offline_session_watch.rs`): `runner_backend(ua, data_root)` always wraps the real (or fake) transport in `OfflineCacheTransport`. A 200 answer with JSON `"Success": true` to `login2` / `achievementsets` / `startsession` is stored in `<data>/achievements/offline-cache/<user>/` (`login2.json`, `sets/<m hash>.json`, `sessions/<m hash>.json`; user = URL-decoded `u`, lower-cased, kept to `[a-z0-9._-]` else `~` + hex; hash 1–64 hex chars; `write_atomically`, `login2.json` owner-only on Unix; reads capped at `RESPONSE_LIMIT_BYTES`). Requests without `m=` (`g=` path, `gameid`) are never cached. When inner returns −2 or a gateway status (502/503/504/521–525) the cacheable kinds are answered `200` from the cache; **sticky offline**: after the first such answer to any kind, cacheable kinds skip inner for the rest of the transport's life, while award / submit / ping / downloads always reach inner (so rc_client's own retry delivers them when the network is back). A cached `login2` is served only when the request token equals the cached `Token`; a cached `startsession` gets this user's pending journal unlocks for the hash merged in (`When` = unlock time). Cache miss while offline → −2 with `OFFLINE_NO_CACHE_BODY` (`offline: play once online first`) → popup "RetroAchievements: offline: play once online first"; a load failing with `RC_LOGIN_REQUIRED` after a shown login failure gets no second popup (`SessionRouter.login_failed`). `OfflineCacheState { any_served, set_served }`: `any_served` on any cached answer → `drop_to_softcore("offline")` once; `set_served` only for a cached set with `GameId > 0` or a cached session → popup "RetroAchievements: offline — unlocks will sync when online" once per session (a cached login alone never claims syncing). Both flags are checked twice per pump (after completions are drained and after routing), so the load placard already shows softcore. **`record_unlock`**: a delivered unlock is appended `{ID, When}` to the cached session (`HardcoreUnlocks` if `h=1`, else `Unlocks`; no duplicates; no-op without a cached session): by the decorator on a `Success:true` award (in session and runner replay) and by `replay_pending_unlocks` on `Delivered` (launcher flush, which bypasses the decorator). Cleanup in `credentials_file.rs`: `delete_credentials` (Log out, login expired) removes the whole `offline-cache/`; `save_credentials` clears it unless the previous credentials file is readable and names the same user (case-insensitive). Limits: offline detection waits for the connect timeout (10 s), and a queued journal replay adds one more, so the set loads ~10–20 s after an offline start (earlier triggers missed); an offline disc swap keeps the previous set (`gameid` not cached, `ChangeMedia` failure shows nothing); a cached set is as fresh as the last online start; the token stays usable offline until a replay sees it rejected.
- **Patched-ROM fallback** (follow-up, `achievement_session/patched_rom_fallback.rs`): `PatchedRomFallback::arm` runs in `AchievementSession::start` right after `hash_request` and arms only when the request carries patched bytes (cartridge with a soft patch) and `[achievements] patched_rom_fallback` is on; the original file is hashed there once, before the first frame. The first `(LoadGame, RC_NO_GAME_LOADED)` with a different original hash → `retry_with_original_rom`: remembers the patched hash, `client.set_hardcore_enabled(false)` (+ "Hardcore disabled: patched ROM" when it was hardcore; `follow_client_hardcore` lifts the gates), `begin_load_game(original)`, no placard, pending progress kept. Success → popup "RetroAchievements: patched ROM not recognised — using the original ROM's achievements (softcore)" before the loaded placard; a second `RC_NO_GAME_LOADED` → unknown placard with the patched hash. A patched hash RA knows loads directly (no retry). Offline, the retry is served by the offline cache like any other hash. Discs never carry patched bytes.
- **Progress**: `rc_client_serialize_progress_sized` → hex in the slot / auto sidecar (`StateSidecar.achievements_progress`); `SaveStateSlots::load` returns it; absent → `deserialize(NULL)` (reset); a load while the set is still loading (or not yet requested) keeps it as pending progress applied on load completion (last wins). The rewind ring stores one raw progress blob per capture (follows pops, counted in `rewind.buffer_mb`).
- **Hardcore gate** (behind `achievements::HARDCORE_UI_ENABLED = false`; debug `NOSTYRA_RA_HARDCORE_UI=1`): shared `HardcoreGate` (`hardcore_gate.rs`) checked first in `SaveStateSlots::load` (F4, menu) and in startup / `--load-state` loads (no file read, no core call); rewind captures nothing and plays nothing ("Disabled in hardcore"); `open_menu` asks `rc_client_can_pause` ("Pause available in N s"); a fixed / `--core-option` value refused by `rc_libretro_is_setting_allowed` or the registry's `CoreSpec.hardcore_required_options` (melonDS DS must be DS mode: rcheevos keys its table on "melonDS") → softcore for the session + popup. rc_client disabling hardcore (unknown disc), an unhashable swapped disc or a stopped client lift the gate. Saving, auto-save, fast-forward and run-ahead stay allowed. Launcher: `hardcore_effective` (flag ∧ enabled ∧ hardcore ∧ logged in ∧ RA system) → resume point `available=false` + "Hardcore: resume disabled" hint, slots marked unloadable, `play_game` drops `--load-state`.
- **Overlay** (`achievement_overlay/`): FIFO popup queue, one visible (placard 5 s, mastery 6 s, others 4 s, 32 waiting), placard on game load (counts + mode, unknown game + hash, no memory), unlock / mastery / leaderboard / notice popups with badge, bottom-right trackers + challenge badges + progress (hides 2 s after the last update); pause-menu **Achievements** page from `rc_client_create_achievement_list(CORE, PROGRESS)` (locked badge variant while locked). Badge cache `<data>/cache/achievement-badges/<badge>.png` / `<badge>_lock.png` / `game_<icon>.png`, fetched once per session for window sessions only (headless never downloads), kept only if the PNG decodes, LRU 256 decoded images, grey placeholder meanwhile.
- **Shutdown** (`achievement_client_shutdown.rs`): route arrived results → loop {fail every pending request with −2 `shutdown` → `rc_client_unload_game`} until none is pending (an award callback after destroy is a use-after-free) → `rc_client_destroy` → join the worker ≤ 2 s, else detach (a blocked ureq call holds only `Send` data). `achievements` is the first `EmulationApp` field, so even an unwinding drop releases it before the core session. The journal is already on disk.

### 3.8 Online co-op netplay (M20, `crates/netplay-session` + runner `netplay_*`, `apps/netplay-server`)
```
launcher (Tauri)                        netplay-server (VPS, behind nginx)          other peers (runner)
 Play online ─ netplay_host/join ─HTTPS─► POST /v1/rooms[/code/join]  → room id, seat token, ICE (TURN creds), max_players
   │ spawn runner: --netplay host|player|spectator --netplay-players N; env NOSTYRA_NETPLAY_SESSION (JSON, taken + removed at start)
   ▼                                          ▲ WSS /v1/ws/{room}?token=  (matchbox signaling, full mesh)
 nostyra-runner ── network thread (matchbox message loop: signaling, ICE, data channels) ◄══ WebRTC (direct or coturn relay) ══►
   core thread: lobby poll per redraw (reliable channel 1: Hello/Welcome/fingerprint, sync blobs, Start, Resync)
                RollbackDriver::tick per emulated frame (unreliable channel 0: ggrs packets with a 1-byte epoch)
   IPC stdout → RunnerEvent::Netplay{Lobby, Syncing, Started, Stats, Ended} → launcher lobby dialog; host's /start once on Started
```
- **Rollback**: ggrs 0.13 `P2PSession` (players) / `SpectatorSession` (host only). `SaveGameState` /
  `LoadGameState` / `AdvanceFrame` map onto the run-ahead serialize path (`serialize_into` /
  `unserialize_from`, new savestate context `RollbackNetplay`, ring of `max_prediction_window + 2`
  reused buffers). Forward-path hooks (`frame > head_frame`: SRAM tick, achievements, presentation) run
  once per new frame, never on re-simulation (F20). Host = handle 0, others by sorted `PeerId`
  (the session builds the player list itself, not matchbox's uuid order). Desync detection: crc32 of
  system RAM + SRAM every interval → HUD warning → host Resync (state re-sent, driver rebuilt with a new
  epoch so stale packets of the old session are dropped).
- **Lobby + sync** (`lobby_state/`, pure state machine, tested without network): guest `Hello` carries the
  `SessionFingerprint` (core id / version / sha256, content sha1 / crc, patch, BIOS md5s / HLE, options
  hash, system, fps, platform, analog, warm-up frames, `max_players`); mismatch → `Refused` naming the field.
  Host Start (after `MUST_INITIALIZE` warm-up, ≥ 1 guest, all greeted) → `SyncBegin` → SRAM / RTC / state
  blobs over the reliable channel (chunked, crc, cap) → everyone loads → `Start{epoch, input_delay}`.
  Input delay auto from the worst lobby RTT (1–4 frames) or the user's fixed value.
- **Input**: 4 ports (`PORT_COUNT = 4`); each peer drives exactly one port from its merged local devices
  (`local_port_state`), the wire type is `netplay_wire::NetplayInput`; `NetplayInputSource` answers the core's
  input callback from the confirmed / predicted frame inputs. Multitap per core is registry data
  (`CoreSpec.multitap`: snes9x port 1 = 257, Mesen ports 2–3 = 257, GPGX MD Team Player 1537 / SMS Master
  Tap 2049, PCSX option `pcsx_rearmed_multitap`, Nostyra PS1 option `nostyra_psx_multitap`), applied from the room's `max_players` on every role before
  load (F21). Eligibility is registry data too (`CoreSpec.netplay`: Yes / Experimental / No) plus the
  runtime serialization quirks; GL cores (`Serialized` quality) are always refused.
- **Core of a session** (`netplay_guest_core.rs`): the host plays with the core chosen in Settings, a guest with
  the host's (`GameHint.core_id`); the guest's own choice is neither read nor changed. Checked after the join
  reply, before the runner starts: an unknown core, one that does not play the system or one missing from this
  copy of the app is refused by name, a core that can be downloaded gives `core_missing`, and an own core must
  have the same version (= app version) on both sides. Downloaded cores are compared at the handshake.
  The Detail page offers Join and Watch when any core of the system that this device can use plays online
  (`NetplayGameView.join_support`), Host only when the core that plays there does (`support`). Known limit: the
  host's core is known only from the join reply, so a guest refused after it (core, version, game not in the
  library) keeps the seat until `PENDING_SEAT_TTL` (5 minutes) is over. If that filled the room, joining again
  before then says "Room is full".
- **Own cores** (§3.9–§3.18, but not the Nintendo DS) are `Experimental` with the multitap table of the system's standard core (PlayStation and Nintendo 64 have tables of their own). Every system,
  and four players where there is a multitap, has to pass `own_cores_netplay_synctest_tests.rs` with 0
  mismatches. Known limit: cartridge clocks (GB MBC3, GBA) follow each computer's time, so a game that copies the
  clock into its RAM can report a desync when the second changes; mGBA has the same limit.
- **Gates** (`netplay_gate.rs`, role × action table): rewind, fast-forward, run-ahead, load state, reset,
  disc swap off for every role; save state host-only; the pause menu does not pause (non-pausing menu mode,
  local input neutral while open); guests write no SRAM / states / resume point (`netplay-guest`
  skip reason); achievements softcore only, none for spectators. Files a core writes itself (memory card 2) go to an
  empty temporary folder on a guest or spectator (`core_save_dir.rs`): the host's state brings the host's cards, and the
  core would write them over the guest's own.
- **Threads**: only the matchbox message loop runs off the core thread (`socket_thread.rs`,
  `futures::executor::block_on` on a std thread); channels are lock-free; the frame driver keeps its own
  pacer (cap 12 frames per tick, slowdown on `WaitRecommendation`). Stall > 500 ms → "Waiting for …";
  disconnect timeout → the peer is dropped, the host continues; host gone → guests end (exit 9).
- **Server** (`apps/netplay-server`, axum + `matchbox_protocol`): REST rooms (6-char Crockford codes,
  HMAC seat tokens 30 min, coturn REST credentials 2 h), own WebSocket handler (token checked and live
  seat reserved before the upgrade, so refusals are real HTTP statuses) speaking the matchbox full-mesh
  protocol, per-IP rate limits behind nginx (`X-Real-IP` from trusted proxies only), in-memory rooms with GC.
  Ops: [deployment-guide.md § Netplay server](deployment-guide.md#netplay-server).
- **Privacy rules**: full mesh → every peer (spectators too) learns every other peer's IP; "Prefer relay"
  only orders TURN first (matchbox 0.15 has no `ice_transport_policy`), so it is best effort. Room codes,
  tokens, ICE lists and candidates never reach logs: the session env is removed from the process env and
  redacted in `RunnerLaunch` Debug, webrtc / rtc / matchbox / tungstenite log targets are always off, the
  launcher's bug-report scrub masks the netplay keys, the server logs only a room-id hash.
- **Exit codes**: 7 ineligible core / system, 8 incompatible fingerprint / refused, 9 host left
  (`ipc_protocol::EXIT_NETPLAY_*`), mapped to `SessionErrorKind::Netplay` in the launcher.
- **Web edition**: `capabilities.netplay = false`; Detail still shows **Play online** for systems the desktop
  offers (`desktopNetplay` / `desktopNetplayPlayers` in the wasm catalog = the launcher's registry pre-check →
  `GameDetail.netplay`), and `playOnlineState` returns `desktopOnly`: the button opens
  `play-online-desktop-only-dialog.tsx` (link to `DESKTOP_DOWNLOAD_URL`, nostyra.com/download) instead of the
  menu; no netplay command is ever called. `netplay-wire` and the pure part of
  `netplay-session` build for wasm32 so a later web peer (M20b) can join the same rooms.

### 3.9 Own SNES core (`crates/nostyra-snes`)
- Which systems share a core, and what every own core must meet: [code standards](code-standards.md#own-emulation-cores).
- Loaded like any other core. Ships with the apps and plays by default, with Snes9x to choose beside it (§5.1, *Core choice*), as our other cores do beside their systems' standard ones. `Console` is safe Rust. `libretro_core.rs` describes it to `crates/nostyra-core-kit`, which holds the unsafe C boundary for all our cores: `frontend.rs` keeps the callbacks and the machine behind a lock, `export_libretro_core!` makes the C functions.
- Event driven: the CPU runs to the next scanline event (IRQ, DRAM refresh, HBlank, line end). Sound, picture and cartridge chips catch up at events or when the CPU touches them. Loops that only wait are skipped (`idle_loop.rs`, `Apu::skip_idle_loop`), also across scanline events that cannot disturb them and while the SuperFX works (`waiting.rs`).
- Shortcuts for speed; each has to give the same result, clock for clock, as the plain way it replaces:
  - SuperFX code from the ROM is decoded once into short blocks (`gsu_decoder.rs`, `gsu_blocks.rs`) that `gsu_steps.rs` runs. Everything unusual goes to the interpreter (`gsu_opcodes.rs`); `gsu_tests.rs` runs random programs through both.
  - The S-DD1 keeps its latest decompressed transfers (at most 1 MiB).
  - DMA copies tiles to VRAM in blocks.
  - A line is not drawn again if nothing it was made from has changed since the last frame (`ppu_reuse.rs`): the settings are compared by value; VRAM (1 KiB blocks), palette (groups of 16 colours) and the lines of each sprite carry the time of their last real change. A new register that affects the picture has to go into `line_settings`. `ppu_reuse_tests.rs` compares kept lines with redrawn ones.
  - Background lines stay decoded as they lie in the tilemap (`ppu_tile_lines.rs`, about 1 MiB), so scrolling only picks another part. Hi-res modes, scroll per tile and 1024 pixel wide maps are decoded each time.
  - A pixel is one 16-bit number with the priority on top, so putting a layer on the screen is one maximum per pixel (`ppu_line.rs`).
  - The DSP leaves out the output mix while the frontend has sound switched off (skipped frames); echo memory and registers still change as usual.
- Timing that games depend on; each has a regression test:
  - The SPC700 runs an instruction only once its port access is due. Star Ocean's music upload has a cycle or two to spare.
  - Key-on and key-off are looked at on every second sample, and a key-on wins (Super Robot Wars 4 writes the key-on before it takes back the key-off).
  - An idle loop is not skipped if a timer moved during its last pass; otherwise drivers that rearm the timer play too slowly.
  - HDMA channels enabled inside the frame go on from their registers (Yoshi's Island).
- Cartridge chips (`src/chips`) reach the console only through `chips/mod.rs`. Tables are calculated, not dumped; chips whose program cannot be replaced take the user's firmware file.
- In-game saves: `cartridge.rs` gives every cartridge as much battery RAM as Snes9x does, because the frontend moves `.srm` files between the two as they are. Clock memory (`RETRO_MEMORY_RTC`) has a format of its own, so the runner keeps it in a file of its own, `rtc.nostyra.bin`, and leaves Snes9x's `rtc.bin` alone (`CoreSpec.rtc_file`): the clocks of the few games with an S-RTC or RTC-4513 are not shared between the cores. Measured with Snes9x 1.63 (`af870e0`) and the self-written ROMs `nostyra-test-srtc.sfc` and `nostyra-test-spc7110-rtc.sfc`: 20 bytes for both chips, first the digits (S-RTC: 13, seconds first) or the 16 registers, from byte 16 the Unix time of loading. That time is written only when a game is loaded, and a time put there by the frontend is ignored; the digits go on with the emulated frames, not with real time. Ours are 8 bytes (S-RTC, the distance to the computer's time) and 24 bytes (RTC-4513, the registers and a time), and the clock goes on while the game is closed.
- Save states (`save_state.rs`; file header and codec in `nostyra-core-kit`): tag, version, battery RAM size, then the fields. States of all earlier versions load; newer ones are refused. To add a field, raise `VERSION` and list it behind `since <version>`: older states give it its default. `state_tests.rs` keeps a fingerprint of the field list per version and cartridge kind, and one real state per version in `test-assets/states/nostyra_snes` (write the new one with `cargo test -p nostyra-snes write_state -- --ignored`).
- Multitap: libretro device 257 on the second port, as for Snes9x. libretro ports 1 to 4 are then controllers 2 to 5.
- Written from hardware documentation. Snes9x is compared only from the outside (picture, sound, speed, save-state memory); its code is not used.
- Web: the web edition's own player runs all our own cores (§5.2, *Own player*). The kit's `export_libretro_core!` macro also exports plain `web_*` functions on `wasm32-unknown-unknown` (`web_exports.rs`, over the tested `WebPlayer` in `web_player.rs`): start, run, pads, pen, picture, sound, memories, save files named after the game, options, states. The module imports one function, `read_file` of module `page`, with which discs are read piece by piece, also when a reset starts the game again from its files. The page tells the time (`web_set_time`), because this target has no clock.
  - Checked on 2026-12-25 in Node 24: state, sound and picture after 3000 frames with scripted input equal the native build in 16 of 16 games of all eight cores. At least 1300 fps on an M4 Pro; the slowest was a PlayStation game (Tear Ring Saga).
  - Checked in Chrome 159 (headless, production headers): one game or more of each of the 12 systems tried (not SG-1000) at 60 pictures a second; states, Continue, fast forward, a 594 MB disc.
  - Nintendo DS and Nintendo 64 on 2026-12-26 in headless Chrome with production headers: test programs, Super Mario 64, New Super Mario Bros., mouse and touch on the lower screen, saves and Continue. In Node 24 on an M4 Pro a frame takes 2.1 to 4.2 ms in the middle; of Rogue Squadron every twentieth frame takes more than 17 ms and single ones 40, where 20 are allowed, so a few come late in a browser, too.
  - Dreamcast: §3.19. PSP: §3.20.
- Achievement memory, all own cores: `Machine::memory_map` names blocks of real memory with the console addresses
  rcheevos uses; the kit sends them once per loaded game as `SET_MEMORY_MAPS`. The blocks must not move until the
  game is unloaded (reset and state loads included). GB, GBA, NES, PlayStation, Nintendo DS and Dreamcast have a map; for the others
  `SYSTEM_RAM` and `SAVE_RAM` are enough. `own_cores_achievements_suite_tests.rs` checks unlocks on all 18 systems
  that RetroAchievements knows (not GameCube and Wii)
  and, where the standard core is installed, compares the memory with it. `NOSTYRA_REQUIRE_OWN_CORES=1` makes a core
  that was not built a failure instead of a skip.

### 3.10 Own NES core (`crates/nostyra-nes`, `crates/nostyra-cpu-6502`)
- Rules for own cores and the shared `nostyra-core-kit`: as in §3.9. Written from hardware documentation; Mesen and FCEUmm are compared only from the outside.
- `nostyra-cpu-6502` runs instructions against a `Bus` until the bus's deadline. Every access carries its clock, so the machine brings its other chips up to date exactly when they are looked at. `Bus::DECIMAL` switches the decimal mode on (Atari) or off (NES). Interrupts are the machine's business; the hooks `irq_enabled`, `irq_disabled`, `branched` and `vector` tell it when the processor looks for them. `vector` must not put off a deadline that is due: a BRK whose handler begins with a BRK would then never return to the machine (`breaks_without_end_let_the_frames_go_on`). An opcode that stops the chip sets bit 7 of `Cpu::carry` until a reset, and `interrupt` then does nothing: a machine that saves states has to save that, too.
- Event driven: the CPU runs to the next event. PPU, APU and board catch up at events or when the CPU touches them; `idle_loop.rs` skips loops that only wait.
- `dma.rs` charges the CPU for the bytes that the sound and the sprites fetch: which cycle of an instruction the fetch stops, what it costs there (3 or 4 cycles, 1 to 3 during sprite DMA), and on NTSC consoles the register reads it repeats.
- A stretch of picture that nothing disturbs is done line by line (`ppu_lines.rs`), the rest dot by dot (`ppu_dots.rs`). Some boards have a say in every tile: MMC5 lines in extended or split mode, and MMC2 and MMC4 lines with a tile that switches banks, are done tile by tile. Background lines stay decoded and coloured (`ppu_line_cache.rs`), and a line that shows the same as in the last frame is not copied again. `ppu_address_rises.rs` works out when the MMC3's counter steps without drawing.
- Boards (`src/boards`) implement the trait `Board`; `boards/mod.rs` picks one by mapper and submapper. A board that is not known is refused, and so are ROM files with a trainer, Vs. System games and headers that ask for more than 64 KiB of cartridge RAM, which no board here has. To add one, also add it to `BOARDS` in `fuzz_tests.rs` and a column to `state_tests.rs`.
- `fuzz_tests.rs` runs random programs on every board: with and without drawing and sound, line by line against dot by dot, with states loaded on the way, and with damaged states. The first three have to give identical states. The cartridges vary, too: old headers, region, RAM sizes, battery, wiring of the nametables. `NES_FUZZ_SEEDS` sets the number of programs for each board; run some hundreds before a release (`NES_FUZZ_SEEDS=250 cargo test --release -p nostyra-nes fuzz`). `hardware_tests.rs` has the corners that such programs miss.
- Region: from the NES 2.0 header, else from the file name (Mesen also has a list of games, so a PAL game without either is NTSC only here); PAL and Dendy have their own clocks. States of one region do not load in another.
- Controllers: libretro device 257 on the third or fourth controller's port (`port` 2 or 3) plugs in a Four Score, as for Mesen. Mesen and FCEUmm also do so by themselves for games on their lists, such as Nintendo World Cup; here it always has to be asked for, and without it such a game takes another course.
- In-game saves have the layout of Mesen and FCEUmm. The differences:
  - MMC5 with an old header: 64 KiB. Mesen appends 1 KiB of the chip's own RAM, FCEUmm keeps 32 KiB; the common part is the same.
  - Namco 163: 128 bytes of sound RAM at the end, because some games save there.
  - FME-7 with an old header: 32 KiB, as in Mesen; FCEUmm keeps 8 KiB.
  - MMC6 (NES 2.0 mapper 4, submapper 1): the chip's 1 KiB, as in Mesen. FCEUmm treats it as an MMC3 and keeps 8 KiB laid out otherwise, so these files do not work there, nor its files here. An old header does not tell the MMC6 from the MMC3.
  - Taito X1-017 (mapper 82): the chip's 5 KiB; 8 KiB in FCEUmm and, with a NES 2.0 header, in Mesen.
  - Mapper 207: the chip's RAM as 256 bytes, as in Mesen; FCEUmm saves nothing.
  - Bandai with an EEPROM (mappers 16 and 159): its 256 or 128 bytes are the `.srm`, as in FCEUmm. Mesen keeps them in a file of its own (`<game>.eeprom256` or `<game>.eeprom128`), and does not use the `.srm`. The runner loads the newer of the two files and writes both, see "One save, two cores" in §5.1.
- MMC1 with an old header: always 8 KiB of RAM. The boards with 16 or 32 KiB cannot be told from the others there, and a guess could ruin saves; a NES 2.0 header says which it is.
- Deliberate differences from Mesen, where the documentation (and mostly FCEUmm) disagrees with it: the TC0690's interrupt comes a line earlier, Sunsoft-3 interrupts are acknowledged at $8000, and an MMC1 SOROM board keeps the other RAM chip on battery.
- Games that draw random numbers from how often their waiting loop runs (Contra, Battletoads, Castlevania III, Akumajou Densetsu) take another course than in Mesen after a while: one CPU cycle more or less is enough, and consoles differ in that, too.
- Save states: as in §3.9, with the fixtures in `test-assets/states/nostyra_nes` (`cargo test -p nostyra-nes write_state -- --ignored`).
- The synthesizer (`synth.rs`) is not in the state. It keeps the levels it was last told, and after a load the sound goes on from there, so that saving, loading and run-ahead are not heard. `sound_state_tests.rs` compares every sample, for all boards with sound of their own. Sound that was off for some frames without a load starts from silence.
- Web: played by the web edition's own player (§5.2); 341 KB, 109 KB with gzip.
- Memory map (§3.9): RAM at $0000 and the first 8 KiB of the cartridge's RAM at $6000, with or without a battery. RAM
  inside a chip (MMC6, Taito X1-005 and X1-017, Bandai EEPROM) is left out.

### 3.11 Own Game Boy core (`crates/nostyra-gb`)
- Game Boy and Game Boy Color in one core: a cartridge made for the Color runs on a Color, any other on a plain Game Boy. No boot ROM: `start_up.rs` sets the machine to the state a boot ROM leaves. The logo comes from the cartridge header: on the Game Boy it is on the screen, on the Color it lies in high RAM from 0xFF80 on, and Super Mario Bros. Deluxe depends on that.
- Built like the SNES core (§3.9): `Console` is safe Rust, `libretro_core.rs` describes it to `nostyra-core-kit`.
- Event driven, in clocks of 4.19 MHz. The CPU keeps its registers in local variables (`cpu_opcodes.rs`) and runs to the next interrupt, copy or frame end. Reads of plain memory go through a table of 4 KiB pages. Picture, timer, serial port and sound are worked out from the time when something looks at them.
- Shortcuts for speed; each has to give the same result as the plain way it replaces:
  - Loops that only wait are skipped, and delay loops that count down are calculated (`idle_loop.rs`). A read that can change by itself has to say when (`steady_until`), or a loop that waits for it is skipped too far. `waiting_tests.rs` compares the whole save state after every frame with a run of single instructions; set `NOSTYRA_GB_GAME` to do that with a real game. `random_program_tests.rs` does the same with random programs, and with a machine that is reloaded from its state after every frame (`NOSTYRA_GB_SEEDS` for more of them).
  - Lines are drawn whole unless a register, a tile or a palette changes in the middle of one (`ppu_line.rs`). A line that would look as in the last frame is kept (`ppu_reuse.rs`): a new register that affects the picture has to go into `line_settings`.
  - The signal behind the STAT interrupt is followed from one possible change to the next, and only while the interrupt is enabled (`ppu_signal.rs`).
- Copies in the pauses between lines (HDMA, `copy_units.rs`) are planned one block ahead. Everything that can move the end of drawing (registers, sprites) goes through `change_picture`, which plans the block anew. Switching the LCD off counts as a pause: one block is copied, then the copy waits until the LCD is back. Stopping a copy leaves the written length in FF55, with bit 7 set. Pan Docs says the blocks to go stay there, but SameSuite's `hdma_lcd_off` and `hdma_mode0`, confirmed on real consoles (CGB-B, CGB-D, AGS-001), read 0x80 after writing 0 with three blocks to go. They measure no other length.
- Sound (`crates/nostyra-gb-sound`) knows register numbers, a time in clocks and the console model, nothing else, so that the Game Boy Advance core (§3.12) can use it. Channels only do work where their level changes; `synth.rs` turns the changes into samples at 65536 Hz without aliasing. While sound is off, registers still behave as usual.
- In-game saves: battery RAM has the size mGBA gives it. MBC3 cartridges with a clock have the 48-byte clock block of mGBA (`RETRO_MEMORY_RTC`). Both were moved between the cores in both directions with a self-written MBC3 program. The half bytes of MBC2 (even address in the lower half) could not be compared: the mGBA build used crashes when a program reads that memory. The clock of HuC3 is in save states only. Where there is no clock to ask (on the web until the page has told the time, §3.9) the MBC3's time counts from zero; times before 1990 are therefore taken as unknown, and the counters go on from now. mGBA does not know that: there, a clock saved without the time jumps ahead.
- Save states: as in §3.9, with the tags `NOSTGB` and `NOSTGBC`. Real states of each version are in `test-assets/states/nostyra_gb` (`cargo test -p nostyra-gb write_state -- --ignored`).
- Written from hardware documentation. mGBA and Gambatte are compared only from the outside; their code is not used.
- Hardware tests: `hardware_tests.rs` runs open-source test ROMs from a folder in `NOSTYRA_GB_TEST_ROMS`. They are not in the repository. On 2026-12-24: Mooneye acceptance and mapper tests all pass; gbmicrotest 480 of 483; Blargg's all but those for the sprite memory bug and one timing test made for the Color, which passes there; Gambatte's suite 3699 of 4897.
- Real games: 13 games (6 of them Game Boy, one MBC2) were run for 6000 frames with the same buttons at the same emulated time as in Gambatte. 96.8 % to 100 % of the compared pictures have the same shapes in every pixel. Without buttons all 13 stay in step with Gambatte for 5000 frames, to a fraction of a line. In the eight MBC1, MBC3 and MBC5 games that saved something, battery RAM equals mGBA's after the run, but for two bytes in Pokemon Crystal. The MBC2 game (Final Fantasy Adventure) could be compared with Gambatte only. All runs pressed buttons by script; nobody has played a game through yet.
- Opposite directions on the D-pad cancel each other, as in mGBA and Gambatte.
- MBC7: the D-pad tilts the console, as the kit has no sensor input. The EEPROM's words lie in the `.srm` file with the upper byte first, as in mGBA's; checked in both directions with Koro Koro Kirby. HuC3: Robopon looks and saves as in Gambatte. MMM01: files that begin with the cartridge's menu are put in the order of the cartridge; only the menu of Momotarou Collection 2 was tested, the file at hand lacks the games.
- When comparing with `compare_cores`, a low figure need not be an error: our frame ends before the VBlank interrupt runs, in the other cores after it, so the same button arrives a frame earlier and random numbers differ. Compare at the same emulated time (counted in sound samples) instead of the same frame number.
- Known differences from the hardware: no bus conflicts during a sprite copy (537 of the Gambatte failures), no sprite memory corruption bug, changes in the middle of a line can be a few pixels off, and sound channels can start a few clocks off.
- Missing: Super Game Boy borders and colours, rumble, colours for Game Boy games on the Color, link cable and infrared, MBC6, TAMA5 and M161 cartridges, pictures for the camera and a real tilt sensor (the kit has neither).
- Memory map (§3.9): fixed banks, not the selected ones. Cartridge RAM bank 0 at $A000, the others from $16000; work RAM
  banks 0 and 1 at $C000 and $D000, banks 2 to 7 (Color) from $10000; high RAM at $FF80. As in
  mGBA, ROM at $0000 is the first 32 KiB of the file (for MMM01, too, which starts up in its last 32 KiB), and $8000
  is video memory bank 0. Sprite memory is the 160 bytes at $FE00.
- I/O registers at $FF00 and the interrupt enable register at $FFFF are a copy (`register_copy.rs`), because many are
  only worked out when they are read. It holds what the program would read at the end of the last frame, is renewed
  after every frame, reset and state load, is not part of the state and changes nothing in the machine. mGBA shows
  its stored bytes instead: unused and write-only bits differ (`OTHER_CONTENTS` in
  `own_cores_achievements_suite_tests.rs`).

### 3.12 Own Game Boy Advance core (`crates/nostyra-gba`)
- Plays `.gba` files. An interpreter for the ARM7TDMI in safe Rust, without a JIT, built like the other cores (§3.9). No BIOS file: games start at once, and `bios*.rs` do in Rust what the BIOS calls do, with roughly their time.
- Event driven, in clocks of 16.78 MHz. `run_cpu` (`code.rs`) runs up to the next event; picture, timers, sound and serial port are worked out from the time. `Time` holds two clocks: the present, and when the prefetch unit has the next opcode ready. Together with `Fetch` this gives wait states and prefetch without counting single cycles.
- Shortcuts for speed; each has to give the same result as the plain way it replaces:
  - Opcodes are decoded once into `Op`, a function and its operands (`code.rs`). Writes to RAM with decoded code put the places back to "not decoded"; code in video memory is decoded every time. An `Op` must not depend on what its neighbours hold.
  - Frequent pairs (comparison and branch, two shifts) run in one step, unless an event falls between them (`ops_pairs.rs`).
  - Loops that only wait are skipped (`idle_loop.rs`), after a round in which the program was seen not to leave the loop. A register that changes by itself has to lower `Waiting::until`, or a loop that reads it is skipped too far.
  - A line that would look as in the last frame is kept, and so is each background's part of it (`ppu_line.rs`). A new register that affects the picture has to go into `Key`, and into `BackgroundKey` if it affects one background.
  - `shortcut_tests.rs` compares state, picture and sound with a run without all of these, with random programs (1500 with `--release`, or `NOSTYRA_GBA_SEEDS=<number>`) and, with `NOSTYRA_GBA_GAMES=<folder>`, real games. It also checks that missing pictures and sound change nothing in the state. The programs in `test_programs.rs` nest loops, change timers and DMA while they run, and rewrite code in RAM and video memory; `state_tests.rs` damages their states. Run them with `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true` after larger changes.
- Sound: the Game Boy's channels come from `nostyra-gb-sound` (`Model::Advance`: second wave bank, mixer), the two sample channels are in `sound.rs`. As loud as mGBA.
- In-game saves: the kind of memory comes from the name of Nintendo's library in the file; without one it is SRAM. The size is 32 KiB (SRAM), 64 or 128 KiB (flash), 512 bytes or 8 KiB (EEPROM, 8 KiB until the first access shows which; loading an older state does not forget it). EEPROM blocks lie forwards in the file. For all five kinds a self-written program wrote the memory in one core and read it in the other: the files are the same byte for byte. One case fails in mGBA alone, also with its own file: a program that only reads 64 KiB flash and never sends a command. mGBA then takes it for SRAM and cuts the file. Of the real games, Zelda (EEPROM) and Fire Emblem (SRAM) saved and went on with the file of the other core; no game with flash got to a save yet.
- Clock (Pokemon Ruby): shows the computer's local time and is not in the `.srm` file, as in mGBA, which reports no clock memory. So games find the same time in both cores.
- `Memory::Work` is internal RAM (32 KiB), then external RAM (256 KiB).
- Save states: as in §3.9, with the tag `NOSTGBA`. Real states of each version are in `test-assets/states/nostyra_gba` (`cargo test -p nostyra-gba write_state -- --ignored`).
- Written from hardware documentation. mGBA is compared only from the outside; its code is not used.
- Hardware tests with open-source ROMs that are not in the repository (`GBA_TEST_ROMS=<folder>` for `hardware_tests.rs`): of jsmolka's gba-tests all pass but `nes` and `none`; FuzzARM runs to its end without an error. Of the timing tests in nba-emu/hw-test some are a few clocks off, as in mGBA: interrupts through the BIOS, waking from `HALT`, the start of a DMA, LDM across 128 KiB.
- Real games: five were run for 3000 frames with the same buttons as in mGBA. 86 % to 99 % of the frames are the same in every pixel, up to three frames shifted; the others are fades and scenes that began at another moment or depend on chance. Buttons were pressed by script (Start and A); nobody has played a game through yet.
- Known differences from the hardware: code that changes the instructions right behind itself gets the new ones, the hardware still runs the old ones (Classic NES games may depend on it); `STOP` is the same as `HALT`; `MultiBoot` reports a failure. The BIOS calls of the sound driver (0x1A to 0x1E, 0x20 to 0x24, 0x28, 0x29) do nothing, and the function pointers from 0x2A lead to one that returns at once: a game that plays by them would be silent. Games normally bring a driver of their own; none of the five made such a call in 30000 frames.
- Unknown on the hardware: whether the unpackers for video memory (0x12, 0x15, 0x18) store the last byte of an odd size. GBATEK only says that they write units of 16 bits; here the byte is dropped, mGBA stores it. After `ArcTan`, R1 and R3 keep their values, in mGBA they change; GBATEK calls them "garbage" after any call. None of the five games depends on either.
- Missing: link cable and wireless adapter, tilt, light and gyro sensors (the kit has no input for them), rumble (the core does not use the kit's), e-Reader.
- Memory map (§3.9): internal RAM at 0x03000000, external RAM at 0x02000000, save memory at 0x0E000000 (first 64 KiB).

### 3.13 Own Sega core (`crates/nostyra-sega`)
- Mega Drive, Master System, Game Gear and SG-1000 in one libretro core, to replace Genesis Plus GX. No Sega CD, no 32X. The file extension names the system (`system.rs`): `md`, `gen`, `smd` and `bin` are Mega Drive, then `sms`, `gg` and `sg`. Files stored by a copier (512 bytes of header, then 16 KiB blocks with the odd bytes first) are recognised by their contents, not by the name, and put in order; a plain ROM behind such a header runs neither here nor in Genesis Plus GX.
- Shared by all four: the Z80 (`z80.rs`) and the PSG (`psg.rs`). The three 8-bit systems are `console8.rs` with the video chip `video8.rs`; the Mega Drive is `megadrive.rs` with the 68000 (`m68k.rs`), its video chip (`vdp.rs`) and the YM2612.
- SVP (`svp.rs`): the signal processor in the cartridge of Virtua Racing, chosen by `SV` at 1C8 in the header. Written from the "SVP doc" by notaz, with help from Tasco Deluxe. Its speed is not documented; 4 master clocks per instruction give the game the same pace as Genesis Plus GX.
- Event driven: the processor runs to the next interrupt; video, Z80 and sound catch up when something touches them. Loops that only wait or count down are skipped (`z80/idle.rs`, `m68k/idle.rs`, `svp/processor.rs`), without a trace: the state is that of a run that skips nothing.
- The Z80 runs behind the 68000 and is brought up to date when the 68000 touches its bus, the sound chips, the bank or the battery memory of the cartridge. While the Z80 uses the work RAM of the 68000 through its bank, both run in turns of an eighth of a line; within such a turn the order of their accesses is not exact.
- A picture ends once per frame, even if the program changes its height on the way; Genesis Plus GX (Mega Drive) does the same.
- Shortcuts for speed; each has to give the same result as the plain way:
  - A line is not drawn again if nothing it was made from has changed since the last frame (`vdp/lines.rs`, `video8.rs`).
  - Eight pixels are handled at once as one 64-bit number (`vdp/pixels.rs`), without SIMD instructions, so the web build gains as well.
  - Without a listener the sound chips only do what the program can notice. The feedback and noise of the FM chips stand still then; a few bytes of the state hold them, so that sound goes on with exactly the same samples after loading a state, as run-ahead does every frame. The picture is no part of the state.
- `random_tests.rs` runs random programs for all consoles, with every kind of serial chip, J-Carts and the SVP: with and without skipping, drawn and heard or not, with states loaded on the way (also as run-ahead does it), and with damaged states. States, pictures and samples have to be the same. `SEEDS`, `FIRST` and `FRAMES` in the environment set how much runs; before a release run some thousand seeds with `--release` and `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true`.
- FM sound: the YM2612 runs in blocks between register writes. The YM2413 (`ym2413.rs`) is present only in Master System games sold in Japan, going by the region in the header. Outside Japan the console's start-up program refuses a header with another region than 4 (SMS Power, "BIOSes"), and in Japan it does not look, so an unused number such as 0 means Japan here; Genesis Plus GX takes it for an export cartridge.
- Work RAM starts filled with F0h for Japanese Master System games and empty for exported ones. No document found says what the start-up programs leave there; these are the values the games run with in Genesis Plus GX.
- In-game saves: battery RAM has the size Genesis Plus GX gives it. That core cuts off a tail of 0xFF bytes, so shorter files load as well.
- Serial memory chips and cartridges with controller ports are recognised by product number (`megadrive/boards.rs`), Sega's serial chip also by its mark in the header. The table was found by trying product numbers on Genesis Plus GX from the outside. For the later Acclaim boards only writing could be compared; reading back follows the chip's documentation.
- Controllers: the libretro device numbers of Genesis Plus GX (`libretro_core.rs`): pads with three or six buttons, Team Player, 4-Way Play, Master Tap.
- Save states: one tag per system; versions work as in §3.9. `state_tests.rs` keeps the fingerprints, and one real state per version and system is in `test-assets/states/nostyra_sega` (write new ones with `cargo test -p nostyra-sega write_states -- --ignored`).
- Written from hardware documentation. Genesis Plus GX is compared only from the outside. Known differences:
  - White is full white here, a little darker there; interlaced PAL pictures with 240 lines start with the other field.
  - Genesis Plus GX gives some exported Master System games FM sound or another region by a list of games (Wonder Boy III: The Dragon's Trap); this core goes by the header.
  - Codemasters' Master System games run at 50 Hz and show all 224 lines (Micro Machines).
  - Games that take random numbers from the horizontal counter (Gunstar Heroes, Mega Bomberman) or from the Z80's R register (SG-1000 games) play on differently with the same input.
- Compared with real games: 25 of them, 13 for the Mega Drive, 6 Master System, 3 Game Gear and 3 SG-1000, a few thousand frames each with random input. Only with self-written programs: multiplayer adapters, six-button pads in play, YM2413 in a Japanese game, serial chips other than Sega's, bank switching of Korean cartridges.
- Missing: light guns and mouse, PAL detection for 8-bit games other than those by Codemasters, address errors of the 68000, the exact data of fills into palette or scroll memory (the chip takes them from its write queue), cartridges with controller ports whose header has no product number (Micro Machines 96 and Military, Super Skidmarks), Game Gear cartridges with a 93C46 serial chip (World Series Baseball, Majors Pro Baseball: they cannot save), and several Korean boards for the Master System (4-in-1, Janggun, Nemesis).
- Builds for `wasm32-unknown-unknown` unchanged (about 1.2 MB). The web edition's own player runs it (§5.2); tried in Chrome, except SG-1000 (§3.9).

### 3.14 Own Atari core (`crates/nostyra-atari`)
- Rules for own cores and the shared `nostyra-core-kit`: as in §3.9; the processor is §3.10's `nostyra-cpu-6502` with the decimal mode on. Written from hardware documentation; Stella and ProSystem are compared only from the outside.
- One core, two consoles (`Console` in `libretro_core.rs`). `.a26` is the 2600 and `.a78` the 7800. For any other name (`.bin`) the content decides: an A78 header, or the signature at the end that the 7800 asks of its cartridges (`cart7800/header.rs`).
- Achievements on the 7800 see the address space at the end of each frame. Registers are shown as ProSystem shows them (`Bus::show_registers`): buttons, joysticks and switches as the program reads them, MARIA's as written last; the timer is left out.
- Shared by both: RIOT's timer (`riot.rs`), TIA's sound channels (`tia/audio.rs`), `idle_loop.rs`. A 7800 in 2600 mode is simply the 2600.
- 2600 (`console2600.rs`, `src/tia`):
  - TIA is brought up to date when the processor writes to it, reads a collision, or a line ends. A line is five sets of 160 bits, one per object; collisions and colours come from those, eight pixels at a time (`line_bits.rs`, `draw.rs`). A line that is the same as in the last frame is not drawn again.
  - A frame ends with the program's VSYNC, so it has as many lines as the program makes. On loading, the game is played without a picture until it has shown 60, or for 400 frames: their usual number of lines decides between NTSC and PAL and sets the frame rate. Frames that ended without a VSYNC do not count, and a number that no television could show is replaced by the standard one. A file name with `(PAL)`, `(Europe)` and the like also means PAL; folders are not looked at.
  - `cart2600/detect.rs` works out the kind of cartridge from size and code, `schemes.rs` does the switching. Only instructions that a cartridge needs count, and only as far as there are more than chance would give a file of that size (`evidence.rs`). What is not certain is tried out, the most likely kind first, and has to show a steady picture. A cartridge that passes none of this is refused.
  - Where the rules come from: Kevin Horton's [mapper document](http://blog.kevtris.org/blogfiles/Atari%202600%20Mappers.txt) (F8, F6, F4, FE, E0, 3F, FA, E7, F0, CV, UA, 3E, 0840, SB, EF, DPC), the [bank switching pages](http://www.taswegian.com/WoodgrainWizard/tiki-index.php?page=Bank-Switching) of the Woodgrain Wizard (WD, DF, BF, the other addresses of UA, the marks `TJ3E`, `EFSC` and `BFBF`) and [US patent 4,644,495](https://patents.google.com/patent/US4644495A/en) (DPC). Cartridges with an ARM processor are recognised by the condition field of ARM instructions. Take no rule from another emulator's code.
  - Found by comparing with Stella from the outside, not in any document: which accesses step DPC's random number. The patent says all of them, Horton only reads of the number. To add a kind, also add it to `CARTS` in `fuzz_tests.rs` and a column to `state_tests.rs`.
- 7800 (`console7800.rs`, `bus7800.rs`, `src/maria`):
  - Time is in MARIA's clocks, a quarter of the processor's cycle. The processor runs up to the point in a line where MARIA stops it; `maria/dma.rs` fetches the whole line at once and returns how long that takes. Accesses to TIA and RIOT take half a cycle longer.
  - MARIA takes no zone after the picture's last line. Lists end there, and in Asteroids the next bytes would ask for an interrupt.
  - Two pixels of 320B are transparent only if both are off, as the 7800 Software Guide says; in 160B and 320C the two colour bits alone decide, where ProSystem lets the palette's bits hide what is below.
  - `cart7800/mod.rs` keeps a copy of the 64 KiB address space, because that is what RetroAchievements reads; switched banks are copied into it at the end of a frame.
  - Cartridges: up to 52 KiB without banks, SuperGame with ROM or RAM at $4000, Activision, Absolute; POKEY at $4000, $440, $450 or $800. Headers disagree about which bit means Activision and which Absolute, so the size decides. Headers that ask for SOUPER, bank sets or RAM only MARIA reads are refused.
  - No BIOS: the console starts as the BIOS leaves it.
  - The time for fetching is that of the DMA table in the [7800 Software Guide](https://7800.8bitdev.org/index.php/7800_Software_Guide): 16 clocks for a line (24 for the last one of a zone), 8 or 10 for a header, 3 for a byte, rounded up to the processor's cycle, and 8 more once in a frame. Not included: the guide's cheaper fetches from DMA holes, and the up to 3 clocks that lining up with the processor can take.
- ProSystem takes no time for MARIA's fetching: a loop that counts gets through 2,507 turns in a frame there whatever the objects are. So Commando, with much on the screen, runs slower here than in ProSystem. That is no error. Without that time this core goes through Commando like ProSystem does.
- `fuzz_tests.rs` runs random programs on every kind of cartridge of both consoles: with and without drawing and sound, with and without skipping loops, with states loaded on the way, and with damaged states. `random_program_tests.rs` does the same with random instructions, which end up in places that the first kind never reaches. `ATARI_FUZZ_SEEDS` sets the number of programs for each cartridge; run some dozens before a release, with overflow checks: `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true ATARI_FUZZ_SEEDS=60 cargo test --release -p nostyra-atari --target-dir target/checked -- fuzz random`.
- Controls as with Stella and ProSystem (`system-catalog/src/atari_system_specs.rs`). The core does not use the kit's sticks: the D-pad turns the 2600's paddles. Paddles count as plugged in while the game has asked for them within the last second and for no joystick button. Opposite directions cancel each other.
- Save states: as in §3.9, each console (and the PAL 7800) with a tag of its own, and one fixture per console in `test-assets/states/nostyra_atari` (`cargo test -p nostyra-atari write_states -- --ignored`).
- Web: played by the web edition's own player (§5.2); 593 KB, 139 KB with gzip.

### 3.15 Own Atari Lynx core (`crates/nostyra-lynx`)
- Rules for own cores and the shared `nostyra-core-kit`: as in §3.9. Written from hardware documentation; Handy is compared only from the outside.
- The processor is a 65C02 inside Mikey, not the 6502 of `nostyra-cpu-6502`: more instructions (including the Lynx II's bit instructions `RMB`, `SMB`, `BBR` and `BBS`), other cycle counts, and none of the undocumented ones. It therefore lives in this crate (`cpu*.rs`). A cycle takes 5 ticks of 16 MHz, but 4 for bytes of the program that are read one right after the other (page mode of the RAM).
- Files: `.lnx`, `.lyx`, `.o` and `.bll`, told apart by their content, not their name. Without the 64-byte header the size of the file gives the page size, and six known cartridges are turned by their checksum, as in Handy. A file is refused if its encrypted loader is missing or damaged, or if the header asks for page sizes or an EEPROM that do not exist.
- No boot ROM is needed or used. `boot.rs` decrypts the loader at the start of the cartridge (RSA with the public exponent 3) and jumps to it. The public key follows from the encrypted loaders that homebrew tools publish with their plain text. The ROM area holds our own few bytes: calls into the emulator, and the page select routine that Atari's loader uses.
- Event driven, in ticks of 16 MHz. Timers are formulas, not counters (`timers.rs`): the next borrow is known, and a register is worked out when something reads it. The memory that display and refresh take from the processor is charged burst by burst (`thief.rs`).
- The sprite engine stops the processor while it paints, and an interrupt can stop it between two lines (`sprite.rs`). Nobody has published how long each step takes; the numbers in `sprite_timing.rs` were fitted to times measured on real consoles.
- Frames: the display rate is up to the game (usually 60 or 75 Hz), but libretro wants one fixed rate. `run_frame` always runs the same emulated time, 105 lines of 159 microseconds (59.9 fps), whatever the game does to its timers. Speed and sound are therefore right for every game, and a frame ends even when the display timer is off. A 75 Hz game shows about four of five pictures. If the game's own frame is within 0.4 % of ours, the end of ours moves along with it, so that each picture is shown exactly once. Drawing has no influence on any of this.
- Shortcuts for speed; each has to give the same result as the plain way it replaces:
  - Loops that only wait are skipped (`idle_loop.rs`). Whatever takes time from the processor has to go through `Bus::lose`, or the length of an iteration is measured wrong.
  - A line of the picture that has the same bytes and colors as in the last frame is not turned into pixels again (`picture.rs`).
  - Sound does work only where a level changes. A channel that only alternates between two levels, every 10 microseconds or faster, cannot be heard, and games silence channels that way: it is played as silence (`sound.rs`), while its registers go on as usual. What the listener hears of a channel is therefore part of a save state; without it every loaded state, and so run-ahead, would click.
- `random_program_tests.rs` runs random programs on four machines: as usual, without skipping loops, reloaded from its state after every frame (sometimes after a frame of run-ahead), and never drawing. States have to be identical, and so do picture and sound where they are made. `sprite_tests.rs` and `timer_tests.rs` compare with slow, simple models written from the manual, `state_tests.rs` loads damaged states. `NOSTYRA_LYNX_SEEDS` sets the number of cases; run some hundreds before a release (`NOSTYRA_LYNX_SEEDS=500 cargo test --release -p nostyra-lynx`).
- In-game saves: the EEPROM that the header names (byte 60), as `RETRO_MEMORY_SAVE_RAM`, 128 to 2048 bytes. Handy offers no save memory and writes `<content>.eeprom` to the save directory itself. Our bytes are the same as in that file, for all sizes, with 8-bit and with 16-bit words; checked in both directions with a self-written program. The runner loads and writes `content.eeprom` for this core, the file Handy uses (`CoreSpec.save_ram_file`). Handy loads only the first 1024 bytes of a 2048-byte file, so going back to Handy may lose the second half. The copy made at the first switch back, `content.eeprom.before-import-handy`, still has it; it is never renewed, so what our core saves there after that switch is in no copy.
- Buttons: A, B, L = Option 1, R = Option 2, Start = Pause. Games that are played upright turn the picture and the D-pad as Handy does. Select, which turns the screen in Handy, does nothing. Opposite directions on the D-pad cancel each other, as the console's cross can only be pushed to one side.
- `Memory::Work` is the whole 64 KiB of RAM at the console's addresses, also where registers cover it.
- Save states: as in §3.9, with the tag `NOSTLYNX` and the fixture in `test-assets/states/nostyra_lynx` (`cargo test -p nostyra-lynx write_state -- --ignored`).
- Hardware tests: the open-source `lynx-tests` programs, whose expected values come from real consoles, are not in the repository. On 2026-12-24 those for processor, page mode, math, timers, sound and memory map pass. In the sprite programs all pictures are right, but seven times are 1 to 2.5 % off; in the serial port programs one time is off by one unit. The one that needs a second console was not run.
- Real games: Blue Lightning, California Games, Chip's Challenge and Gauntlet - The Third Encounter (upright) were run into the game itself with scripted buttons. The pictures show the same as in Handy, a few frames apart, except for the size offset below, and the sound has the same pitch and nearly the same loudness. With a state saved and loaded after every frame, and with run-ahead by one and two frames, the sound of all four and of the test ROM is sample for sample that of plain play (2400 frames). Nobody has played a game through yet. Everything else was checked only with self-written programs and the hardware tests: EEPROMs, cartridges with a second select line or AUDIN as an address line, displays that do not run at 60 Hz, `.lyx`, `.o` and `.bll`.
- Speed on an Apple M4 Pro, 1800 frames in `compare_cores`, three runs on 2026-12-25, against Handy:

  | Game | Every frame drawn | Frame skip |
  |---|---|---|
  | Blue Lightning | 2.5x | 2.6x |
  | California Games | 4.4x | 4.6x |
  | Chip's Challenge | 2.8x | 2.9x |
  | Gauntlet | 3.6x | 3.7x |
  | `nostyra-test.lnx` | 1.5x | 1.7x |

  The test ROM never waits: it changes colors all the time, so nothing can be skipped.
- Deliberate differences from Handy, where the manual disagrees with it:
  - A tilted sprite moves after every line, also where it changes from one quadrant to the next.
  - Lines beyond the edge of the screen still stretch and tilt the ones that follow.
  - Size offsets: the parts of a sprite to the left of and above its reference point start from zero, only those to the right and below from the programmed offset, usually 0x7F (manual, "Horizontal and Vertical Size Offset"). In Gauntlet's character selection the part left of the Wizard's reference point is therefore a pixel away from where Handy has it: 579 pixels differ for as long as it is shown. With the same offset on both sides the picture is Handy's.
- Size offsets of flipped sprites: the manual does not say whether the side before or after flipping counts. For left and right it is the side before: the test "ALPINE FLIP" of `lynx-tests`, with its picture from a real console, fails otherwise. For up and down nothing at hand tells; that it is the same there is a guess (`sprite.rs`).
- Known differences from the hardware: the colors and bytes of a line are taken when its transfer to the LCD begins, so a color change in the middle of a line shows only on the next; decrypting the loader takes no time.
- Missing: the ComLynx cable. The port behaves as with nothing plugged in and hears its own echo, as on the console. Also missing are cartridges with hardware other than ROM and EEPROM.

### 3.16 Own PlayStation core (`crates/nostyra-psx`)
- First goal: the same machine everywhere. A save state made on one platform goes on in exactly the same way on every other. So there is no JIT (iOS and the web forbid it), and nothing of the host reaches the state: no floating point, no `usize`, no clock, no thread. Rules for own cores and the shared `nostyra-core-kit`: as in §3.9.
- Files: `.cue`/`.bin`, `.chd`, `.pbp`, `.iso`, `.img`, `.m3u` with several discs, and single programs (`.exe`). Discs are opened by path through `content-file-source` and read sector by sector (`disc-image`, `CdImage`), never whole.
- No BIOS file is needed. `bios*.rs` do in Rust what the documentation says the BIOS does. All data of its kernel lies in the console's own memory at the documented places, where games patch it, so a save state holds it anyway. `examples/play.rs` prints a line such as `missing call: A(5F)` when a game asks for a function that is not there.
- Event driven, in cycles of 33.8688 MHz. Video clock, timers, DMA, drive, sound and serial port are worked out from the time, with whole numbers only. Events come between blocks of opcodes, and where a block ends depends on the program alone, never on what is decoded already.
- Shortcuts for speed; each has to give the same result as the plain way it replaces:
  - Opcodes are decoded once and run in blocks (`code.rs`, `op.rs`, `run.rs`). `plain.rs` runs them one by one; it takes the rare cases, such as a jump behind a jump, and is what the tests compare with (`random_program_tests.rs`).
  - Loops that only wait are skipped (`idle_loop.rs`). Most games count down a time limit while they wait for the picture, so it is not enough that nothing changes: the core proves that each round does the same with values that move by a fixed step, and skips as many as fit before the next event. It never skips while a loaded value is still on its way to its register. In the four test games this took 32 % to 44 % off the whole computing time. `PLAY_SLOW=1` switches it off in `play.rs`; `idle_loop_tests.rs` compares both ways.
  - Sound is worked out in batches, when the program looks, when an interrupt may come, or at the end of the frame. Turning sound off changes only what goes out.
- Pictures are drawn in software at the original size. Video memory is part of the state, so skipped frames are drawn there too and only not shown. Skipping frames therefore saves little time.
- Save states (`save_state.rs`): as in §3.9, with the tag `NOSTPSX` and one fixture per version in `test-assets/states/nostyra_psx` (`cargo test -p nostyra-psx write_state -- --ignored`), in which every part of the console is at work. The large blocks have names in the layout, too. `AFTERWARDS` in `state_tests.rs` holds a hash of the state and the sound ten frames after each fixture: change it only if the emulation was meant to change. About 4 MB. A state names its disc, the disc in the drive and the BIOS, but holds no paths and no disc data. The disc's number comes from the volume descriptor and `SYSTEM.CNF`, so it is the same for every kind of image file. With another disc, or without the BIOS file it was made with, a state is refused with a message. Values of damaged states are brought back into reach in `after_loading`; a field that an event or an index depends on has to be repaired there.
- **Loading a state also brings back both memory cards as they were at that time.** What was saved in the game since then is gone from the cards, and the frontend writes the old cards to the files. This differs from PCSX ReARMed. It has to be so: a game remembers what is on a card, and run-ahead and rewind load states all the time. Normal play with run-ahead or rewind switched on loses no save (`saves_with_run_ahead_and_rewind_reach_both_files`). Continue warns when either card is newer than the resume point (§4, *Resume*). Measured on macOS (2026-12-25): a state of PCSX ReARMed holds no card data, and loading one leaves both files as they are.
- Memory cards: card 1 is `RETRO_MEMORY_SAVE_RAM` (128 KiB), card 2 the file `pcsx-card2.mcd` in the save directory, both with the same bytes as in PCSX ReARMed. The core also shows card 2 as memory `(1 << 8) | RETRO_MEMORY_SAVE_RAM`, so that the apps can compare and write it. A save made in Tear Ring Saga was read by the other core, in both directions.
- Options: `nostyra_psx_bios` (`built-in`, `from file`), `nostyra_psx_controllers` (`dualshock`, `dualshock, analog on`, `digital`), `nostyra_psx_multitap` (`none`, `port 1`, `port 2`, `both ports`). They count from the next start of the game. The apps have no setting for them: desktop games get the first value of each, phones the same (`mobile_core_options`), and online rooms for 3–4 players `port 1`. "From file" looks for `scph5500.bin`, `scph5501.bin` or `scph5502.bin` (Japan, America, Europe) in the system directory and falls back to the built-in BIOS with a message.
- Controllers: a DualShock starts with its sticks off, as on the console, and games turn them on. While they are off, the left stick counts as the cross from half its travel. For a game that waits for the Analog button there is `dualshock, analog on`. Device 517 (`(2 << 8) | 5`) means that this button was pressed: the sticks go on, and back to the usual pad they go off. The kit tells the machine only when the device of a port changes, so run-ahead, rewind and loaded states never force the mode. Only phones send it. Both motors. With multitaps up to eight players, those at the first port first; only cards A of an adaptor exist. Opposite directions cancel each other.
- Tests: `states_go_on_the_same_natively_and_in_webassembly` exchanges states between the native build and WebAssembly (needs Node.js; skipped with a note without it, `PSX_TEST_NEEDS_WASM=1` makes that a failure). `sound_tests.rs` compares voices, reverb, XA and songs sample by sample with a state loaded in every frame, with run-ahead, and with sound and picture off. `PSX_TEST_SEEDS=<number>` asks for more random cases (24 by default); run some hundreds with `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true` after larger changes.
- Achievements: the memory map has the main RAM at 0 and the scratchpad at 0x1F800000, its real address, which rcheevos reads at 0x200000.
- Online: 0 mismatches in the synctest with two players and with four on a multitap, with the test disc and with four real games over 6000 frames (Chocobo Racing, Tear Ring Saga, ISS Pro Evolution 2, The Legend of Dragoon). Three runners on one computer also stayed equal. Nobody has played it online yet.
- Memory on phones: a state has 3,975,563 bytes, so phones get no rewind for this core. In an Android emulator the app grew by 16 MB with the core running, and by 20 MB more at its peak while 20 states were saved and loaded.
- Hardware tests: `PSX_TEST_PROGRAMS=<folder>` with a release of github.com/JaCzekanski/ps1-tests, `cargo test --release -p nostyra-psx hardware -- --ignored`. All 1150 GTE results are those of the console. Of 11 programs that draw, nine leave the same pixels as a console; `lines` differs in 64, `transparency` only where nothing was drawn.
- Real games: Tear Ring Saga (NTSC, Japan), Chocobo Racing (NTSC), The Legend of Dragoon (four discs in an `.m3u`) and ISS Pro Evolution 2 (PAL, songs on the disc) were run into the game itself. Over 9000 frames each, native and WebAssembly end in the same state; over 5400 frames, a state loaded in every frame, other pictures and no sound change neither the state nor a sample. 50000 frames each ran without a missing BIOS call. Compared with PCSX ReARMed, the sound correlates by 0.99 or more where it was aligned (Tear Ring Saga: without its reverb); ours is about a third louder. Changing discs was checked with The Legend of Dragoon, also with states from before and after the change. One map of Tear Ring Saga was played to a save; nobody has played a game through yet.
- Speed on an Apple M4 Pro, 6000 frames with scripted buttons, frames per second:

  | Game | Native | PCSX ReARMed | Ratio | WebAssembly (Node 24) |
  |---|---|---|---|---|
  | ISS Pro Evolution 2 (50 Hz) | 1318 | 632 | 2.1x | 648 |
  | Tear Ring Saga | 1705 | 672 | 2.5x | 1141 |
  | Chocobo Racing | 1799 | 813 | 2.2x | 1190 |
  | The Legend of Dragoon | 1726 | 819 | 2.1x | 1073 |

  PCSX ReARMed drew without its extra thread. Its macOS build is as fast with the recompiler switched on as off, so it seems to run without one. Where its recompiler works, for example on Android, it may well be faster than this core; that was not measured.
- Web: played by the web edition's own player (§5.2); 716 KB, 259 KB with gzip. Discs are read on demand, never whole. No disc change or rumble there.
- Known differences from the hardware:
  - Drive: seek times are approximate, changing the speed takes no time, `Pause` never fails. No `.sbi` files, so discs with LibCrypt protection do not run. BIOS functions read files at once.
  - Picture: MDEC colours are off by at most one step in 15 bits. The speed of 8-bit textures was worked out from that of the others.
  - Sound: an interrupt can come up to eight samples late, XA with 18900 Hz is only doubled, XA emphasis is ignored.
  - BIOS: no Kanji font (`B(51h)` returns an empty place). None of the four games asked for it.
  - Code that is changed while the instruction cache still holds it runs in its new form.
- Not tested: a real BIOS file, real `.chd` and `.pbp` discs (only made-up ones), a multitap game played by people, real phones (only an emulator and a simulator), rumble on real hardware, browsers other than Chrome, Windows and Linux.
- Written from hardware documentation (psx-spx by Martin Korth and others) and hardware tests. PCSX ReARMed is compared only from the outside; its code is not used.

### 3.17 Own Nintendo DS core (`crates/nostyra-nds`)
- Goal: replace melonDS DS and bring the DS to phones and the web. On the desktop it is the default (experimental), with melonDS DS beside it, on Android, iOS and the web it is the only core of the system. Rules for own cores and the shared `nostyra-core-kit`: as in §3.9; no JIT and nothing of the host in a state, as in §3.16. Safe Rust only.
- Files: decrypted `.nds`. Encrypted, cut and foreign files are refused with a message. No BIOS or firmware file: `bios*.rs` and the small ARM programs in `bios/` do what the documentation says, `firmware.rs` makes the user settings, and a game starts at once without the console's menu.
- One time line in cycles of 67 MHz for both processors. They take turns until the next event, at most 256 cycles each while both are awake; an event happens when both have reached it. Longer turns hide from one what the other has just written: with 1024 cycles the story of Phantom Hourglass ran a third too slowly.
- The ARM9's caches are not emulated. An access through the data cache costs three cycles more, which is what the misses come to on average (`Wait::CACHED`). This decides how fast games load and unpack: with less, Phantom Hourglass gets ahead of itself and shows a garbled name in its Battle menu.
- Opcodes are decoded once (`code.rs`, `decode_*.rs`) and run by `run.rs`; writes to decoded code are noticed with marks per 16 bytes.
- 3D: `gx*.rs` is the geometry engine, `raster*.rs` draws. The picture is started at line 215, when the lists are complete, and needed from line 0 of the next frame on.
- **Drawing thread** (`raster_helper.rs`): the picture is drawn in bands of 32 lines. One thread that lives as long as the core draws from the top on while the machine runs on. If the machine needs a line of a band that nobody has begun, it draws the band itself; it waits only for one that is being drawn. State, picture and sound are byte for byte those of one thread (`thread_tests.rs`). With one processor, on the web, or if no thread can be started there is only one.
- Options: `nostyra_nds_drawing_thread` (`enabled`, `disabled`), `nostyra_nds_lid` (`open`, `closed`) and `nostyra_nds_swap_screens` (`enabled`, `disabled`). All may change while the game runs. With the last one off nobody can swap the screens, and a state made with swapped screens shows them in order: phones need this, because they lay the touch screen over the lower half of the picture. **The lid folds the console**, which some puzzles ask for. It is an item of the pause menu (`CoreSpec::lid`) and a hotkey without a default key, `toggle_lid`; never L2, which rewinds. A game starts with the lid open, and the lid is not saved. The host reports the change through `RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE` (`CoreSession::set_core_option`); `Machine::OPTIONS_CHANGE` in the kit switches this on.
- Controls: the DS buttons, touch by pointer or with a cursor (right stick, R2 presses), L3 blows into the microphone, R3 swaps the screens. The screens stand on top of each other, 256 x 384.
- Saves (`backup*.rs`): the kind of chip is worked out from what the game sends, without a list of games. Until the game has written, the core reports 1 MiB, then the size of the chip, and **never less than what holds data**. `.srm` files have the sizes and bytes of melonDS DS. The runner knows of the late size (`CoreSpec::unsettled_save_ram`): a state from before the first write brings the 1 MiB back, and what is empty behind the length of the file is then not written, nor counted in the CRC of a resume point. Any other size is written as the core reports it, so a file that began too short grows to the size of the chip.
- **Not supported: flash of 8 MiB** (from memory only Band Brothers DX has it; not tried). Once such a game has written behind the first 1 MiB, or read 16 bytes or more there, nothing is written any more, not even after a reset: a file from elsewhere stays as it is, the game does not save, and a message says so. Fewer bytes count as a look for the end of a smaller chip. A game that writes before it has looked there would leave a file of 1 MiB.
- **Known gap in telling the chips apart**: a program whose very first access is a write in one loop, or that sends everything through one function, with a size that is no multiple of 8, can be taken for one with addresses of another length. Other bytes of the file are overwritten then. None of the 13 games does it.
- Save states (`save_state.rs`): as in §3.9, with the tag `NOSTNDS` and one fixture per version in `test-assets/states/nostyra_nds` (`cargo test -p nostyra-nds write_state -- --ignored`), made in a 3D scene with sound while the save chip is being read and the rest of the console is at work. `AFTERWARDS` in `sample_tests.rs` is what comes of it, as in §3.16. 6,633,063 bytes. A state names its game and holds no pictures and no time of the computer. A state holds the in-game save, as in §3.16: loading one takes the save back to that time.
- Tests:
  - `cargo test --release -p nostyra-nds`. `wasm_tests.rs` compares with WebAssembly (needs Node.js). The golden numbers in `state_tests.rs` change with every change of the emulation; check real games before writing new ones.
  - `test-assets/roms`: `nostyra-test-load.nds` (heavy 3D), `-effects` (all 3D effects and sound), `-save`, `-chips` (every kind of save chip). Sources and build scripts are in `src/`.
  - `examples/measure.rs` compares one drawing thread with two and is made for phones; `examples/bench.rs` measures a script of buttons.
- Speed on an Apple M4 Pro, from the start of the game into the game itself with scripted buttons, every picture drawn, frames per second:

  | Game | Native, with the drawing thread | melonDS DS | Ratio | WebAssembly (Node 24), in the game, busy computer |
  |---|---|---|---|---|
  | Mario Kart DS | 756 | 262 | 2.9x | 276 |
  | Metroid Prime Hunters | 1060 | 348 | 3.0x | 274 |
  | Golden Sun: Dark Dawn | 548 | 194 | 2.8x | 259 |
  | New Super Mario Bros. | 528 | 209 | 2.5x | 217 |
  | Spirit Tracks | 688 | 245 | 2.8x | 481 |
  | Pokemon Platinum | 1201 | 501 | 2.4x | 580 |
  | Castlevania: Dawn of Sorrow | 1122 | 353 | 3.2x | 419 |

- Speed on a phone (TECNO LJ6, Helio G99, on its two Cortex-A76), every picture drawn, with sound, milliseconds per frame:

  | Scene | One thread | Two threads |
  |---|---|---|
  | Load program, heavy / limits | 10.6 / 13.0 | 6.5 / 8.3 |
  | Effects program, heavy / limits | 14.5 / 17.6 | 8.9 / 11.5 |
  | Golden Sun | 7.8 | 6.4 |
  | Metroid Prime Hunters | 8.3 | 6.7 |
  | Mario Kart DS | 7.9 | 5.7 |

  Measured on a cool phone with a build that was up to 2 % faster. A warm phone clocks lower and takes about a tenth longer.
  If Android puts the second thread on a slow Cortex-A55, two threads can be up to about 1 ms slower than one in these games.
- Checked with 13 real games, each into the game itself: Mario Kart DS, New Super Mario Bros., Metroid Prime Hunters, Castlevania, Golden Sun: Dark Dawn, Phantom Hourglass, Spirit Tracks, Pokemon Platinum, HeartGold and Black, Explorers of Sky and two Fire Emblem games.
  - 5000 frames each: a state loaded in every frame, run-ahead and skipped pictures give the same state, picture and sound as plain play, natively and in WebAssembly.
  - 30 minutes of game time each with random buttons and touches: no crash, no hang, no lasting silence.
  - Damaged ROMs, save files and states of the 13 games and of our two test programs, with overflow checks on: no crash and no hang.
  - `.srm` files went back and forth with melonDS DS, with equal sizes.
- **Not tried with a real game**: saves on 512 byte and 64 KiB EEPROM and on FRAM; only the program of our own uses them. FRAM could not be compared with melonDS DS either. NAND saves are missing.
- Not there: DSi mode, Wi-Fi, the GBA slot. Games find no other console and no network.
- Known differences from the hardware:
  - Processors: DMA reaches the TCMs. LDM and STM with an empty list only move the base register; the ARM7 of the console also loads or stores R15. An ARM9 stopped by a full geometry FIFO goes on when it is half empty.
  - 3D: wire-frames whose texels are translucent are blended. With edge marking and smooth borders the edge colour is a little too strong at the upper border of a polygon. Strips at equal depth can come out in another order than in melonDS DS. 2000 different textures of 1024 x 1024 in one picture take about 3 s; no game can do that in earnest, as they all lie in the same 512 KiB. A front face at the same depth as a back face does not win. The error bits for the colour buffer and the texture matrix stack are never set.
  - 2D: windows compare lines with 8 bits only. Video memory given to somebody else in mid-frame counts from the next line on. A layer switched on in mid-frame appears at once. A bank shown directly must be mapped as plain memory. Writes to VCOUNT and the switches in POWCNT for single units do nothing. Capture with 128 pixels reads source B, and scrolled 3D, as if it were full size. Darkening by one half gives 32 for the brightest of 64 steps where melonDS DS gives 31.
  - A state saved in mid-picture (only a sleeping machine stops there) draws its 3D picture anew: it can differ in that one picture if a program has changed the textures or the 3D registers since line 215, or while it is being captured.
  - `reset` keeps a second copy of the ROM for a moment.
- Not tested: Windows and Linux, playing by hand for long, the sound by ear.
- Written from hardware documentation (GBATEK by Martin Korth, ARM manuals). melonDS DS is compared only from the outside; its code is not used.

### 3.18 Own Nintendo 64 core (`crates/nostyra-n64`)
- Goal: replace Mupen64Plus-Next, and play Nintendo 64 games at full speed on phones without OpenGL and without a recompiler. On the desktop it is the default (experimental), with Mupen64Plus-Next beside it, on Android, iOS and the web it is the only core of the system. Rules for own cores and the shared `nostyra-core-kit`: as in §3.9; nothing of the host in a state, as in §3.16. Safe Rust only.
- Files: `.z64`, `.v64`, `.n64`; all three give the same states. Always with the Expansion Pak (8 MB). No PIF or other system file is needed: `boot_chip.rs` answers for the chip in the cartridge.
- One time line of 93.75 MHz. The units run in slices whose ends depend on that clock alone, never on the host or on what is decoded already.
- CPU: opcodes decoded once and run in blocks (`code.rs`, `run.rs`), with a function for each kind that goes on to the next one's (`chain.rs`, as in §3.19; not on the web); loops that only wait are skipped (`run.rs`). Caches count for the timing only; what runs is always what is in memory. FPU (`fpu.rs`): the host's arithmetic only where IEEE 754 leaves no choice, everything else in whole numbers (`soft_float.rs`). `fpu_check.rs` boils 400,000 rounds of operations down to one number, the same on every platform.
- RSP (`rsp*.rs`, `vector*.rs`): runs the game's own microcode, so there is no list of known games. Its instructions go on to each other like those of the CPU (`rsp_chain.rs`).
- RDP (`rdp*.rs`): draws in software into RAM like the console, at the original size. Pixels go through the pipeline in batches, one simple loop per step, which the compiler turns into vector instructions.
- **Drawing thread** (`rdp_helper.rs`, `sharing.rs`): draws for the RDP in a copy of RAM of its own; pages that a command needs go along with it. A page that was drawn on is marked, and whoever touches the drawn part of it waits for just the commands that drew there. How long a command takes on the console is known from its outline (`rdp_outline.rs`) without drawing it. State, picture and sound are byte for byte those of one thread (`thread_tests.rs`, `examples/compare_threads.rs`). With one processor, or on the web, there is only one thread.
  - **The machine waits for the thread without going to sleep**, up to 50 ms. A phone chooses the clock of its processors by how busy they are. At the pace of play two threads that sleep in turns look idle: the TECNO LJ6 ran them at 1.1 GHz instead of 2.2, and Ocarina of Time, Majora's Mask and Conker were slower with two threads than with one. Runs without pauses do not show this, so measure on the phone with `--pace`.
  - A game that reads its picture right after ordering it can still be slower with the thread. So the core watches how long it waits (`who_draws.rs`). Above a quarter of the drawing and a tenth of the frame, the two ways take turns for some frames. If three pictures in a row are only waited for, that is enough; one alone is not, as the phone may have had the thread on a slow processor. The first 120 frames with pictures never count, at the start of a game and whenever nothing was drawn for a while: a thread that has slept is on a slow processor then, or on that of the machine, and seems to be of no use where it saves a third of the time later. Nor is there a decision while next to nothing is drawn. A turn in which one frame takes half as long again as any other is made again, twice at most. The thread stays only if it is faster on average and in the slowest frames; in doubt it rests. Without pauses between the frames, as in fast forward, only the average counts. A decision against the thread holds for 2.5 seconds at first and ten at most, one for it four times as long. It ends when a light scene comes, such as a loading screen, or one that is half as heavy again. Only this choice depends on the host's clock.
- Options: `nostyra_n64_drawing_thread` (`enabled`, `disabled`) and `nostyra_n64_pak1` (`automatic`, `controller pak`, `rumble pak`). Both count from the next start of the game, and are rows of the pause menu's Options (`CoreSpec::player_options`).
- Controllers: four, with the stick. The first one has a Controller Pak and a motor at the same time, the others a motor only.
  - Most games that want a motor look for it whether there is a memory or not (`paks.rs`). GoldenEye 007 reads the label of the memory and then never asks for a motor. That it leaves the files alone shows only later, and no way is known to see it in time. So **every game keeps the memory**, and GoldenEye is on a list of games that get the motor only. Any other game of this kind has no rumble until the user chooses `rumble pak`. Ocarina of Time, Majora's Mask, Rogue Squadron and Super Robot Taisen 64 rumble by themselves. Conker finds the motor next to the memory in the same way as without one; that it then turns in play has not been seen. Super Mario 64, Mario Kart 64 and Ogre Battle 64 never ask for a motor.
- Saves (`saves.rs`): EEPROM of both sizes, SRAM, Flash and Controller Paks in one `.srm` of 296,960 bytes with the layout of Mupen64Plus-Next. Taken over in both directions with real games: EEPROM 4 kbit (Super Mario 64) and 16 kbit (Conker), SRAM (Ocarina of Time), Flash (Majora's Mask), Controller Pak (a ghost of Mario Kart 64). SRAM of 768 kbit is not shared: Mupen64Plus-Next puts its three banks on top of each other, so one of the two cores would lose data.
- Save states (`save_state.rs`): as in §3.9, with the tag `NOSTN64` and one fixture per version in `test-assets/states/nostyra_n64` (`cargo test -p nostyra-n64 write_state -- --ignored`), made while the RSP and the RDP are in the middle of their work, with data on every kind of save. `AFTERWARDS` in `sample_tests.rs` is what comes of it, as in §3.16. 9,754,494 bytes. A state names its cartridge, and one of another game or region is refused. It holds the in-game save, as in §3.16: loading one takes the save back to that time. Every number of a damaged state is brought back to what the machine can hold.
- Picture (`vi.rs`): the part of the television that games fill, with the black border that some leave around a smaller picture, always 4:3. Without the dots at the sides that the VI hides that is 312x237 in most games; up to 640x576. Fields of interlaced pictures are woven together, also if the program gives both the same place. Sound is always 48 kHz.
- **Achievements read without waiting for the whole picture.** `SYSTEM_RAM` waits until everything is drawn, which netplay needs. A core may export two more functions for whoever reads a few bytes per frame (`nostyra-core-kit`): `nostyra_memory_place(id)` tells where a block is, and `nostyra_prepare_memory(id, offset, length)` completes a part of it (`Machine::memory_place`, `Machine::prepare_memory`). `libretro-host` looks for both by name (`CoreSession::memory_place`, `memory_preparer`; the latter does nothing once the core is closed), and `LazyMemoryRegions` calls them for the frame check and before each read. Every other core is read as before. With 500 reads per frame: GoldenEye 007, Conker and Super Mario 64 take 0.6 % longer with achievements on (M4 Pro, two threads); when every read waited for the whole picture, Super Mario 64 took 28 % longer. An address inside a picture that is being drawn still has to wait for it.
- Tests:
  - `cargo test --release -p nostyra-n64`. `wasm_tests.rs` compares with WebAssembly (needs Node.js; `N64_TEST_NEEDS_WASM=1` makes its absence a failure). Run larger changes with `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true` too.
  - `test-assets/roms`: `nostyra-test.z64` and `nostyra-test-n64-load.z64` (own microcode for geometry and sound). Sources are in `src/`.
  - `examples/bench.rs`: `--thread` draws on a second processor, `--pace` starts every frame at its time as in play, `--features profile` gives the time per unit.
- Checked with nine real games, each into the game itself: Super Mario 64, Ocarina of Time, Majora's Mask, Mario Kart 64, GoldenEye 007, Conker's Bad Fur Day, Super Robot Taisen 64 (Japan), Ogre Battle 64, Rogue Squadron (Europe, PAL). In 14 scenes of these games:
  - 900 frames with random buttons, the state handed from the native build with two threads to WebAssembly, to the Intel build and back after every frame, equal the state of a console that just ran, byte for byte.
  - Each of the nine games ran for 30 minutes with random buttons, with one thread and two side by side and overflow checks on: picture and sound equal in every frame, the state every 30 seconds. Random buttons leave a game soon, so five games ran for another 30 minutes that start again from the scene every three minutes, without Start. Once the screen of Super Robot Taisen 64 stayed black: a fault of the game (a direction in one certain picture while the choice of the hero fades out), which shows in Mupen64Plus-Next with the same buttons in the same frame.
  - Damaged files with overflow checks on: 11,200 states, 1,080 cartridge headers and 108 saves. Nothing crashed or hung; the slowest frame took 0.8 s.
  - Pictures were compared with Mupen64Plus-Next (Angrylion) by eye and with thousands of random shapes pixel by pixel.
- Speed on an Apple M4 Pro, 200 frames of each scene, every picture drawn, with sound, milliseconds per frame (99 of 100 frames are faster than the number in brackets). A frame has 16.7 ms, in Rogue Squadron 20:

| Scene | One thread | Two threads | WebAssembly (Node.js) |
|---|---|---|---|
| GoldenEye 007 | 5.0 (7.4) | 3.4 (4.8) | 7.0 (10.1) |
| Rogue Squadron | 4.4 (9.1) | 2.9 (5.1) | 6.6 (14.6) |
| Conker, intro | 5.2 (6.6) | 3.7 (4.5) | 7.3 (9.1) |
| Conker, in play | 3.6 (6.9) | 2.6 (5.0) | 5.0 (9.4) |
| Super Mario 64 | 3.7 (4.3) | 1.9 (2.0) | 4.6 (5.2) |
| Mario Kart 64, race | 2.6 (4.6) | 1.6 (3.1) | 3.5 (6.2) |
| Mario Kart 64, intro | 3.3 (5.0) | 2.0 (2.6) | 4.4 (6.8) |
| Ogre Battle 64, story | 4.1 (6.5) | 2.5 (3.4) | 5.6 (8.8) |
| Ogre Battle 64, map | 3.7 (5.2) | 2.7 (3.2) | 5.0 (6.7) |
| Ocarina of Time, field | 2.8 (6.2) | 2.1 (6.1) | 3.7 (8.4) |
| Ocarina of Time, house | 1.4 (3.4) | 1.2 (2.8) | 1.8 (4.3) |
| Majora's Mask | 2.9 (6.9) | 2.0 (4.4) | 3.9 (9.1) |
| Super Robot Taisen 64 | 1.8 (2.8) | 1.2 (1.5) | 2.5 (4.0) |
| Super Robot Taisen 64, fight | 2.9 (5.8) | 1.9 (3.4) | 3.8 (7.6) |

- Speed on a phone (TECNO LJ6, Helio G99, on its two Cortex-A76, battery at 34 °C), at the pace of play, average and 99 of 100 frames in ms:

  | Scene | One thread | Two threads |
  |---|---|---|
  | GoldenEye 007 | 19.0 / 28.8 | 12.0 / 16.8 |
  | Rogue Squadron (PAL) | 18.0 / 36.2 | 12.1 / 26.7 |
  | Conker, intro | 20.8 / 27.4 | 13.9 / 16.6 |
  | Conker, in play | 14.3 / 28.1 | 10.9 / 20.7 |
  | Super Mario 64 | 15.0 / 17.9 | 8.6 / 13.2 |
  | Mario Kart 64 | 13.0 / 22.0 | 10.1 / 13.8 |
  | Ogre Battle 64 | 16.4 / 26.4 | 10.8 / 16.8 |
  | Ocarina of Time, field | 11.7 / 29.0 | 11.6 / 28.7 |
  | Majora's Mask | 12.6 / 32.4 | 10.1 / 29.6 |

  All reach full speed on average. Games that make 20 or 30 pictures a second put the work of a picture into one frame, so single frames still take longer than their time in Rogue Squadron, Conker, Ocarina of Time and Majora's Mask. Over 900 frames, Conker in play has 26.5 ms instead of 20.7, because the trials without the thread count as well.
- Known differences from the hardware:
  - RDP: where the second cycle, the alpha comparison or `COMBINED` use the texel of the next or the previous pixel, that of the same pixel is taken, so an edge can be off by one pixel. Bilinear filter at the end of a tile with a fraction. 4-bit indexed textures without a palette.
  - VI: the first and the last line of its filters. Noise of the gamma dither.
  - Sound: switching the DAC off does not stop it, and a new rate counts from the next buffer on.
  - Bus: details of PI timing and open bus, single steps of the RSP, its DMA-busy flags; the CPU's timer comes up to one block of opcodes late.
  - A window that begins above the television ends with its last line; Mupen64Plus-Next shows some more.
  - What a cheat writes through the `SYSTEM_RAM` pointer does not reach decoded code or the drawing thread's copy. The apps only read there.
- A fault in the drawing code ends the app, on the thread as well as without it: the settings and pictures that the thread had are lost, so the machine cannot go on.
- Not there: 64DD, Transfer Pak, other sizes than the original.
- **Never tried with a real game**: cartridges with the 6105 chip that ask it questions while they run (the answers come from its documentation), SRAM of 768 kbit, the clock in a cartridge (Animal Forest; not emulated). Also not tried: rumble on a real controller, Windows, Linux, browsers other than Chrome, a game played through by a person.
- Written from hardware documentation (n64brew.dev, the manuals of the VR4300) and measurements. Mupen64Plus-Next is compared only from the outside; its code is not used.

### 3.19 Own Dreamcast core (`crates/nostyra-dreamcast`)
- Goal: play Dreamcast games at full speed on phones without OpenGL and without BIOS files. On the desktop it is the default (experimental), with Flycast beside it, on Android, iOS and the web it is the only core of the system. Rules for own cores and the shared `nostyra-core-kit`: as in §3.9; nothing of the host in a state, as in §3.16. Safe Rust but for two files of `src/jit`, the way into translated code (`memory.rs`) and back (`calls.rs`), and for two of `src/lanes` that name vector instructions (`neon.rs`, `sse.rs`), which only work on registers.
- Files: `.gdi`, `.cue`, `.chd`, `.m3u` for games with several discs, and `.elf` for programs of our own. Discs are read sector by sector through `disc-image` and are never in memory as a whole, in a browser neither. `bios.rs` does what programs ask of the BIOS; its font is not there.
- Phones read the disc in place (`mobile_staged_game.rs`): Android's document provider gives a descriptor, and `content-file-source` puts a link to `/proc/self/fd/N` where the core looks for the track. A link is never opened as a path, which Android forbids for shared storage: the descriptor is duplicated and read with `pread`. Only `com.android.externalstorage.documents` is read this way; other providers may need the network, so their discs are copied. iOS clones the file, which costs neither time nor space on the same APFS volume. A sector that cannot be read ends the command of the drive with "no disc", and the game goes on.
- One time line of half cycles of the SH-4 (`bus.rs`). Every opcode has a fixed price. Events are looked at only behind a jump that is taken or has a slot, at the end of a page of 4 KiB, and behind loads and stores outside of main memory. These places belong to the program and not to the way in which code is cut, so translated code does the same.
- CPU (`run.rs`, `plain.rs`, `code.rs`): opcodes are decoded once, one number of 64 bits for each place in RAM. A write to decoded code throws its page away. Each kind of instruction has a function of its own (`chain.rs`), which goes on to that of the next instruction, over jumps too. The compiler makes a jump of that call only if no registers have to be kept, so whatever is rare gives up before it has done anything (`QUICK` in `plain.rs`) and runs in a function of its own. WebAssembly has no such jumps, and builds with debug assertions do not rely on them: there the main loop looks for each next instruction. Both ways have to do the same.
  - **Translated code** (`src/jit`) on macOS, Windows, Linux and Android, for ARM64 and for x86-64 with AVX2, BMI2 and FMA; `build.rs` decides (`cfg(translates)`). Blocks end where the interpreter looks at events, take the same time and leave the same bits, so states go from one way to the other. All registers of the SH-4 have fixed places in the machine's registers, so blocks lead into each other without loading any. What is rare goes to the interpreter, one instruction at a time (`calls.rs`), and the interpreter still finds the loops that only wait. A block that was changed is dropped; one that changes all the time is left to the interpreter (`known.rs`).
  - iOS allows no translated code. In browsers it was tried on 2026-12-31 and left out: the SH-4 was about a fifth of a picture's time there (about a third since drawing became quicker on 2027-01-01), pictures took the same time within 5 %, and more of them were late while new modules were compiled.
  - Pairs of instructions that often follow each other in all games run as one (`pairs.rs`), and so do rows of division steps. The second one stays in its place, for whoever jumps right to it.
  - Loops that only wait are skipped (`wait.rs`, `walk.rs`): after proof that all rounds until the next event end alike, not after a list of known loops.
  - FPU (`fpu.rs`): the host's arithmetic only where IEEE 754 leaves no choice; what is no number gets fixed bits; sines come from a table that the core calculates itself.
- Pictures (`tiles.rs`, `scene.rs`, `tile.rs`, `paint.rs`): triangles are sorted into tiles of 32x32 dots and written to video memory as the chip does it. The start of a picture takes a copy of the pages that have changed; threads draw it tile by tile from there, and whoever looks at the place where it goes waits for it. State, picture and sound are the same with any number of threads.
  - **Eight dots at once** (`src/lanes`): compilers find vector instructions for simple loops, but not for texels from eight places, and detours through memory cost more than the sums. So the instructions are named, for ARM64, x86 (SSE2 only) and WebAssembly; `plain.rs` does the same without any, for other processors. `lanes/tests.rs` compares each instruction with it. A number for all lanes needs its own function (`all_words` and the like): made from an array, the compiler calls `memset` for it, which took a quarter of the time.
  - A triangle is looked at only in the rows that it can cover, worked out for each column of eight dots (`Outline::rows_of`). Before that, two of three groups had no dot inside.
  - Everything of the chip that the manual describes but super-sampled textures: all three ways to sort, punch-through, fog, palettes, YUV, compressed and small sizes of textures, bump maps, trilinear filters, modifier volumes with two sets of colours, the second colour buffer, clips.
  - **A picture has a fixed price** (`cost` in `tile.rs`, `MOST_EFFORT` in `scene.rs`): lists without an end and heaps of shapes in the same place would take minutes. Steps are counted, not time, and tiles share them evenly. The heaviest tile of a game took a tenth of its share.
- Sound (`aica.rs`, `arm.rs`, `voice.rs`, `dsp.rs`, `music.rs`): the ARM7, 64 channels with ADPCM, the effects processor, and music from audio tracks. Always 44.1 kHz. The layout of the effects processor's instructions is not in any document at hand: it was found out from the programs of three games and checked with our own.
- **Without a BIOS there is no menu.** A game that leaves to the menu starts again from the disc in the drive. If that disc cannot be started, the core says so once and waits until the drive was opened and closed again (`Console::start`, `GdRom::is_refused`). Cards, calendar and drawing threads stay as they are.
- **The drive serves one command at a time** (`gdrom.rs`), and keeps it until its program has asked how it went. Taking the next one before that stopped Shenmue at its first door: another part of the game took the news away. A command that is ended early is over like any other, and the fourth word of its results says whether something is on its way; without both, Black-Matrix AD stopped when a line was skipped while its voice was read. Only long runs showed this, so play for a while after changes here.
- Changing discs (`tray.rs`): programs see the drive open for half a second at least, then the first command fails, as on the console. Soulcalibur, Dead or Alive 2, Sonic Adventure 2 and Black-Matrix AD leave to the menu when the drive is opened.
- Controllers (`maple.rs`, `vmu.rs`, `vibration.rs`): four, each with a memory card in the first slot and a vibration pack in the second one. Cards have the files of Flycast, `<product>.A1.bin` with 128 KiB, tried in both directions. A1 is the machine's save file; B1 to D1 come from `Machine::more_save_files`. The core writes all four itself. It tells the host their names and contents (`nostyra_save_file_name`, `CoreSession::own_save_files`), because the names depend on the game and the registry knows only their endings (`CoreSpec::card_file_endings`). Resume points record the CRC of each card (`card_files_crc32` in the sidecar), so Continue warns if any of them is newer. The screen of the card is not shown.
- Option: `nostyra_dreamcast_threads` (`auto`, `1` to `4`, `6`), threads that draw, with the machine's own one.
- Save states (`save_state.rs`): as in §3.9. 29 MB, most of it the memories, so they compress well. A state names its game, region and disc; those of others are refused. It holds all four cards: loading one takes them back to that time, as with PS1. The desktop refuses run-ahead and rewind (`SaveStateQuality::TooLarge`): on a Mac M4 Pro a state takes 4 to 8 ms, one frame of run-ahead brings Dead or Alive 2 from 4 ms per picture to 21, and 64 MiB hold less than two seconds of rewind.
- How the app waits between frames decides about slow ones. Asleep, Android moves the machine's thread to a slower processor: the 99th percentile of Sonic Adventure 2 is 15 ms, and 7.5 ms if the thread stays awake. The app sleeps all the same, as with every other core: no thread is kept awake, and no hints go to Android's scheduler (ADPF).
- Tests:
  - `cargo test --release -p nostyra-dreamcast`, for larger changes with `RUSTFLAGS="-C overflow-checks=on"` too. `tests/random` has 30 programs and pictures of noise whose results have to be the same everywhere; `examples/web/harness.mjs check` runs them in Node.js.
  - `src/jit/tests.rs`: random programs run in the interpreter and translated, and all registers, the time and the memory have to be the same. `play ... interpret` translates nothing, `play ... work` says how much was translated. For x86-64 on a Mac: `ROSETTA_ADVERTISE_AVX=1 cargo test --release -p nostyra-dreamcast --lib --target x86_64-apple-darwin`.
  - `examples/web/relay.mjs <game> <state> <frames> [buttons]`: the native, the Intel and the WebAssembly build go on with each other's state, a frame each, and every state has to be that of a machine that ran alone.
  - `test-assets/roms`: `nostyra-test-dc*` (a disc, a second one, and a program that loads the chips as heavily as games do). Sources are in `src/`.
  - `examples/measure`: `threads=1,4 pace=both wait=sleep,awake state=<file>`; `--features nostyra-dreamcast/profile` counts instructions.
- Checked with six real games (Dead or Alive 2, Soulcalibur, Sonic Adventure 2, Marvel vs. Capcom 2, Shenmue disc 1, Black-Matrix AD), by a program that presses buttons and by looking at its pictures:
  - 42,000 to 46,000 frames each, about 12 minutes of play, and before the last repair of the drive about 28 minutes. No crash, and no game stands still any more. Buttons have to be those the game uses: Sonic only walks with the stick, and the first runs left him in one place without anyone noticing.
  - The relay with 600 frames in each game: every state of ARM, Intel and WebAssembly is equal.
- Speed, average / 99th percentile in ms per frame with picture and sound at full speed, all without translated code. A frame has 16.7 ms.

  | Scene | Mac M4 Pro, 4 threads | 1 thread | WebAssembly in Node.js, 1 thread |
  |---|---|---|---|
  | Dead or Alive 2, fight | 5.1 / 5.5 | 16.0 / 17.3 | 20.0 / 28.6 |
  | Soulcalibur, fight | 3.7 / 3.9 | 11.3 / 12.6 | 14.1 / 23.0 |
  | Sonic Adventure 2, first level | 3.7 / 4.1 | 13.6 / 15.6 | 14.9 / 16.9 |
  | Marvel vs. Capcom 2, fight | 2.6 / 3.1 | 9.6 / 11.5 | 11.2 / 14.3 |
  | Shenmue, Yokosuka | 1.9 / 3.4 | 6.1 / 11.3 | 7.6 / 11.4 |

  - MiPad 6 Pro (Snapdragon 8+ Gen 1), 4 threads, **measured at 9cd0f18 and not again after it**: Dead or Alive 2 10.5 / 11.4, Soulcalibur 7.3 / 9.1, Sonic Adventure 2 7.0 / 7.8, Marvel vs. Capcom 2 5.3 / 6.5, Shenmue 4.4 / 10.3.
  - TECNO LJ6, 4 threads, one short run each: Dead or Alive 2 24.7 / 28.6 at 9cd0f18 and 25.1 / 32.5 at 95a5b54, Sonic Adventure 2 20.1 / 26.6 and 20.2 / 23.7. In the app (half a minute each, 2026-12-26) the averages are 27.7 and 21.8 in the first 15 seconds and 25.2 and 20.4 after them, so the app costs next to nothing. These two do not reach 60 fps there. The pairs of instructions that save the Mac 9 to 16 % of the processor's part save nothing on this phone.
- Translated code on a Mac M4 Pro, 2 threads, ms per frame (2026-12-31): Soulcalibur 3.67 → 2.96, Marvel vs. Capcom 2 3.96 → 3.75, Sonic Adventure 2 2.09 → 1.66. The SH-4's part of Soulcalibur is about a quarter of what it was; drawing was most of the rest. Not measured on Android; not run on Windows and Linux.
- Quicker drawing on a Mac M4 Pro (2027-01-01), ms per frame before → after, over 120 frames, 300 in Node.js, from states of our own, so not the scenes of the table above. Not measured on a phone.

  | Scene | 1 thread | 2 threads | WebAssembly in Node.js |
  |---|---|---|---|
  | Dead or Alive 2, fight | 13.6 → 9.6 | 7.0 → 4.9 | 17.7 → 13.7 |
  | Soulcalibur, fight | 9.5 → 6.7 | 4.9 → 3.3 | 13.3 → 10.1 |
  | Sonic Adventure 2, first level | 13.8 → 8.7 | 7.1 → 4.6 | 14.7 → 11.1 |
  | Marvel vs. Capcom 2, fight | 8.6 → 5.2 | 4.5 → 2.7 | 11.8 → 7.9 |
  | Shenmue, opening | 5.9 → 4.2 | 3.1 → 2.3 | 10.7 → 8.9 |

- Web, in headless Chrome on a Mac M4 Pro with production headers (2026-12-26): twelve images of six games in a folder of the disk are listed in about 25 s; Sonic Adventure 2 (1.2 GB) starts in 0.2 s, and the module's memory stays at 113 MB, that of the browser's process at 430 MB. Its intro and menus have full speed and sound; fights in Dead or Alive 2 take 17 to 19 ms and run at 52 to 56 pictures a second. A save made in the game is there after the page was loaded again; Continue, its warning about newer cards, a damaged card (left alone) and a full storage were tried, too.
- Known differences from the hardware:
  - Timing: fixed prices instead of caches and pipelines; transfers of the sound chip take no time of its ARM7; interlaced television runs at 60.05 and 50.08 Hz instead of 59.94 and 50.00.
  - The errata of the manual say that the chip draws a dot twice if a side lies right beside its middle (number 25). It is drawn once here. The clip bits count in every head of a list as on the chip (number 27), although its text says otherwise.
  - What an opaque polygon in the second buffer leaves in the first one is not known; it is black here.
  - A tile that costs more than its share loses some of its shapes.
- Not there: Windows CE (the MMU), modem and network, NAOMI, larger pictures than the console's, super-sampled textures, the BIOS font, the screen of memory cards, light guns, keyboards and mice.
- **Never tried with a real game**: discs for PAL consoles (five American games switch to 50 Hz on a European console), music from audio tracks (only discs that the tests make), a game that asks for its next disc, bump maps, trilinear filters and the second buffer. Also not tried: vibration in a real controller, Windows, Linux, browsers other than Chrome, a game played through by a person.
- Written from the console's developer manuals, those of its chips, and measurements. Flycast is compared only from the outside; its code is not used.

### 3.20 Own PSP core (`crates/nostyra-psp`)
- Goal: play PSP games on phones and the web, where Nostyra had no core for them, without a recompiler, without OpenGL and without firmware files. On the desktop it is the default (experimental), with PPSSPP beside it, on Android, iOS and the web it is the only core of the system. Rules for own cores and the shared `nostyra-core-kit`: as in §3.9; nothing of the host in a state, as in §3.16. Safe Rust only.
- Files: `.iso`, `.cso`, `.chd`, and `.pbp` for homebrew; `.elf` and `.prx` for programs of our own. Discs are read sector by sector through `disc-image`, on phones in place as in §3.19; an eboot is read into memory as a whole. The program of a disc is `EBOOT.BIN`, or `BOOT.BIN` if the first is encrypted (`~PSP`). If neither can be read, the core says so and does not start: **there are no Sony keys in Nostyra, and there will be none.**
- System (`src/system`): there is no firmware. The functions that games call are written anew: threads and what they wait for, memory, files, the screen, the pad, sound, films, saved games, letters and dialogs. A function is known by the first four bytes of the SHA-1 of its name (`table.rs`); three numbers with another origin are explained there. The text of dialogs is drawn over the picture (`overlay.rs`, with the letters of `letters.rs`), never into video memory; so is the keyboard on the screen (`keyboard.rs`), which has keys for hiragana and katakana, but none for kanji. Dialogs for network, browser and the like say that this is not available.
- One time line (`clock.rs`) in a unit that all clocks of the console are made of. Every instruction has a fixed price. Events are looked at only behind a jump that is taken, at the end of a page and in functions of the system (`code.rs`), so that a compiler could do the same later.
- CPU (`run.rs`, `plain.rs`, `pairs.rs`): instructions are decoded once; pairs that often follow each other run as one. Each kind has a function that goes on to the next one's (`chain.rs`), as in §3.19; not on the web. The FPU, the vector unit and its sines and logarithms (`fpu.rs`, `vfpu.rs`, `maths.rs`) use only what IEEE 754 defines exactly, so the bits are the same on every computer. The real vector unit rounds in ways of its own.
- Pictures (`ge.rs`, `curves.rs`, `renderer.rs`, `geometry.rs`, `paint.rs`): 480x272, not enlarged. What a program draws is cut into passes with one target each. In a pass, threads turn corners into faces first, then draw bands of rows, each in the order of the program. Curved surfaces (`BEZIER`, `SPLINE`) become triangles first (`curves.rs`). The machine goes on meanwhile and waits only for a page of video memory that it touches itself. State, picture and sound are the same with any number of threads. Drawings without fog, dither, logic operations and other rare options, which are nearly all, have loops of their own by texture and blending (`Band::row_for`); they must give the same dots as the loop for everything.
- Sound (`voice.rs`, `reverb.rs`, `speaker.rs`, `system/mixer.rs`, `system/sound.rs`): the mixer with 32 voices, ADPCM and reverb, and the channels. What psx-spx does not say was measured on PPSSPP with programs of our own.
- Music (`atrac3`, `system/music.rs`): ATRAC3, from whole files and from buffers that are filled again and again, with loops. The format is from wiki.multimedia.cx; what is missing there was measured with streams of our own. ATRAC3+ (`atrac3plus`), which films and most songs of some games use, is not publicly described: that folder is a port of FFmpeg's decoder to safe Rust and has its licence, LGPL-2.1-or-later (`LICENSE.LGPL-2.1.txt` there). It is the only part of the core that comes from another program. Both use only what IEEE 754 defines exactly, and random blocks and real songs come out as from FFmpeg, but for the rounding.
- Letters (`letters.rs`, `system/fonts.rs`): the library for fonts (`sceFont`). The fonts of the console are not in Nostyra: all 18 of its list are drawn from Noto Sans, with integers only. The Japanese one of them has the letters of JIS X 0208 and what code page 932 adds, from Noto Sans JP: 7,395 letters in `assets/fonts/NotoSansJP-Letters.ttf`, 1.9 MB, which `scripts/make-japanese-letters.py` makes from the original file. Where both have a sign, the Japanese font takes it from Noto Sans JP, dialogs take it from Noto Sans. **Korean letters are missing** and show as `_`, fonts that a game brings along are replaced too, and letters can have other sizes than on the console.
- Films (`packs.rs`, `h264`, `system/film.rs`, `system/pictures.rs`, `system/heads.rs`): the packs of a PSMF film, and a decoder for the part of H.264 that they use, written from the text of the standard. Everything else in a stream is refused with a word about what it was.
- Memory stick (`stick.rs`, `names.rs`, `system/savedata.rs`): the same folders as PPSSPP's, in the game's save folder. The core writes the files itself.
  - What a program writes is a draft until it closes the file. New files are written under other names first, then a list of them, then they take their places (`*.nostyra.tmp`, `complete.nostyra.tmp`). The next start finishes what was interrupted, or gives it up if somebody else has written a newer save since.
  - Saves are written as they are, and `PARAM.SFO` says so, so PPSSPP loads them. PPSSPP and the console encrypt theirs. Our core can neither load those nor save over them, and says so.
  - Letters outside of ASCII in names are stored as `%XX`. Files of the launcher in the same folder are hidden from programs. What programs write is held in memory, 64 MB at most.
  - In a browser there is no folder: `Machine::kept_files` hands the files to the page (§5.2, *Memory stick*).
  - How the app copies, syncs and moves saves: *One save of a memory stick* in §5.1.
- Option: `nostyra_psp_threads` (`auto`, `1` to `4`, `6`), threads that draw, with the machine's own one. `auto` takes 4 at most. In a browser everything runs on one thread.
- Save states (`save_state.rs`): as in §3.9, about 37 MB, most of it the memories. They do not hold the memory stick: loading one never takes an in-game save back, unlike PS1 and Dreamcast. The date is not in them either: a loaded game goes on with the date of the player's clock. The desktop refuses run-ahead and rewind (`SaveStateQuality::TooLarge`), and there is no online play. Versions work as in §3.9: `sample_tests.rs` keeps the fingerprint of each version, and `test-assets/states/nostyra_psp` a real state of each with every part at work (write a new one with `cargo test --release -p nostyra-psp write_state -- --ignored`).
- Achievements: rcheevos reads the main memory (`Machine::memory_map`); a test compares it with PPSSPP's.
- Tests:
  - `cargo test --release -p nostyra-psp`. `tests/random` has programs and pictures of noise whose results have to be the same everywhere; `examples/web/harness.mjs check` runs them in Node.js.
  - `examples/play` presses buttons and saves pictures, states and sound; `examples/measure` compares numbers of threads.
  - `test-assets/roms`: `nostyra-test-psp*` (a program in all containers, and one that loads the machine as heavily as games do). Sources are in `src/`.
- Speed in ms per frame, average and 99th percentile, with films and sound (commit 2aede90). Since 2026-12-31 a picture takes 27 % less time in Final Fantasy Tactics, 18 % in Lumines and 5 % in Crisis Core, on a Mac M4 Pro; the table is from before that. A frame has 16.7 ms:

  | Scene | Mac M4 Pro, 4 threads | 1 thread | WebAssembly in Node.js, 1 thread | TECNO LJ6, 4 threads |
  |---|---|---|---|---|
  | Our heavy test program, 222 MHz | 2.6 (2.8) | 7.2 (7.7) | 10.8 (11.6) | 14.4 (18.3) |
  | Our heavy test program, 333 MHz | 3.9 (4.2) | 8.7 (9.7) | 13.4 (14.0) | 15.7 (20.0) |
  | Crisis Core, first fight | 0.9 (2.3) | 3.0 (6.7) | 3.7 (7.9) | 7.3 (20.4) |
  | Crisis Core, the slowest of 15 later moments | 1.5 (5.0) | 5.3 (16.2) | 6.9 (21.0) | not measured |
  | Crisis Core, opening film | 0.8 (2.1) | 1.1 (2.7) | 1.5 (3.6) | 7.8 (20.0) |

  The heavy program makes no sound. On the TECNO one frame was drawn per sixtieth of a second, so its processor slows down in easy scenes. Later than 16.7 ms there: 15% of the frames of the heavy program at 222 MHz, 52% at 333 MHz, 7% of the fight and of the film.

- Not there: encrypted programs and saves, network and ad hoc play, UMD Video, larger pictures than the console's.
- **Tried with four real games**, by a program that presses buttons and by looking at their pictures. By hand, only one PSP game was played, only for a few minutes on a Mac, not through. Not tried: Windows, Linux, other games.
  - Crisis Core: menu, films, the first fights, saving and loading.
  - Final Fantasy Tactics: films, two battles, the map, saving and loading.
  - Lumines: a round of the first mode, saving and loading. Its sound is as loud as in PPSSPP, second by second.
  - Patapon: the opening film, and the first mission up to the first soldiers; not its saving.
- Written from documents about the hardware and the system, and from measurements. PPSSPP is compared only from the outside; its code is not used. The exception is ATRAC3+, see above.

### 3.21 Own GameCube core (`crates/nostyra-gamecube`)
- Goal: play GameCube games with our own save states, without OpenGL and without system files. On the desktop it is the default (experimental), with Dolphin beside it, on phones and the web it is the only core of the system. Rules for own cores and the shared `nostyra-core-kit`: as in §3.9, with two differences: it translates the console's code into the computer's, and it draws with the graphics card. iOS allows no translated code, so there `build.rs` does not set `cfg(translates)`, the translator is left out, and the interpreter plays. The core plays Wii games, too, in the same places.
- Files: `.iso`, `.gcm`, `.rvz` (Zstandard), `.ciso`, `.gcz`, `.m3u` through `disc-image`, and `.dol`. The console's program that starts a disc is not in Nostyra: `boot.rs` does what it leaves behind. The two fonts that it offers games are made from Noto Sans and Noto Sans JP (`examples/letters.rs`, `assets/fonts/system-letters*.yay0`).
- CPU: an interpreter (`interp.rs`, `paired.rs`) that says what is right, and a translator (`jit`) that has to agree with it bit for bit. `jit/arm64` is for Apple processors and ARM64 Linux and Android, `jit/x64` for processors with AVX, FMA3, BMI1, BMI2, LZCNT and MOVBE; others keep the interpreter. `jit/wasm` is for browsers, see below. A block of up to 96 instructions becomes one piece of code; blocks jump to each other. Every instruction has a fixed price, and a loop that only waits is skipped. The code memory is the only place with `unsafe` (`jit/memory.rs` and the files beside it). Nothing of the translator is in a state.
- The interpreter keeps blocks it has seen as lists of steps (`decoded.rs`, `decoded/`), each with a function for its kind of instruction, made by the compiler. Where a frequent pair of instructions begins, one function does both (`choose.rs`; not on the web, where programs are translated and the module would grow). A step calls the next one, which the compiler makes a jump of. Loads and stores go to main memory through a table of addresses (`windows.rs`); the locked cache and the gather pipe have ways of their own (`access.rs`), everything else goes to `interp.rs`. Time and place are only worked out when something asks for them (`Console::catch_up`), so whatever reaches the hardware has to call that first. Blocks end and are forgotten in the same moments as translated ones.
- What is no number comes out in the bits of ARM64 on both kinds of processors, so states are the same on both.
- Graphics (`gx.rs`, `record.rs`, `shader.rs`, `gpu*.rs`): the commands of a field become a scene, and a thread of its own draws it with wgpu. Shaders are written per configuration of the console's stages. What a game has used before is in `User/Cache/nostyra-gamecube.pipelines` of its save folder and is made at the next start; neither sync nor backups take that folder. A program's look at the frame buffer is answered from the pictures of one or two fields ago. Pictures that a program writes into memory itself: `screen.rs`.
- Sound (`dsp`, `sound.rs`, `stream.rs`): the sound processor runs the game's own program in an interpreter, with a function for each first byte of an instruction and for each kind of work beside it (`dsp/known.rs`; not on the web). The core's only knowledge of its ROM is what programs need of it (`dsp/rom.rs`). Music that the drive plays from the disc is mixed in.
- Memory card (`card.rs`, `card_files.rs`): slot A, 2 MB, `gamecube-card-a.raw` (`OWN_GAMECUBE_CARD_FILE_NAME`), a card as a whole where Dolphin has a file per save. If there is none yet, the core puts Dolphin's `.gci` files of the game onto the new one. It is `CoreSpec::visible_save_file`: resume points know its CRC.
- Option: `nostyra_gamecube_resolution`, `1x` to `4x`; Graphics "High" in Settings means `2x`. Phones have no menu for it and play at 1x.
- Phones: Android reads the disc in place through its descriptor, iOS from a clone. `gamecube-card-a.raw` and `wii-saves.bin` are written with every flush, kept per account (`mobile_save_pair.rs`) and synced, like the states. Touch controls: `PadLayoutsGameCube.{kt,swift}`, after the console's controller, with a C stick; L and R always go all the way down. For Wii games `PadLayoutsWii.{kt,swift}` have a pad for each way to hold the Remote (`WiiGrip`); the pause menu changes it (`GameSession::grip`, a place in the option's list) and keeps it for each game. A finger on the picture points. The game screen tells the Wii from the GameCube by the system's label.
- Android copies no file of more than 4 GiB (`LARGEST_COPY` in `mobile_staged_game.rs`), so larger discs of the Wii and the PlayStation 2 have to be opened where they are.
- Web:
  - *Translated code* (`jit/wasm`): a page cannot write machine code, so blocks become small WebAssembly modules, many at a time. The page compiles them at once and puts their functions into tables (`apps/launcher/src/player/translated-code.ts`); `bridge.rs` is the only `unsafe` part. Instructions seen to reach the locked cache or the gather pipe get code of their own for that (`sites.rs`). The sound processor's programs are translated too (`dsp/translate`), only here: in a page there is no second thread for the drawing.
  - *Drawing* (`page.rs`): WebGPU through wgpu, on a canvas that the page makes. A page's thread must not wait, so the page calls `web_prepare` before the start and, when a state needs pictures from the graphics card, `web_state_ready`. `web_drew` says whether the canvas has a new picture.
  - *Glue*: wgpu needs JavaScript from wasm-bindgen, which `scripts/web-core-glue.mjs` puts beside the `.wasm`. In Nostyra Online `CoreModule` takes it as `CoreGlue`.
  - *Wii games*: `wii-saves.bin` goes to the page as a kept file and through the journal for memory sticks (`stick_save_key`), as it is too large to be asked for in every field. The catalog names it (`wholeSaveFile`), says that the mouse aims (`pointer`) and lists the options that only this system has (`options`); a live one is a button of the player's bar and is kept in the game's config layer, as `core_options.<key>`.
  - Always 1x. Pipelines are not made ahead, and Dolphin's saves are not copied: the core sees no save folder there. Triggers are buttons.
- **Wii** (`src/wii`, `model.rs`): the same machine with other clocks (729 and 243 MHz), 64 MB more memory, and a second processor. That processor's system, IOS, does not run. Its answers are given at the level of the orders that games send: files and saves (`fs.rs`, `nand.rs`), titles (`es.rs`), the drive (`di.rs`), Bluetooth (`radio`), network services that say there is no network (`kd.rs`). The console's settings are made anew at each start (`settings.rs`).
  - *Discs*: only what is decrypted already, that is `.rvz`, images whose header says so (byte 0x61), and `.dol`. The core has no key of the console and takes none; an encrypted disc is refused with a sentence that says why. The header decides, not the file's name. Updates for the console on a disc are not run.
  - *Controls* (`hands.rs`): up to four Wii Remotes on ordinary controllers. The option `nostyra_gamecube_wii_controls` chooses between Remote and Nunchuk, the Remote alone, the Remote sideways, and GameCube controllers; it counts at once, also while a game runs, and is no part of a state. Buttons lie where the launcher's Controls page names them for Dolphin, too (`gamecube_wii_system_specs.rs`). The right stick, a mouse or a finger points; a mouse does so without a button (`Input::mouse`). The first player's Remote connects at once, those of players 2 to 4 when somebody presses a button or moves a stick, on every platform; a port without a device never does. The state holds who is connected.
  - *Nunchuk*: a game scrambles its data with a key that it sends. The core has no tables for that: it finds them in the game's own memory, where the console's library works them out (`extension.rs`). A program with another library gets data it cannot read; there is a note when nothing is found within a second.
  - *Saves*: `wii-saves.bin` in the game's save folder (`OWN_WII_SAVES_FILE_NAME`, `CoreSpec::other_visible_save_file`) holds the title's own folder of the console's memory, with the limits of the real memory. The core writes it itself and shows the runner the same bytes (`Machine::own_save_file`), so resume points know their CRC. If there is none yet, it starts with what Dolphin has for the title. A file that is damaged stays, and nothing is written over it. States hold the saves too.
  - *Picture*: `nostyra_gamecube_wii_picture`, 16:9 or 4:3; 480p shows whole pictures. Operations on the picture's bits are done with the graphics card's blending, so they are only right where one side is all 0 or all 1; others leave a note.
  - *Tried with three American games* by programs that press buttons, up to playing and saving, pictures compared by eye. By hand, only one Wii game was played, only for a few minutes on a Mac, not through. The same run gives the same state on ARM64, on x86-64 (own test programs, under Rosetta), in the interpreter and in WebAssembly; pictures made by different graphics cards may differ by a few bytes in it.
  - *Speed* on a Mac M4 Pro at 1x, average and 99 % of the fields, best of three (16.7 ms is full speed). The first two columns are the console alone, without the graphics card's work:

    | | translated | interpreter | Chrome, all together |
    |---|---|---|---|
    | Mario Kart Wii, a race | 3.4 / 4.2 ms | 9.0 / 9.8 ms | 11.3 / 12.6 ms |
    | Super Mario Galaxy, on a planet | 4.2 / 5.0 ms | 14.9 / 17.1 ms | **18.9 / 21.8 ms** |
    | New Super Mario Bros. Wii, a level | 2.4 / 6.6 ms | 7.3 / 33.9 ms | 10.0 / 20.8 ms |

    The graphics card takes 2.0 to 2.4 ms beside that, 2.9 to 3.4 ms at 2x. **Super Mario Galaxy in a page needs a computer quicker than this one.** With the draw lists and commands the interpreter needs 10 to 18 ms on this Mac. The interpreter column is from before 2026-12-31. Since then the core without translated code needs 36 to 40 % fewer processor cycles, and with it 13 to 25 % fewer, thanks to the sound processor (Mario Kart Wii, Super Mario Galaxy, F-Zero GX and Wind Waker, on the same Mac, state, picture and sound the same to the bit). Leaving out pictures, as Graphics: Low does for the PlayStation 2, would save little here: the time goes into the main processor. No iPhone was measured. From the numbers in the table Mario Kart Wii and New Super Mario Bros. Wii may reach full speed on a new one, Super Mario Galaxy will not.
  - *In a page*: a Wii game takes 217 to 239 MB while playing and up to 257 MB when a state is made. The first field after a state was loaded takes 150 to 530 ms: about half goes into translating, the rest into pipelines. The list of used pipelines is neither read nor written there.
  - *Not there*: the Classic Controller, other extensions, sound from the Remote's speaker, starting another title, the buttons on the console, the network. *Not tried*: PAL and Japanese games, `.rvz` discs with two layers (own test data only), 50 Hz.
- Save states (`state.rs`, `player.rs`): about 48 MB (Wii: 97 to 107 MB), the memories, which disc is in the drive, and the pictures that only the graphics card has, at the console's resolution. The size changes with the number of pictures (`Machine::STATE_SIZE_CHANGES`). They hold the memory card. The desktop refuses run-ahead and rewind (`SaveStateQuality::TooLarge`), and there is no online play.
- Tests:
  - `cargo test --release -p nostyra-gamecube`: random programs run both ways (`tests/translated.rs`), special values of the FPU with results that have to be the same everywhere. For the x86-64 half on a Mac: `--target x86_64-apple-darwin` with `ROSETTA_ADVERTISE_AVX=1`; without it nothing is compared.
  - Runs that have to be repeated exactly need a fixed clock (`CLOCK=0` for `examples/controls`) and empty saves: games take their random numbers from the time. Wind Waker's state still differs, because its looks at the frame buffer are answered whenever the graphics card is done.
  - Not explained: once, with seven programs running at the same time, F-Zero GX in the interpreter gave another picture hash over 1,500 fields, with the same state and sound. More than 50 further runs were all right, 36 of them with every compared picture checked under load.
  - `examples/lockstep` runs a game both ways at once and stops at the first difference; `examples/states` compares states with and without the translator; `examples/play` presses buttons and saves pictures and sound.
  - WebAssembly: `examples/web/run-tests.mjs` runs the same tests in Node, `examples/web/harness.mjs` a game without drawing, and `examples/web/browser.mjs` a game in a hidden Chrome with the player's own code, with pictures and states. The web core is also in `core-module.test.ts`, up to where it asks for a graphics card.
  - `test-assets/roms/nostyra-test.dol` in the runner's suites, the program that Dolphin's suite runs too.
- Speed on a Mac M4 Pro, core alone, middle of all frames: Animal Crossing 1.2 ms, Fire Emblem 1.7 ms, Wind Waker 2.3 ms at 1x and 9.5 ms at 4x. The worst single frames are at the start, about 100 ms. In Chrome on the same Mac, running and drawing: Wind Waker 9 ms, a race in F-Zero GX 13 ms once the code is translated. When Chrome sees a game's shaders for the first time ever, single frames take up to 4 s.
- Not there: bounding boxes (Paper Mario: The Thousand-Year Door uses them), copies of the frame buffer in main memory, writes of the program into the frame buffer, faults of the memory management, the estimates of `fres` and `frsqrte` as the console rounds them, `.wia`.
- **Tried with seven American games** by a program that presses buttons, and pictures compared by eye with Dolphin's. Nobody has played them by hand. Not tried: Windows, Linux, real Intel and AMD processors (only Rosetta), other browsers than Chrome, PAL and Japanese discs, a game with two discs.
- Written from public descriptions of the hardware and from what games do. Dolphin is compared only from the outside; its code is not used.

### 3.22 Own PlayStation 2 core (`crates/nostyra-ps2`)
- Goal: a core beside PCEE2 that needs no BIOS file and no OpenGL, with our own save states, and that can run where PCEE2 cannot: phones and the web. **On the desktop it is the default, with PCEE2 beside it** (experimental); on phones and the web it is the only core of the system. Rules for own cores and the shared `nostyra-core-kit`: as in §3.9; like the GameCube core (§3.21) it translates the console's code and draws with the graphics card.
- Files: `.iso`, `.cue` / `.bin`, `.cso`, `.zso`, `.chd` through `disc-image`, the first disc of an `.m3u`, and `.elf`.
- Phones: `ps2-card-1.ps2` is written with every flush, kept per account and synced, like the states. The touch controls are those of the PlayStation with both sticks always on. On iOS the interpreter plays (`cfg(translates)`, as in §3.21).
- The console's own system is not in Nostyra and not asked for. `kernel` does what the main processor's system does, and `side/system` what the other processor's system does, both at the level of the calls that programs make, from the public descriptions of homebrew libraries. **Modules that a game brings on its disc run as they are** on that other processor. Of the modules built into the console those for pads (`services/pad.rs`) and memory cards (`services/card`) have an equivalent; the others are said to be loaded and do nothing.
- Main processor (`ee`), its floating-point unit and the two vector units (`vu`): an interpreter that says what is right, and a translator (`jit`) that agrees with it bit for bit.
  - `jit/translate` is the translator for all machines. It writes with an `Asm` that `jit/arm64`, `jit/x64` and `jit/wasm` each have. x86-64 needs AVX2, BMI2 and LZCNT; other processors keep the interpreter, which is slower than the console in heavy 3D scenes. `cfg(translates)` from `build.rs` names the machines.
  - Blocks have up to 96 instructions, every instruction has a fixed price, and loops that only wait are skipped (`ee/idle.rs`, `ee/counting.rs`). A program of a vector unit runs from start to end at once; its translated blocks are kept by address and by what is under way in the pipelines (`vu/plan.rs`).
  - Without translated code, blocks of the main processor are plans, too (`ee/planned.rs`, `ee/steps.rs`): a function for each instruction, and the places where the time has to be right. `interpret_block` is the reference. A plan holds until the program says that it wrote code there (`suspects.rs`), as a translated block does.
  - Vector programs then run by the same plans as translated ones (`vu/planned`): a stretch of a program becomes a list of actions once, each a function made for its kind of instruction, and the list is kept. `Vu::run`, which finds everything out again for each pair, is the reference that both are tested against.
  - `unsafe` is only in `jit/memory.rs` with the files beside it, `jit/calls.rs`, and the bridge to the page (`jit/wasm/bridge.rs`). Nothing of the translator is in a state.
- Arithmetic (`float.rs`): the console knows neither infinity nor denormals and cuts results off. An operand with the highest exponent counts as the largest number, one with the lowest as zero, and every exact result is cut towards zero. ARM and x86 do that once their rounding is set so. The interpreter and WebAssembly, which has no such setting, calculate with twice the precision and cut then; `float/four.rs` does it for four numbers at once. On ARM64, which multiplies and adds in one step, `float/single.rs` gets the same bits in single precision.
- Graphics (`gs`): registers and corners become a scene, and a thread of its own draws it with wgpu. The chip's memory is one buffer; compute shaders do everything to it, at the console's resolution. A pass is drawn by a shader with only what its shapes need (`shader.rs`). Such a shader is made on a thread of its own (`programs.rs`); until it is there, and always in a page, the one that can do everything draws. Both must give the same bits: `held` in `draw.wgsl` keeps the compiler from rounding a calculation differently in each. A program that reads a picture back waits for the graphics card.
- Option `nostyra_ps2_graphics` (`normal`, `low`; the setting "Graphics", live): with `low` pictures are left out while the machine falls behind (`gs/low.rs`).
  - *When*: `run_field` tells how long each field took. A tenth and a half is added, for the app around the core and so that the sound never runs dry. From half a field behind on, the next picture is left out, but never two in a row. A game that keeps up loses none.
  - *What*: the drawing of the picture, and the programs of vector unit 1 that only send shapes. Such a program is known by the content of its memory and its start, and its cycles from the last time count, so the console's time goes on alike. Its results in the unit's memory are missing, so a state made then can differ from one made with `normal`; it loads anywhere.
  - *Where not*: only a game that empties a picture before drawing it, in two buffers that take turns, loses any. A picture that goes on from the one before is drawn whole. Not looked for: a game that takes the last picture as a texture or reads it back would find an older one there while pictures are left out. The three scenes tried did not show it.
- Sound (`side/sound`), the MPEG decoder (`ipu`), the drive, the timers and the serial port with pads and cards (`side`) are done in whole numbers, the same on every machine.
- Controls: two pads with sticks and rumble. Buttons are pressed fully or not at all. Memory card: the first slot, 8 MB, `ps2-card-1.ps2` in the game's save folder (the runner starts it with a copy of PCEE2's, `first_ps2_card`), always 8,650,752 bytes, with the check bytes behind every page as PCEE2 has them. PCEE2 read the cards that both test games had written here.
- Memory cards for games without a card module of their own (`services/card`): the calls of the console's two families of modules, MCMAN with MCSERV and XMCMAN with XMCSERV, on the same card file. A game's own modules write that file through the serial port.
  - *Files*: `volume.rs` has clusters, their table and the check bytes, `entry.rs` and `folder.rs` entries, folders and paths, `open.rs` what a program has open.
  - *Sources*: Ross Ridge's description of the card's file system and ps2sdk's library for cards, as a description of the calls. What they leave open was measured: the same programs of our own ran on the modules in a BIOS dump in PCEE2, on the modules of a game's disc here, and on this service, and the answers and cards were compared.
  - *A card that is pulled out*: a block that changes is first copied to the card's two spare blocks, as the console does it, and new contents are written before anything leads to them. A write that was cut off is finished or forgotten when the card is next used, and the files that were there before stay whole. A test pulls the card out at every block of a write.
  - *Different on purpose*: the end of a file's last cluster is 0, where the console leaves what was in its memory. Entering a file as if it were a folder, or working in a deleted folder, gives an error. Two names that are the same in their first 32 letters are one file. A full card holds two clusters more. A card with a layout that is not known counts as absent, so that no game offers to format it.
- Save states (`state`): about 50.7 MB, 10 to 35 ms to save or load, with a version. The size changes a little (`Machine::STATE_SIZE_CHANGES`). The picture comes from the drawing thread when that is done, so up to a few fields after a load may still show the one from before. They hold the memory card: an older state takes it back to that time. A state goes on in the same way in the interpreter and in translated code, on ARM64, x86-64 and WebAssembly: 400 to 600 fields of both battles below gave the same state and the same sound, byte for byte. Damaged states are refused or go on without a crash.
- Web:
  - *Translated code* (`jit/wasm`): blocks become small WebAssembly modules, many at a time, through the same imports as the GameCube core's.
  - *Drawing* (`page.rs`): `web_prepare`, `web_state_ready` and `web_drew` as in §3.21. A page's thread must not wait. When a game reads a picture back, the machine stands still in the middle of the field, that run of the player gives no picture and only the sound so far, and the next run goes on once the graphics card has answered. The result is that of the other platforms, bit for bit. Final Fantasy X needs 13 such runs, about 0.2 s, for the picture behind its pause.
  - *Limits*: colours of textures that a game takes from something just drawn are those of one moment before (seen in neither game). A game that reads back in every field would run at about half speed; that is concluded from the design, not measured.
  - *Try it*: the first lines of `examples/web/browser.mjs` say how to build the core and run a game in a hidden Chrome, with pictures, states, cards and speed. It uses the player code of Nostyra Online.
- **Speed** on a Mac M4 Pro, running and drawing together, average and 99 % of the fields, best of three (16.7 ms is full speed):

  | | translated | interpreter | Chrome |
  |---|---|---|---|
  | Berwick Saga, a battle | 4.0 / 4.5 ms | 5.5 / 5.9 ms | 5.9 / 6.7 ms |
  | Final Fantasy X, a battle | 6.7 / 12.9 ms | **24.7 / 48.7 ms** | 12.6 / 24.6 ms |
  | the same, the first 10 s after loading a state | 7.0 / 14.4 ms | | 13.8 / 36 ms |

  - Final Fantasy X draws 30 pictures a second: a heavy field and one with next to nothing to do take turns, so two fields together count. In Chrome a pair takes about 26 of 33.3 ms, never more once the code is translated, and the game keeps its full speed and sound. **There is about a fifth to spare: heavy 3D games in a page need a computer not much slower than this one.**
  - In the first 10 seconds in Chrome about 30 pairs took too long: 98.5 to 98.9 % of the speed, and the sound broke off once at most. The worst field, 82 ms, makes 236 modules. Translating little by little would mean interpreting meanwhile, which is slower still.
  - The very first start of a new build had a single field of 216 ms in one game and 241 ms in the other.
  - The interpreter's column is from before the interpreter ran by plans, which took more than half of its time away. **Final Fantasy X without translated code**, for 200 to 300 fields, in a small program with nothing but the core:

    | | Mac before | Mac now | iPhone 11 Pro before | iPhone 11 Pro now |
    |---|---|---|---|---|
    | Tidus in the round cave | 15.4 ms | 6.3 ms | 28.5 ms | 14.6 ms with plans for vector programs only |
    | the camp fire after New Game | 24.9 ms | 10.6 ms | not measured | 20.5 ms, 81 % of full speed |

    The battle above was measured on no phone; it costs about as much as the camp fire.
  - **Berwick Saga's first map without translated code** was held up by the graphics card on an iPhone 11 Pro: 20 ms a field (about 82 % of full speed) before and after the plans, though the processor's work went from 10.9 to 8.0 ms. With shaders for just what a pass needs it takes 14.6 ms (114 %); the graphics card alone went from 22.9 to 13.8 ms, for the camp fire above from 18.3 to 15.8 ms. The camp fire still takes 20.4 ms, as the processor holds it up. Making a shader takes about 0.1 s there. Tried without a gain: 16-bit pixels without atomic operations, sharing the addresses of neighbouring texels, a shortcut for texels that need no smoothing, a memory of fixed size.
  - **Heat counts more than anything on a phone.** Another scene of Final Fantasy X, Tidus alone at a fire, ran at 111 % of full speed on the iPhone 11 Pro while it was cool, and at 70 to 86 % after some minutes of play (thermal state "serious"); with "Low" at 115 % even then.
  - **Graphics "Low"** on the iPhone 11 Pro, 300 fields each, taking turns with "Normal": the camp fire went from 21.5 and 21.8 ms a field (78 and 76 %) to 16.5 and 17.1 ms (101 and 98 %), with 3 of 5 passes left. Berwick Saga's first map keeps up there and lost no picture. On the Mac, made to fall behind in both games, 47 to 50 of 90 pictures were shown, each the same as with "Normal", byte for byte.
  - A page takes 440 to 500 MB, 170 to 174 MB of it the core, and the browser's graphics process 120 to 145 MB.
- Chosen here or concluded from games, because no public document says it:
  - Channels of the scratchpad keep the bus, and the main processor waits when it reaches for a register (concluded from ps2tek and the films of Final Fantasy X).
  - 768 cycles for a macroblock, 4 MB a second for the drive, 74 cycles of the other processor for a byte on the serial port.
  - The step of `IDEC` is a code that has to be looked up, and weights follow the place in the second scanning order, as the MPEG standard has it. PCEE2 does otherwise; neither game uses that order.
  - Texture formats without a name in the manuals count as the known one beside them. That is known for number 9 only, from Final Fantasy X.
- Not clear: music in battles of Berwick Saga runs about 0.6 % slower than in PCEE2, while our timer ticks exactly as the game sets it. In Final Fantasy X the turns of a battle come in another order than in PCEE2; that may be its random numbers, which depend on the time. There was no console to compare with.
- Not there:
  - Of the built-in card modules: reading and writing single pages, and use by other modules or through paths with `mc0:`. **No real game has used the service yet**: both test games bring modules of their own. They load saves that it has written.
  - The second card slot, multitaps, USB devices, network, changing discs, larger drawing than the console's.
  - The sound chip's end marks written by programs, and its capture areas.
- **Tried with two games**, Berwick Saga (Japanese) and Final Fantasy X (American), by programs that press buttons, up to battles, saving and loading; pictures and sound compared with PCEE2 from the outside. By hand, only one PlayStation 2 game was played, only for a few minutes on a Mac, not through. Not tried: Windows (not even compiled), Linux, real Intel and AMD processors (only Rosetta), Safari, Firefox, phones, PAL discs, games on CD, 480p and more.
- Tests:
  - `cargo test --release -p nostyra-ps2`: random programs run both ways, for both processors' units, and arithmetic against exact calculation. x86-64 on a Mac: `--target x86_64-apple-darwin` with `ROSETTA_ADVERTISE_AVX=1`. WebAssembly in Node: `examples/web/run-tests.mjs`.
  - `examples/play` presses buttons and saves pictures and sound, `examples/live` takes orders while it runs, `examples/states` compares states between machines, `examples/bench` measures, `examples/heavy` is a heavy scene of our own.
  - `test-assets/roms/nostyra-test-ps2.elf` and `.iso`, the programs that PCEE2's suite runs too.
  - `nostyra-test-ps2-cards.elf` and `nostyra-test-ps2-cards-old.elf` beside them go through the calls for cards, one for each family. A green picture means that every answer was right; it is green in PCEE2, too. They stop at a card that has a format.
- Written from public descriptions of the hardware (ps2tek, the documents of the processors, ps2sdk as a description of calls) and from what games do. PCEE2 is compared only from the outside; no code of another emulator and nothing of a console's system is used.

## 4. Launcher ↔ Runner IPC (M1)
Contract in `crates/ipc-protocol`; launcher side in `crates/runner-session` (Tauri-free).
- Launcher spawns `nostyra-runner --core --rom --system <id> --content-sha1 <sha1> --data-dir <data> --ipc` (explicit args, no shell,
  no console window on Windows). M1 is stdout-only: newline-delimited JSON, each event written as
  `"\n" + json + "\n"` because cores print unterminated text; the decoder starts at `{"type"`.
- Runner → launcher: `Started{core,rom}` (game loaded / window open), `Stopped{play_seconds}`
  (after final SRAM flush), `Error{message}` (before non-zero exit), `CoreInfo` (`--probe-core`).
  Launcher → runner commands (`Pause`, `SaveState{slot}`…) are typed but not wired (runner stdin is
  null). M3 passes everything as start arguments: `--load-state N` (Detail → Save states → Load) and
  `--shaders-dir <resource_dir>/shaders`. M4 adds `--load-state auto` (resume point).
- Resume (M4, launcher `commands/resume_point.rs`, `resume_commands.rs`): `get_resume_info(gameId)` reads
  `auto.json` → `{ mode, available, createdAt, thumbnailPath, warnings }`; warnings `sram-newer`
  (CRC of the in-game save the core loads, mostly `save.srm`, ≠ sidecar `sram_crc32`, which names the file that belongs to the state, also one shorter or longer than the core's memory that needed no rewrite; no such file gives no warning; the same for `save_file_crc32` and the file `CoreSpec::visible_save_file_on` names (memory card 2 of Nostyra PS1, the card of Nostyra GameCube and Nostyra PS2, the saves of Wii games), and for `card_files_crc32` and the Dreamcast's cards: one changed file is enough), `patch-changed`
  (CRC of the patch chain next to the ROM ≠ `rom_patch_crc32`), `core-version-changed` (skipped when either
  version is unknown), `state-incompatible` (M14: `StateLoadRule::for_game` — registry `strict_state_version` + installed core version, or the sidecar `content_tag` ≠ the game's — through the shared `ipc_protocol::state_incompatibility`; `ResumeInfo.incompatibleReason` "made by another Dolphin version" / "made from another disc or revision"; the dialog hides Continue; strict cores never report `core-version-changed`; `SaveStateSlot.incompatibleReason` disables Load on that slot card). Every Play entry point goes through one path (`usePlayGame`): `never` or
  achievement hardcore → plain launch; no resume point → plain launch, or the dialog where the player can choose the core
  (§5.1, *Core choice*); `always` without warnings → `--load-state auto`; otherwise the Resume
  dialog (Continue / Start fresh; Start fresh never deletes the point). A state from another core falls
  back to the runner's own check ("Could not resume", fresh boot). `list_save_states` returns the
  resume point first (`slot: "auto"`); `delete_save_state` accepts it.
- Controls (M4, `commands/input_catalog_commands.rs`, `input_binding_assign.rs`, `input_config_view.rs`):
  `get_input_catalog` (names, labels, reserved inputs, defaults from `config-layers`; no hand-kept TS
  list), `get_gameplay_config` returns bindings in a separate `input` view (so Detail "Reset all" never
  touches controls), `assign_binding` (steal, one layer write), `reset_controls`.
- Gamepad capture (M4, `gamepad_capture_thread.rs` / `_state.rs` / `_filter.rs`,
  `commands/gamepad_capture_commands.rs`): `capture_gamepad_input` (UI waits 5 s, capped at 10 s) runs on
  a dedicated thread that creates SDL (gamepad subsystem only, background joystick events allowed) for
  one capture and drops it after; one capture at a time, refused while a game runs, and Play cancels and
  waits for a running capture before spawning the runner (no SDL/HIDAPI sharing with the runner).
  Held-at-start inputs are ignored until released, triggers count at ≥ 50 %, Guide is ignored; result
  `{ input, labelStyle }` (Sony labels when the last captured pad is a PlayStation type). Keyboard
  capture runs in the page (`KeyboardEvent.code` → winit name); WebView2 swallows F10 / Alt / Win, so
  those keys are bindable only by editing `global.toml`.
- RetroAchievements (M15, `commands/achievements_commands.rs`, `achievements_game_view.rs`, `achievements_mode.rs`, `achievements_journal_flush.rs`): `ra_login` (password wrapped at once, one `rc_api` login request, stores `{user, token}` only), `ra_logout`, `ra_account`, `achievements_capabilities` (`{hardcoreUi}`), `game_achievements(gameId)` (`unsupported` / `loggedOut` / `notLoaded` / `ready` from the runner's snapshot `<data>/achievements/games/<sha1>.json`; unofficial achievements hidden). `play_game` passes `NOSTYRA_RA_USER` / `NOSTYRA_RA_TOKEN` as **child env** (never argv; `RunnerLaunch` `Debug` redacts the token) only when logged in and `achievements.enabled`. Runner events `AchievementsLoaded{ra_game_id, unlocked, total, hardcore}`, `AchievementUnlocked{id, hardcore}`, `AchievementsLoginExpired` → `SessionUpdate::Achievements` → UI event `achievements-changed {gameId}` (tab refetch) or credentials deleted + `ra-logged-out`. The badge cache folder is added to the asset scope at startup; data-folder moves include `achievements/` and `cache/`.
- Logs and bug reports (v0.1.0): both apps install their subscriber through `ipc_protocol::log_files::init_logging` (stderr + size-capped file in `<data>/logs/`, local timestamps, `NOSTYRA_LOG` > `RUST_LOG` > `info`; the runner skips the file for `--probe-core` / `--print-config`). `commands/log_commands.rs`: `open_logs_folder`, `create_bug_report` (`bug_report_zip`: 2 newest launcher + 5 newest runner logs scrubbed by `log_secret_scrub` + `system-info.txt` from `bug_report_system_info`; zip revealed with `tauri-plugin-opener`). UI: Settings → About → Logs row and a **Create bug report** action on game error toasts.
- Update check (v0.5.0, desktop only; plan `plans/archive/261109-1210-update-checker`): `update_release_rules.rs` (pure; source of truth for `RELEASE_FEED_URL` `https://api.github.com/repos/vivusk/nostyra/releases/latest`, `RELEASES_LATEST_URL`, the page prefix allowlist, `CHECK_INTERVAL_SECS` 86 400, excerpt ≤ 400 chars), `update_release_feed.rs` (GET through `AppState.http` — UA `Nostyra/<ver>`, honours `NOSTYRA_OFFLINE` — with `Accept: application/vnd.github+json`, `X-GitHub-Api-Version: 2022-11-28`, `If-None-Match: <etag>`; 304 = not modified; body cap 1 MiB), `update_check_settings.rs` (settings keys `update_check_enabled` (on unless `"0"`), `update_check_last_at`, `update_check_etag`, `update_check_latest` (JSON `CachedRelease`: version, title, url, publishedAt, excerpt, hasPortableZip; a stale etag without a parseable release is cleared), `update_skipped_version`; `is_due` = ≥ 24 h since the last success or a future stamp), `commands/update_check_commands.rs` (`get_update_status` runs the automatic check inline unless disabled / debug build / not due, else returns the cache; `check_for_updates` = Check now, ignores toggle, throttle and debug, sets `checkFailed`; `set_update_check_enabled`, `skip_update_version` (non-semver → `invalid`) return `UpdateStatus` without network; `open_update_release_page` opens the cached `html_url` only under `https://github.com/vivusk/nostyra/releases/`, else the latest-release page, via `tauri_plugin_opener` from Rust — no webview capability change). "Newer" = semver of `tag_name` minus `v` > current **and** the release has asset `Nostyra-<ver>-windows-x64-portable.zip`; `/releases/latest` already excludes drafts, pre-releases and tag-only versions. 200 / 304 stamp `update_check_last_at`; failures stamp nothing (retry next launch) and are silent on the automatic path. `NOSTYRA_UPDATE_CURRENT_VERSION=<semver>` (leading `v` allowed) overrides the current version in all builds (logged once: `update check uses NOSTYRA_UPDATE_CURRENT_VERSION`; unparseable → `warn` `… is not semver; ignored`, `CARGO_PKG_VERSION` used); status + rules in `update_check_status.rs`, feed types in `update_release_types.rs`; feed requests serialized by a mutex in `commands/update_check_commands.rs`. Launcher log lines (`info`): `update check skipped reason=disabled|debug|not_due`, `update check status=200|304`, `update check failed class=not_found|transient|rate_limited|permanent|too_large|cancelled|io|bad_feed`. UI: capability `updateCheck` (desktop true, web false), `api/tauri-commands-updates.ts`, `hooks/use-update-queries.ts` (one status query per launch, mutations `setQueryData`), `components/update-available-banner.tsx` (in `ShellLayout`; rule `lib/update-banner-rule.ts`; Later = React state for the run), `components/settings/settings-updates-section.tsx`; web stubs `get_update_status` → `null`, the other four `desktopOnly`.
- Play time: on exit of a started session the runner writes `<data>/sessions/pending/<ms>-<pid>.json`;
  the launcher imports it (by `rom_path`, idempotent via `source_key`) after the session and at
  startup, so it survives the launcher closing mid-game.
- Exit codes 0/2/3/4/5/6 (6 = `EXIT_GRAPHICS`, `HostError::HwRenderUnavailable` → `SessionErrorKind::Graphics`, "This system needs OpenGL 3.3 graphics — update the graphics driver."), 7/8/9 = netplay (§3.8); anything else, a Windows exception or a signal = `crashed`. stderr tail
  (20 lines) kept for error details; 15 s without `Started` = launch timeout (UI only).
- Core downloads are validated out of process with `nostyra-runner --probe-core <lib>`.
- Cores (M6): the launcher resolves the core of a game from its system and the user's choice for it (§5.1,
  *Core choice*); no core is required at first run. Play with the core missing fails with `{ kind: "core_missing", coreId }`
  and the UI offers the download (install prompt), as does Settings → Emulator cores; a core that ships with the
  app is never downloaded. `get_core_status` /
  `download_core` take a `coreId`; download events carry it (one download at a time). The runner's size
  limits, saves folder and system config layer come from its `SystemSpec`; an unknown `--system` or an
  unclassifiable ROM exits 4 (ROM rejected).

## 5. Data Model (SQLite, M1+)

| Table | Key columns |
|-------|-------------|
| `platforms` | id (`snes`, `nes`…), name, extensions, dat_file, core_id (the standard core) — a mirror of the system registry (migration 003 adds `nes`, 004 `gb`/`gbc`/`gba` on `mgba`; a test checks every registry system has a row) |
| `cores` | id, platform_id, library_path, version, sha256, installed_at |
| `library_folders` | id, path, added_at (remove = games detached + hidden, history kept) |
| `games` | id, platform_id, folder_id, rom_path, file_size/mtime (rescan cache), crc32, sha1 (empty until a large file has been read whole, §5.1; hashed bytes per the system's header rule: headerless for SNES, **whole file** for NES despite the "headerless" comment in `001_initial_schema.sql`), title, title_search, region, dat_name (NULL = needs review), missing |
| `game_metadata` | game_id, title_override(+_search), developer, publisher, genre, release_year, players, description, source_version, user_edited |
| `artwork` | (game_id, kind `cover`/`hero`), status `cached`/`not-found`/`failed`, local_path (relative to `<data>/artwork`), source, source_name, checked_at |
| `play_sessions` | game_id, started_at, duration_s, exit_code, source_key (idempotent import); view `game_stats` |
| `settings` | key, value |
| `collections`, `collection_games` | user collections (later; M2 favorites = `games.favorite`) |

Platform/core are data, not code → multi-system goal (G5). M1 implements `platforms`, `cores`,
`library_folders`, `games`, `play_sessions`, `settings` (`crates/storage-db`, migration 001); M2
adds `game_metadata`, `artwork`, `games.favorite` (migration 002); the rest arrive with M3.
M3 adds no table: save states live only on disk (`saves/<platform>/<rom> [<ID>]/slotN.*`; the runner writes
them without DB access, the launcher lists the folder, ≤ 10 slots, and deletes the three files,
refused while that game runs), and gameplay settings live in the config layer files (§3.6).
M4 adds no table: the resume point is the `auto.*` file trio in the same folder, and bindings live in the config layers.
Migrations are append-only. FK rules: removing a folder sets
`games.folder_id = NULL` + `missing = 1` (hidden, history kept); deleting a game cascades its
`play_sessions`, `game_metadata` and `artwork`. A moved/renamed ROM is relinked to its missing row by sha1.
Games are deleted only by "Remove from library" (Detail, or "Remove all N missing" on the Library
Missing filter), and only while `missing = 1` with a folder: the launcher first deletes the save folder
(SRAM, states, resume point) and game config layer — found by content id only (a legacy name-only entry
is never deleted), kept when another row has the same content id — and the cached art files, then the row; refused during a scan or while that game runs.

M2 metadata: scans write `game_metadata` from the vendored metadat (CRC32 join) for DAT-matched
games; rows the user edited (`user_edited = 1`) are frozen until "Reset to database values"
(delete + re-apply). A startup self-heal fills missing rows and, when the setting
`metadata_source_version` differs from the vendored commit, rewrites non-edited rows (rows written
from an incomplete index are stamped `<commit>+partial` and re-healed on the next full load).
Artwork rows: transient failures (offline, timeouts) write nothing, so the next job retries;
`not-found`/`failed` retry after 7 days. **`games.id` has no AUTOINCREMENT and artwork files are
named `<game_id>-cover.jpg` / `<game_id>-hero.png`: any future code that deletes games must delete
their artwork files first**, or a reused id would show another game's art.

### 5.1 Systems, classification and relink (M6, M7, M8, M9, M10, M11, M12, M13, M14, M17, M18)
- **Registry** (`crates/system-catalog`, std only): `SystemSpec` (id, labels, extensions, content probe,
  header rule, size limits, standard core, DAT / metadat file, thumbnails repo/folder, pad actions, pad
  labels = the system's own button names per RetroPad action, e.g. Mega Drive `y` → "A") and
  `CoreSpec` (id, library stem, systems, licence, `fixed_options`, firmware, `firmware_rule` (M18: `KnownFiles` =
  the md5 / size list, `Ps2Romdir { subdir, option }` = any 4–8 MiB dump with a ROMDIR `ROMVER`), memory cards,
  `savestates`, `hardcore_required_options`), plus
  `SystemSpec.analog_sticks` (M10: raw sticks; `AnalogSticks` enum since M13, §3.5) and
  `SystemSpec.touch_screen` (M13: pointer rule; M14 adds the aiming variant `WiiRemoteIr`, §3.5). `CoreSpec.savestates: SaveStateQuality` (the libretro
  `.info` field): `Deterministic`, `TooLarge` (exact, but too large: run-ahead and rewind refused, "Core save states
  are too large"), or `Serialized` (serialize advances the emulation to a safe point, e.g.
  Mupen64Plus-Next) → run-ahead **and** rewind refused with the pause-menu reason "Core save states are not
  frame-exact" (same path as the `INCOMPLETE` quirk), the startup state load also retries core rejections
  (Mupen refuses `unserialize` before frame 1), and the host checks the exact state size before
  `retro_unserialize` (`CoreSession::set_exact_state_size`: Mupen never returns on a truncated state; a
  same-size corrupt state still hangs it). Slots, resume and thumbnails are unchanged. Every other crate reads it; no system or core literal elsewhere
  (`scripts/check-system-literals.*`, run in CI).
- **Classification**: one walk per library folder; per file extension → candidate systems → size limits →
  content probe on the first `PROBE_BYTES` = 0x200 bytes (0x110 before M13) (NES: `NES\x1A` at 0; GB/GBC: logo bytes
  `CE ED 66 66` at 0x104, the window's reason; GBA: ARM branch `0xEA` at byte 3) → first passing
  candidate. Folder names are never read; a file failing its probe is a scan failure ("missing iNES
  header", "missing Game Boy header", "missing GBA header"). `.gb` vs `.gbc` is decided by the
  extension (No-Intro naming), not the CGB flag. mGBA also wants `0xB2 = 0x96` in a GBA header; that
  second check is not probed (one magic per probe), so such a rare file is listed and fails at Play.
  `ContentProbe::MagicForExtensions` (M9) checks a magic only for some extensions of a system, at any of
  several offsets: Mega Drive `SEGA` at 0x100 / 0x101 only for `.bin` (shared with disc images) and `.md`
  (shared with Markdown); `.gen` / `.smd` / `.sms` / `.gg` / `.sg` go by extension. A miss on a "quiet"
  extension (`.md`) is `ClassifyError::NotRom` — the scanner ignores it silently like an unknown
  extension (a `README.md` is no game and no scan problem); a `.bin` miss falls through to the disc probe.
  `ContentProbe::MagicAny` (M10) accepts any of several magics at one offset: N64 `80 37 12 40` (z64),
  `37 80 40 12` (v64), `40 12 37 80` (n64) at 0 for `.z64` / `.v64` / `.n64` (the magic, not the extension,
  decides the byte order); a miss = scan failure "missing N64 header".
  `ContentProbe::PerExtension(&[ExtensionCheck])` (M17, `per_extension_probe.rs`): one `ExtCheck` per extension
  group — `Any` (by extension; 7800 `.a78` and Lynx `.lnx` too: GoodTools names headerless dumps with these
  extensions and both cores read either form), `Magic{offset, bytes, missing, quiet}` (Lynx `.o` / `.bll`
  `BS93`@6 **quiet**: a C object `.o` is `NotRom`) or `DatHash` (2600 / 7800 `.bin`). The classifier **skips** a `DatHash` candidate before the size
  check (no Ok, no error), so a `.bin` still runs GENESIS → PSX exactly as before; the DAT gate runs in the
  scanner (below).
  Registry order is classification order: cartridges before discs (`ALL_SYSTEMS = [SNES, NES, GB, GBC,
  GBA, N64, NDS, GENESIS, SMS, GG, SG1000, ATARI2600, ATARI7800, LYNX, PSX, PS2, DREAMCAST, PSP, GC, WII]` (20 since
  M18); discs shared by extension are probed PS1 → PS2 → DC → PSP → GC / Wii: a PS2 CD `.bin/.cue` must fail the
  PS1 licence check first, and the PS2 probe is cheaper than the DC / PSP / GC / Wii ones), so a `.bin` reads the
  cheap magic before the disc probe.
  `DISPLAY_ORDER` (UI only) groups by maker (Nintendo, Sony, Sega, Atari).
- **DAT-gated `.bin` (M17, loose files only)**: a `.bin` that is still a scan failure after classification
  **and after disc grouping** (sheet tracks are hidden first, never pending) and whose extension / size fits a
  `DatHash` system becomes a `DatPendingFile{path, size, mtime_ns, reason, candidates}` in
  `DiscoveredFiles.dat_pending` (pass A, `game_library::dat_pending_resolution::split_dat_pending`, one
  `fs::metadata`; runs even when disc grouping is skipped). Pass B (`resolve_dat_pending`, before the
  failures are stored) reads it capped at the largest candidate `max_bytes` + 1 and calls
  `rom_identity::dat_identified_system` (primary + headerless hashes per candidate, registry order 2600 → 7800,
  first DAT hit wins) → a normal `DiscoveredFile` of that system; a miss keeps the old reason +
  `dat_pending_hint` ("…; also not a known Atari 2600 / Atari 7800 dump (homebrew: use .a26 / .a78)", built from
  display names and first extensions). No rescan cache (pending files are re-read every scan; a stored hit keeps
  its row through the normal unchanged / relink path). ZIP members are never DAT-gated: the ZIP read paths
  (pass B hashing, runner, web `zip_single_rom`) classify without DATs.
- **Two-step scan** (desktop): what `hash_rom_file` would stream (files over `STREAM_HASH_THRESHOLD`, 32 MiB,
  of systems without a header rule: PS1, DC, PSP, DS) is listed first by serial, header and file name
  (`rom_identity::quick_identity`), with `games.sha1 = ''`. An empty sha1 has no content id, so such a game has no
  save folder, config file or cloud unit; `storage_db::list_unhashed_games` keeps the hashes of an unchanged file
  and relinks a moved one (same name, size, mtime within 2 s, serial). `content_hashing` (launcher) reads the
  files after each scan and at startup, smallest first, one at a time, and stops for a session, a scan or a game
  that somebody waits for. `ensure_identified` reads a game at once: `prepare_game` (first step of Play, can be
  cancelled), `GameDataTarget::load_identified` (writes of a game's own files, cloud sync), online play, deletion
  with saves. `complete_unhashed_game` stores the result; if a missing row has the same sha1, its history moves
  to the new row and its files follow. Views use `GameDataTarget::load` and refresh on `game-identified`. The
  web edition and phones hash while they scan.
- **Hashing / identification**: SNES skips a copier header; Mega Drive SMD files (size `n × 16 KiB + 512`,
  no `SEGA` at 0x100; `HeaderRule::MegaDriveSmd`) hash as their de-interleaved raw image
  (`system_catalog::rom_image_for_hash`, the same rule Genesis Plus GX applies on load), so an `.smd`
  matches No-Intro and shares the `.md` dump's content id and save folder; N64 (`HeaderRule::N64ByteOrder`,
  `n64_byte_order.rs`) swaps `.v64` (16-bit) and `.n64` (32-bit) images to big-endian in place before hashing
  (`hash_rom_file` owns the buffer, no 64 MiB copy), so every order matches the DAT's `.z64` row and shares one
  content id; the core still gets the file's own bytes (it detects the order itself); GB/GBC/GBA/SMS/GG/SG-1000 hash
  the whole file; NES hashes the whole file and, on a DAT miss,
  the bytes after the header (+ trainer) against the DAT's `.unh` entries (re-headered dumps).
  `HeaderRule::MagicHeader{offset, magic, len}` (M17; 7800 `ATARI7800`@1 / 128 B, Lynx `LYNX\0`@0 / 64 B) works
  the same way: primary hash = whole file (content id, `hash_skip_len` 0), fallback (`hash_headerless`) = the
  bytes after the header when the magic is present, so headered `.a78` / `.lnx` dumps match No-Intro's
  headerless entries, while an `.a78` and its `.bin` twin keep separate content ids / save folders. Large
  cartridges (M13): with `HeaderRule::None` and a file over `STREAM_HASH_THRESHOLD` (32 MiB) `hash_rom_file`
  streams CRC32 + SHA1 (never the whole file in RAM: 4 hash threads × 512 MiB DS games) and returns an empty
  byte buffer (callers that need bytes use header rules, which never stream); the threshold is injectable
  (`hash_rom_file_with`) for tests. Cartridge serial (M13, DS only, keyed on `ContentProbe::NdsHeader`, no
  system literal): `nds_game_code` reads the 4-character game code at 0x0C (own 16-byte read, independent of
  hashing); it is stored in `games.serial`, and on a DAT hash miss `DatIndex::lookup_serial(code, size)` gives
  the DAT name / region / metadata (title stays the file stem, as for disc serial matches); rematch uses the
  stored serial. Metadat is
  joined via `DatEntry.metadata_crc32` (the headered `.nes` CRC of the game name). DAT + metadat load
  lazily per system (`game_library::SystemCatalogs`); one instance is shared by the jobs that need it (scan, reading hashes, metadata) and freed with the last of them (`shared_catalogs.rs`). Startup loads only the systems that have games without metadata.
- **Two-pass scan** (`scan_library`): pass A walks every folder and flags vanished files missing, pass B
  hashes/upserts per folder — a file moved between folders relinks whatever the folder order (M17: DAT-pending
  `.bin` files join pass A's present set and are resolved at the start of pass B, see above). A missing
  folder root is reported and its rows are left untouched.
- **Single-ROM ZIPs** (opt-in, 2026-11-04, contributed in PR #1 by jnovax): DB setting `scan_zip_archives` (`library_scan_options`; Settings → ROM folders toggle, changing it rescans). `rom_archive` reads a ZIP holding exactly one ROM of a `ZIP_ARCHIVE_SYSTEMS` system (NES, SNES, GBA, Mega Drive, Master System, Game Gear, SG-1000, Atari 2600 / 7800 / Lynx since M17; problem texts list them from the registry, `zip_archive_messages.rs`) (documents, `__MACOSX`, `._*` ignored): discovery decodes only the ROM head (`PROBE_BYTES`) for `classify_with_head`; hashing / play decode the whole member capped at `max_bytes + 1` and must match the declared size (zip-bomb guard). `io::ErrorKind::Unsupported` = not a single-ROM ZIP of a supported system (several ROMs, other system, no ROM, nested ZIP, out of size) → skipped like a non-ROM file; damaged archives, unsafe member names (`..`, `\`, `:`), bad dumps and undecodable compression (the workspace `zip` build has Store / Deflate only; encrypted members too) → scan problems. Identity: the archive path is the file row; content sha1 = hash of the ROM bytes (a ZIP and the same loose ROM share saves). Turning the option off keeps ZIP games (only vanished archives are flagged missing). Runner: `archived_content::PreparedContent` writes the ROM to `<data>/staged-content/<pid>/archive-*/content.<ext>` (never a member-controlled path, `TempDir` removed after the session, stale dirs by `staged_content_cleanup`); core, soft patches (looked up beside the ZIP) and achievement hashing use the extracted file, saves / config / session records the ZIP path.
- **Per-game file names** (`ipc_protocol::game_folder_key`): save folder `saves/<system>/<rom key> [<ID>]/`
  and game config `config/game/<system>/<rom key> [<ID>].toml`, `<ID>` = first 8 hex digits (upper case)
  of the game's content sha1 (`games.sha1`: cartridge per header rule, disc = first data track of the first
  disc, so all discs of an `.m3u` game share one folder; soft patches never change it, so a patched game
  shares the original's saves). Lookup matches the ` [<ID>]` suffix only (case-insensitive, first by name
  if several), so renaming/moving the ROM or renaming the name part keeps the files; the `<rom key>` part is
  only for people. The launcher passes `--content-sha1 <games.sha1>`; the standalone runner hashes the ROM
  itself (`game_library::game_content_sha1`, same bytes as the scan). Resolving never creates an entry.
- **Legacy names** (`<rom key>` without id, before 2026-10-25): resolving renames one to `<rom key> [<ID>]`
  on first use (a failed rename keeps using the legacy path). At every launcher start, before any Play,
  `legacy_game_files_migration` matches legacy entries to games by `rom_key(rom_path)`: one content id →
  rename; several (different ROMs with the same file name shared the old folder) → copied to each, legacy
  kept and logged. Never deletes or overwrites.
- **Rename**: when a relink changes the ROM key (file stem), the launcher renames `<old key> [<ID>]` to
  `<new key> [<ID>]` (save folder and game config) after the scan (session lock held), unless the game is
  running, another row has the same content id, the target exists, or the name is not the app's
  (`<old key> [<ID>]` — a name the user chose is kept); a legacy `<old key>` entry gets its id on the way
  unless another game with that file name may share it. Files are never deleted or overwritten.
- **Adding a system**: (1) a `SystemSpec` in `system_specs.rs` (or a family file) + `ALL_SYSTEMS` + `DISPLAY_ORDER`; (2) its core in
  `core_specs.rs` (or the system id in an existing core's `systems`) + `scripts/fetch-<core>-core.*`;
  (3) its DAT name in `scripts/update-libretro-dat.*`, run it, commit the files; (4) a storage-db
  migration inserting the `platforms` row; (5) a self-written test ROM if the runner suites should cover
  it. Scanner, launcher, runner and UI need no change (UI labels and pad buttons come from `get_systems`).
  M7 example: `gb`, `gbc`, `gba` → one core `mgba` (`CoreSpec.systems` lists all three, one shared
  `core/mgba.toml`), migration `004_handheld_platforms.sql`, test ROMs `nostyra-test.{gb,gbc,gba}`.
  M8 example (first disc system): `psx` in `disc_system_specs.rs` (`Media::Disc`, disc probe), core
  `pcsx-rearmed` with `fixed_options`, `firmware`, `memory_cards`, Redump DAT source folder in the DAT
  script, migration `005_playstation_platform.sql` (+ `games.serial`), test discs `nostyra-test-psx*`.
  M9 example: `genesis`, `sms`, `gg`, `sg1000` in `sega_system_specs.rs` (GB/GBC/GBA moved to
  `handheld_system_specs.rs`) → one core `genesis_plus_gx` (`core/genesis_plus_gx.toml`), extension-scoped
  probe + SMD header rule, `pad_labels`, migration `006_sega_platforms.sql`, test ROMs
  `nostyra-test.{gen,sms,gg,sg}`.
  M10 example (first GPU core): `n64` in `nintendo_64_system_spec.rs` (`MagicAny` probe, `N64ByteOrder`
  hash rule, `analog_sticks`, N64 pad labels incl. C-buttons) → core `mupen64plus-next` with a mandatory
  `fixed_options` list (`core_fixed_options.rs`: unanswered keys fall back to 0 in the core = interpreter, dead
  stick, no pak) and `savestates: Serialized`, migration `007_nintendo_64_platform.sql`, test ROM
  `nostyra-test.z64` (Python-built raw MIPS ROM; libdragon IPL3 r5+ hangs Mupen's dynarec). The hw-render
  path (§3.3) needed no registry field: the core asks for its context at load.
  M11 example (second disc and GPU system): `dreamcast` in `dreamcast_system_spec.rs` (`DiscSignature::Dreamcast`,
  `analog_sticks` + `analog_triggers`, DC pad labels) → core `flycast` in `dreamcast_core_spec.rs`
  (`FLYCAST_OPTIONS`: every `reicast_*` key whose C fallback differs from its declared default, 1280×960,
  threaded rendering off, `All VMUs`), new `CoreSpec` fields `port_devices`, `exact_state_size` (Mupen only;
  replaces "Serialized ⇒ exact"), `bios_switch` (`BiosOptionSwitch`) and `FirmwareFile.{size, subdir}`
  (value types in `core_spec_types.rs`), Redump DAT + developer metadat, migration
  `008_dreamcast_platform.sql`, test program + discs `nostyra-test-dc*` (Python SH-4, ELF + GDI).
  M12 example (third disc and GPU system): `psp` in `psp_system_spec.rs` (`DiscSignature::Psp`, `iso cso chd
  pbp`, 8 GiB, `analog_sticks`, PSP pad labels) → core `ppsspp` in `psp_core_spec.rs` (all 70 `ppsspp_*`
  options: JIT, 960×544, frame duplication, frameskip off, `Cross` confirm, 0.15 deadzone, no texture
  replacement / cheats / network), `CoreSpec` moved to `core_spec_types.rs` with a `CORE_DEFAULTS` const
  (`..CORE_DEFAULTS` in every spec) and new fields `system_assets: Option<CoreAssets { dir, markers,
  archive_path }>`, `process_env`, `requery_state_size`, `max_state_bytes` (default 64 MiB, PPSSPP 128 MiB);
  Redump DAT + 5 metadat (maxusers placeholder), migration `009_psp_platform.sql`, test program + containers
  `nostyra-test-psp*` (Python, no PSPSDK).
  M13 example (first touch-screen system): `nds` in `nds_system_spec.rs` (`nds dsi ids`,
  `ContentProbe::NdsHeader`, 4 KiB .. 512 MiB, `touch_screen: DsBottomScreen`, `AnalogSticks::RightOnly`, NDS pad
  labels) → core `melonds_ds` (id = `core_layer_id("melonDS DS")`) in `nds_core_spec.rs` (44 fixed
  `melonds_*` options: DS mode, direct boot, built-in system files, SD cards off, software renderer threaded,
  layouts top-bottom / left-right, `show_cursor=touching`, `mic_input=blow`, firmware name "melonDS DS",
  every OSD off), `Deterministic`, `exact_state_size`, `max_state_bytes` 128 MiB, `process_env`
  `MELONDSDS_SKIP_ERROR_SCREEN=1`; No-Intro DS (Decrypted) DAT + metadat, migration `010_nds_platform.sql`,
  test ROMs `nostyra-test.nds` / `nostyra-test-save.nds` (Python ARM, `arm_emitter.py` shared with the GBA
  builder, no logo bytes).
  M14 example (fourth GPU core, first core shared by two disc systems): `gc` + `wii` in
  `gamecube_wii_system_specs.rs` (appended after PSP → `ALL_SYSTEMS` 16; `DiscSignature::GameCube` / `Wii`; GC
  `iso gcm ciso gcz rvz wia dol elf m3u` ≤ 2 GiB, Wii `iso ciso gcz rvz wia wbfs dol elf` ≤ 8 GiB; `Both` sticks, GC
  analog triggers, Wii `touch_screen: WiiRemoteIr`) → core `dolphin-emu` (`core_layer_id` keeps the dash) in
  `gamecube_wii_core_spec.rs` (30 of 112 `dolphin_*` options: single core, `Hardware`, EFB 1×, synchronous
  shaders, HLE IPL, no OSD / cheats / rumble / network, Remote + Nunchuk, `ir_mode=2`), `Serialized`,
  `requery_state_size`, 256 MiB cap, `system_assets` (`Dolphin.zip` → `<system>/dolphin-emu/Sys/`, markers
  `Sys/codehandler.bin`, `Sys/GC/font_western.bin`), new flags `hw_render_required`, `strict_state_version`,
  `keep_library_loaded` (§3.3); Redump GC + Wii DATs + metadat, migration `011_gamecube_wii_platforms.sql`, test
  programs `nostyra-test.dol` / `nostyra-test-wii.dol` (Python PowerPC, `ppc_emitter.py`; Wii = the same code +
  one `mtspr HID4` word).
  M17 example (three cartridge systems, three small cores, shared `.bin`): `atari2600` / `atari7800` / `lynx` in
  `atari_system_specs.rs` (after SG-1000 in `ALL_SYSTEMS` → 19; `PerExtension` probes, `.bin` = `DatHash`,
  `MagicHeader` for 7800 / Lynx, no SAVE_RAM, RA 25 / 51 / 13, `web_core` stella2014 / prosystem / handy) → cores
  `stella`, `prosystem`, `handy` in `atari_core_specs.rs` (all `Deterministic`; Handy `fixed_options`
  `handy_refresh_rate=60`, `exact_state_size`, `strict_state_version` (`SINGLE_SESSION` quirk) and the new
  `stage_content`); `ZIP_ARCHIVE_SYSTEMS` 10; No-Intro DATs + metadat at the same pin, migration
  `012_atari_platforms.sql`; test ROMs `nostyra-test.{a26,a78,o,lnx}` + `nostyra-test-7800.bin` (Python, shared
  `mos6502_emitter.py` taken out of the NES builder; `.lnx` boots through the cc65 zlib first-stage loader). No
  BIOS entries: a hand-copied `7800 BIOS (U/E).rom` / `lynxboot.img` in `<system>/` is the core's business.
  Handy writes the cartridge EEPROM itself (`GET_SAVE_DIRECTORY`) as `<save folder>/content.eeprom` on
  `retro_reset` and `retro_deinit` (a crash loses the session's writes); Handy rotates vertical games itself
  (`SET_GEOMETRY` 102×160, the existing resize rule follows; host `SET_ROTATION` still unhandled). The window
  resize threshold was not changed (Stella's geometry events never move the display aspect).
  M18 example (fifth GPU core, first system that needs the user's BIOS): `ps2` in `ps2_system_spec.rs` (after PSX
  in `ALL_SYSTEMS` → 20, between PSX and PSP in `DISPLAY_ORDER`; `DiscSignature::PlayStation2`; `iso bin cue chd cso
  zso m3u`, 16 B .. 9 GiB; DualShock 2 labels, `l3` / `r3`, `AnalogSticks::Both`, RA 21, `web_core: None`) → core
  `pcee2` in `ps2_core_specs.rs` (14 fixed `pcsx2_*` options, `firmware_rule: Ps2Romdir { "pcsx2/bios",
  "pcsx2_bios" }`, `Serialized`, `exact_state_size`, 128 MiB cap, `strict_state_version`, ports `[JOYPAD, JOYPAD,
  NONE, NONE]`, `hardcore_required_options` = cheats / EE cycle rate `0` / cycle skip `0` / widescreen /
  no-interlacing patches off — rcheevos has no PCSX2 row, the registry is the only source); `LARGE_STATE_SYSTEMS` +=
  `ps2`; Redump PS2 DAT + developer metadat (publisher / genre / releaseyear / maxusers are 404 upstream →
  header-only placeholders), migration `013_ps2_platform.sql`; test program + disc `nostyra-test-ps2.{elf,iso}`
  (Python EE MIPS on the Allegrex emitter; the ISO needs root L/M path tables and ≥ 2 MiB padding or the kernel
  never starts the ELF). LRPS2 ("ParaLLEl PS2") was spiked and not shipped (GL 3.3 shader failures, cwd shader
  dumps, off-thread `GET_VARIABLE`, title-screen stall); `scripts/fetch-lrps2-core.*` stays for evaluation.
- **Disc systems (M8, PlayStation on PCSX ReARMed)** — `SystemSpec.media = Media::Disc` switches every
  disc path:
  - *Probe*: `ContentProbe::Disc(DiscSignature)` is data in the std-only registry; the `DiscProbe` trait is
    implemented by `disc_image::DiscImageProbe` (scanner + runner; `NoDiscProbe` elsewhere). The classifier
    reads a file head only for a size-fitting magic candidate and hands disc candidates to the probe.
    PlayStation = ISO9660 system id `PLAYSTATION` **and** "Sony Computer" licence text in sector 4 (PS2 CDs
    have no licence text); `.cue` / `.m3u` first check that every referenced file exists (one readable
    reason, e.g. "track file 'X' not found — fix the FILE line or rename the file"), then probe the first
    data track / first disc; `.pbp` needs SFO `CATEGORY = ME` + `DISC_ID`; `.chd` via the `chd` crate.
  - *Grouping* (`game_library::disc_file_grouping`, once per library root after the walk): a `.cue` / `.gdi` /
    `.m3u` is the game (a `.gdi` rather than a `.cue` of the same tracks); every file a sheet references (tracks; a
    playlist's discs and their tracks, any folder) is
    hidden together with its walk failures (audio tracks fail the probe); a same-stem `.bin` beside a cue
    and, beside a broken cue, bins whose stem starts with the cue's or a missing `FILE`'s stem are hidden
    too — these stem rules only hide files classified as a disc system, never a cartridge (a Mega Drive
    `Sonic.bin` beside an unrelated `Sonic.cue` stays a game). Fingerprint = sum of sizes, newest mtime.
  - *Identity*: streaming CRC32 + SHA1 (1 MiB chunks) of the first data track file (what Redump hashes;
    `.chd` / `.pbp` hash the container, so they match by serial only) + boot serial from `SYSTEM.CNF`
    (`SLUS-01234`; PBP: SFO). DAT match: hash → DAT title; else serial (`DatIndex::lookup_serial`, size
    tie-break) → DAT name / region / art / metadata but the file's own title. PS1 metadat is one
    serial-keyed file (`MetadataIndex::lookup_serial`); `games.serial` (migration 005) feeds rematch and the
    metadata self-heal / reset.
  - *Runner*: no soft patching; `validate_rom` re-runs the disc probe (track deleted since the scan → exit
    4 with the same reason); fixed core options from `CoreSpec.fixed_options` (+ hidden `--core-option`)
    answered via `GET_VARIABLE`; disk control (EXT / legacy) → `CoreSession::discs()` and a pause-menu
    **Disc** item for multi-disc games (eject → index → close; states keep the index); core messages
    (`SET_MESSAGE(_EXT)`) → log + OSD (same text once per 5 s); one BIOS log line per start
    (`firmware_status`: region file → any valid BIOS → HLE).
  - *Memory cards*: `CoreSpec.memory_cards` — PCSX card 1 = `SAVE_RAM` (`save.srm`, 128 KiB), card 2 = the
    core's own `pcsx-card2.mcd` in the game's save folder; the launcher imports `.mcr` / `.mcd` / `.srm` /
    `.gme` / `.vgs` cards into a slot (backup `<file>.before-import-<date>`).
  - *Quirks*: PCSX ReARMed bumps a counter inside the state on every serialize (rewind checks tolerate
    `state_jitter_bytes`); the core sets up no memory card unless `memcard1/2` are answered (fixed options).
- **Dreamcast discs (M11, Flycast)** — the second disc system reuses every M8 path and adds:
  - *Formats* (`disc-image`): `.gdi` (`gdi_sheet.rs`, strict: count line + `n lba ctrl size "file" offset`,
    quoted names, 2048 / 2352 sectors), Redump `.cue` with `REM SINGLE-/HIGH-DENSITY AREA` (`TrackArea`), CHD
    with `CHGD` / `CHGT` GD-ROM track metadata (`chd_gd_tracks.rs`: tracks padded to 4 frames, any track
    readable), DiscJuggler `.cdi` v2 / v3 / v3.5 (`cdi_image.rs` + `cdi_track_table.rs`, Flycast's `cdipsr`
    layout; other versions "unsupported DiscJuggler version"). `.gdi` is a sheet (`is_sheet_ext`).
  - *IP.BIN* (`dreamcast_disc_id.rs`, `dreamcast_ip_track.rs`): sector 0 of the boot data track (GD-ROM: first
    data track at LBA ≥ 45000; cue: first high-density data track; CHD: GD track 3 / MIL-CD data session; CDI:
    last session's first data track): hardware id `SEGA SEGAKATANA`, product, version, disc, area, title.
    `DiscImageProbe` checks it per signature; a `.cue` / `.chd` / `.m3u` is tried as PlayStation first (fails
    fast on a GD-ROM), and neither system claims the other's discs.
  - *Identity* (`identity_source(path, signature)`, one rule for scan and runner content id): Dreamcast `.gdi` /
    `.cue` hash the **largest data track** (the one rom the Redump DAT lists), `.chd` / `.cdi` the whole file,
    `.m3u` its first disc; serial = IP.BIN product (display form `MK-51064`). Serial matching
    (`disc_serial_rule.rs` + `game_library::serial_match_keys`): exact text first (PS1 unchanged), then the
    signature's keys (DC: alphanumerics, leading `MK` dropped, one-digit disc suffix dropped, comma lists split)
    on both the DAT / metadat side and the disc side.
  - *Grouping*: a `.gdi` hides its track files; an `.m3u` may list `.cue` / `.gdi` / `.chd` / `.cdi` discs.
  - *Runner*: port devices after load (§3.5), `exact_state_size: false` (Flycast's 37 748 736-byte states are
    constant but an upper bound), BIOS switch (`bios_option_switch.rs`: `<system>/dc/dc_boot.bin` with the
    registry's size + md5 → `reicast_hle_bios=disabled`, else `enabled` + log; Flycast boots any file with that
    name and dies on a bad one), a rejected slot / resume state re-applies a snapshot taken just before (Flycast
    stays stopped after a failed `retro_unserialize`), VMUs `<product>.A1.bin` in the game's save folder
    (`GET_SAVE_DIRECTORY`), flash `dc_nvmem.bin` in `<system>/dc/`. Flycast's `retro_reset` reloads the
    playlist's first disc. Settings → BIOS lists Flycast with one "All regions" row; a file counts only with a
    known md5 (same rule as the runner) and import stores it as `dc/dc_boot.bin`.
- **PSP UMDs and eboots (M12, PPSSPP)** — the third disc system reuses the M8 / M11 paths and adds:
  - *Formats* (`disc-image`): ISO9660 lookup by path through nested, multi-sector directories
    (`iso9660_root.rs`), CISO v1 `.cso` (`cso_image.rs`: deflate / plain blocks, index read per entry, flate2;
    ZSO / CSO v2 refused with a reason), DVD CHD from `chdman createdvd` (`chd_dvd_reader.rs`: 2048-byte units,
    no CD / GD track metadata; `chd_file.rs` checks the header and metadata of every CHD before the `chd` crate,
    which would take gigabytes for a damaged one), `PARAM.SFO` (`param_sfo.rs`, shared with eboots) and PBP kind
    (`pbp_sfo.rs`: PS1 classic or PSP eboot).
  - *Disc id* (`psp_disc_id.rs`): ISO9660 system id `PSP GAME` or a `PSP_GAME` directory; serial from
    `UMD_DATA.BIN` or `PARAM.SFO` `DISC_ID`; title from `PARAM.SFO`; UMD Video / Audio refused with a reason.
    A `.iso` / `.chd` / `.pbp` is probed PS1 → DC → PSP; no system claims another's images. No `.m3u`.
  - *Identity*: content id = the whole file (`.iso` matches the Redump DAT by SHA1; `.cso` / `.chd` / eboots by
    serial). PSP serial keys on both sides: `ULUS10041` ↔ `ULUS-10041`, DAT `ULES-01513/E` found by
    `ULES-01513`. An eboot without a hash match is titled from `PARAM.SFO` `TITLE` (else its folder name). The
    clrmamepro parser also reads rom-level `serial` (PSP releaseyear metadat).
  - *System files*: `CoreSpec.system_assets` — core-manager downloads the core and `assets/system/PPSSPP.zip`
    as one install (one progress bar, all or nothing, zip-slip safe, 64 MiB cap) into `<cores>/PPSSPP/`
    (`core_assets_installer.rs`; `scripts/fetch-ppsspp-core.*` does the same for the repo's `cores/`). Before
    load the runner (`core_system_assets.rs`) installs them into `<system>/PPSSPP/` when a marker is missing or
    the first marker (`compat.ini`) differs by content from the core's copy (staged replace,
    `config_layers::staged_dir_replace`); none anywhere → exit 3 "PPSSPP system files are missing (<path>).
    Re-download the core in Settings → Cores.".
  - *Runner*: `CoreSpec.process_env` set before the core loads (`CI=1`: PPSSPP release asserts would open a
    modal dialog; `.cargo/config.toml` sets it for tests); `validate_rom` → exit 4 for a non-PSP image forced
    with `--system psp`. Memory stick = the game's save folder (`GET_SAVE_DIRECTORY`): `PSP/SAVEDATA/…`,
    `PSP/GAME/<DISC_ID>/` (updates / DLC), `PSP/NAND/flash0/font/`; no `save.srm`; every eboot's folder is
    `EBOOT [<id>]`. Our own core uses the same folder.
  - *One save of a memory stick* (`ipc_protocol::memory_stick_save`): all files of `PSP/SAVEDATA/<dir>`, or of
    `PSP/GAME/NOSTYRA`, where homebrew keeps its own. Files of two versions make a save that no game reads, so
    everything that moves saves moves one as a whole:
    - *Backup before a core switch* (`memory_stick_backup.rs`): the rule of §5.1, once per save and core. The copies lie
      flat in the game's save folder: `PSP%2FSAVEDATA%2F<dir>%2F<file>.before-import-<core id>`. `%2F` stands for `/` and `%25` for
      a `%` that would be misread. PPSSPP's files are copied before our core plays, and ours before PPSSPP does. The web
      makes the same copies (`memory-stick-backup.ts`); phones have one PSP core and need none.
    - *Cloud sync* (`whole_stick_saves.rs`), for both cores: a save that changed on both sides, or has a conflict in any
      file, is one conflict over all files that differ. If one file cannot be replaced, the others are put back. A save
      whose name differs only in its letters' case is left alone. While our core has a write to finish, sync says
      "A save was interrupted. Start the game once, then sync.". The desktop syncs the whole stick, phones only
      the saves.
    - *First account on a phone* (`memory_stick_adoption.rs`): the saves made without one are copied into the
      account's stick, each as a whole. An interrupted write refuses it until the game was started once.
  - *States*: `Serialized` (run-ahead / rewind refused). `requery_state_size`: the host asks
    `retro_serialize_size` on every save (128 MiB before the asynchronous boot, 40–72 MiB after), capped by
    `max_state_bytes` (128 MiB). Startup resume waits for the boot (`startup_boot_gate.rs`: state size change,
    at most 10 s) and makes one attempt (a bad state = "Could not resume", never "Resumed"); a slot load before
    the boot shows "Core not ready" (`pre_boot_load_guard.rs`).
- **Nintendo DS cartridges (M13, melonDS DS)**:
  - *Probe* (`nds_header_probe.rs`): header CRC-16/MODBUS over 0x000–0x15D == u16 @0x15E, ARM9 entry in
    0x02000000–0x023BFE00, ARM9 / ARM7 ROM offsets ≥ 0x200, unit code @0x12 ∈ {0, 2}; unit 3 → scan problem
    "DSi-only game — not supported" (`NDS_DSI_ONLY`); other misses "missing DS header", "DS header checksum
    mismatch", "invalid DS header". No logo bytes are compared.
  - *Encrypted pre-check* (runner `runner_exit_codes/nds_rom_check.rs`, from `validate_rom` for `NdsHeader`
    systems): mirrors melonDS DS `console.cpp` + melonDS `IsHomebrew` — not homebrew (ARM9 offset ≥ 0x4000, no
    upper bound, game code ≠ `####`) and the secure area not decrypted (first ARM9 word ≠ `0xE7FFDEFF`, or the
    word at +0x10 equal to it) → `RomValidationError::Unplayable` → exit 4 "This DS dump
    is encrypted; Nostyra plays decrypted dumps (No-Intro Decrypted)"; unit code 3 → the DSi-only reason. The
    scan still lists encrypted dumps (they are DS games).
  - *Process env*: `CoreSpec.process_env` goes through `libretro_host::set_process_env`
    (`process_environment.rs`): `std::env::set_var` plus, on Windows, msvcrt's `_putenv_s` via
    `Library::open_already_loaded("msvcrt.dll")` — the MinGW-built core reads msvcrt's own environment copy,
    which `set_var` (UCRT / Win32) does not update. `MELONDSDS_SKIP_ERROR_SCREEN=1` makes a core config error
    fail `retro_load_game` instead of showing the core's error screen.
  - *Load error text (all systems)*: `HostError::LoadGameRejected(Option<String>)` carries the core's reason —
    its last on-screen message of the load (`SET_MESSAGE` / `_EXT`), else the last error-level log line
    (`environment_core_messages.rs`; melonDS DS's "Skipping error screen…" notice is never kept as a reason).
    Display appends `: <reason>`; the exit code stays 4. The launcher's exit-4 headline is system-neutral
    ("This game file could not be loaded…"; `runner_exit_classification.rs`).
  - *Saves / states*: `SAVE_RAM` → `save.srm` (8 KiB EEPROM … NAND; 0 for homebrew → no file), pointer + size
    re-queried at every flush (the core may re-allocate after a state load); loading a state also rewrites the
    in-game save (core design). States ~18–20 MiB, exact size, stable across reset; size 0 (DSi / error) →
    `SerializeUnsupported` before calling the core and the status "Save states are not available for this
    game" (`state_failure_status.rs`, also for `--load-state N`). Run-ahead / rewind allowed (picture-exact with
    the threaded renderer), but one run-ahead tick costs ~18 ms (unserialize ~11 ms). The core writes
    `<system>/melonDS DS/wfcsettings.bin` (every unload / reset) and an empty `melonDS DS/` in the save folder.
- **GameCube / Wii discs (M14, Dolphin)**:
  - *Header readers* (`disc-image` `nintendo_disc_containers.rs`, `nintendo_disc_header.rs`; generic over
    `Read + Seek`, ≤ 64 KiB read, proven with a counting wrapper): the first 0x80 header bytes of plain ISO / GCM
    (@0), CISO (`CISO` magic + `.ciso` ext, data @0x8000; PSP `.cso` keeps its reader by extension), WIA / RVZ
    (raw header copy @0x58), WBFS (@`1 << hd_sector_shift`), GCZ (block 0 inflated with `flate2`, or stored).
    The magic decides the system, never the extension: GC `C2339F3D` @0x1C, Wii `5D1C9EA3` @0x18. `.dol` /
    `.elf` (`dol_elf_executable.rs`): DOL section table / ELF32 big-endian PowerPC sanity, then a scan of the
    text sections (≤ 32 MiB) for `mtspr HID4` (Wii-only) or a section in MEM2 → Wii, else GC.
  - *Probe / classifier*: GC / Wii are the last disc candidates (PSX / PSP probes fail after one ISO9660 read).
    Reject texts depend on the extension (`.iso` "not a PlayStation, PlayStation 2, PSP, GameCube or Wii disc";
    `.wbfs` "not a Wii disc"; other GC/Wii-only extensions "not a GameCube or Wii disc"; `.m3u` "not a PlayStation,
    PlayStation 2, Dreamcast or GameCube playlist"; `.bin` (M18) "not a PlayStation or PlayStation 2 disc"). `ClassifyError::outranks` (`classify_error.rs`): a later generic "not a … disc /
    playlist" reject never replaces an earlier specific reason (PSP "UMD Video", "not a valid GDI sheet" …). A
    valid ELF that is not ELF32 BE PowerPC is no GC/Wii candidate → quiet `NotRom` ("not a PowerPC executable",
    `foreign_executable_probe.rs`, head-byte pre-check); a malformed PowerPC ELF / DOL stays a problem row.
  - *Identity* (`game-library` `gamecube_wii_identity.rs`, first branch of `read_disc_identity`): **no
    whole-file hash**. Serial = 6-char game ID (`GALE01`); DAT lookup key = the 4-char code on both sides
    (`disc_serial_rule`: Redump `DL-DOL-GALE-USA` / `RVL-RJ2E-USA` → `GALE` / `RJ2E`); content id (`games.sha1`,
    save-folder key) = SHA1 of `"<sys>:<ID6>"` (no disc byte 0x06, no revision byte 0x07: discs, revisions,
    ISO ↔ RVZ and the `.m3u` share one save folder). Only the header + `fs::metadata` are read; the runner's
    `game_content_sha1` takes the same path. `.dol` / `.elf` = streaming file hash, no serial. Known limits:
    a standalone disc-2 / Rev 1 row shows the first DAT entry's name (same code, same full size); relink picks
    the lowest-id `missing` row with the same sha1, so moving several discs / revisions can swap rows.
  - *Saves*: no SAVE_RAM, no `memory_cards`; the core writes its own `User/` tree into the per-game save folder
    (`GET_SAVE_DIRECTORY`): `User/GC/<region>/Card A/` (GCI folder), `User/Wii/` (NAND), `User/Cache/Shaders/`.
    `dolphin_cheats_import=disabled` (else `<data>/cheats/` litter). Stale-staging cleanup never touches
    `User/**`.
  - *Contents of `.state` files (2026-12-28)*: `ipc_protocol::packed_state`, used by the runner, the phones and
    the web player for our own cores: 8 bytes `NSTATEZ\x01`, the length of the core's bytes as u64 LE, then one LZ4
    block (`lz4_flex`). A state that does not shrink, and every file of an older version, is the plain bytes.
    Length, CRC and the core's cap in the sidecar and the registry are those of the core's bytes, so an older version
    refuses a packed file as damaged. LZ4 packs real states of the later consoles to between a twentieth and two
    fifths of their size; a PlayStation 2 state takes about 30 ms on the M4 Pro, where deflate takes 145 ms for almost the
    same size. EmulatorJS's `web-*` states and the beta container of the phones stay as they were.
  - *States + guard (all cores)*: `StateSidecar` gained optional `state_len`, `state_crc32` and `content_tag`
    (serde defaults; old sidecars load unchecked). Every save stamps them; every load runs
    `state_file_guard.rs`: core name → version (lenient: warn; `CoreSpec.strict_state_version`: refuse "made
    by another Dolphin version") → content tag (`game_library::state_content_tag`: GC/Wii disc `ID6:disc:rev`,
    `.m3u` `m3u:ID6`, PS2 (M18, `ps2_state_content_tag.rs`) `<BOOT2 exe>:<CRC32 of its first 64 KiB>` /
    `m3u:<first disc tag>`, else `None`; mismatch "made from another disc or revision", untagged sides pass) → cap
    (`max_state_bytes`) → length → read → CRC → core (Dolphin accepts or truncates any blob silently). Sidecar is
    written first: a crash between the two writes reads as "state file is damaged", never reaches the core.
    `SaveStateSlots::for_game` takes the strict flag from the registry and the tag from `RunnerDataPaths`. The
    launcher applies the same rule (`state-incompatible`, §4). States ~91–116 MiB (`requery_state_size`;
    size 0 before frame 1 → existing startup hold).
- **PlayStation 2 discs (M18, PCEE2)** — the sixth disc system reuses the M8 / M11 / M14 paths and adds:
  - *Probe* (`disc-image` `ps2_disc_probe.rs`, `playstation_disc_id.rs`): ISO9660 system id `PLAYSTATION` **and** a
    root `SYSTEM.CNF` with a `BOOT2 = cdrom0:\…` line (`boot2_exe` / `boot2_serial`; PS1 discs have `BOOT` + the
    licence text and are claimed first; `boot_serial` still ignores `BOOT2`). `disc_video_mode` reads `VMODE`
    (`Ps2VideoMode { Ntsc, Pal }`, owned by `system-catalog`). Works through every reader: 2048 ISO, raw 2352
    `.bin`, DVD / CD CHD, CISO `.cso` and LZ4 `.zso` (`cso_image.rs` decodes `ZISO` blocks with `lz4_flex`, dropping
    alignment padding by retry; `ZSO_EXT` / `is_cso_ext` dispatch in `disc_sector_reader` and `disc_track_access`;
    `check_psp` still refuses LZ4 data). CSO / ZSO / I/O errors are reported verbatim; `.bin` misses read
    `NOT_ANY_BIN`, others "not a PlayStation 2 disc".
  - *Identity* (`rom-identity` `ps2_disc_identity.rs`): **no file hash** — content id = `sha1("ps2:<SERIAL>")`
    (`SLPS-25497`, normalised from `SLPS_254.97`), size = the Redump-listed file for the DAT tie-break; Redump
    match by the 10-char serial key on both sides (`disc_serial_rule.rs`: first 9 alphanumerics, so variant blocks
    `SLPM-65002-0` / `SLES---54150` / `SCES-53326/ANZ` collapse), title + metadata from the developer metadat. A
    `BOOT2` that names no serial-shaped executable (homebrew / demos) gives
    `sha1("ps2:vol:<VOLUME ID>/<BOOT2 path>")` (header-only, no DAT match). Scan and runner read ≤ 64 KiB per disc
    (counting-reader test; the user's 4.3 GB disc reads 22 528 B), proven on a virtual > 4 GiB `.iso` served by the
    test-only `VirtualDisc: ContentFileSource` under `content_file_source::with_source` (no file on disk).
    Consequence: all dumps of one serial share saves / states and the first DAT block's name; no Redump hash
    verification.
  - *BIOS* (`system-catalog` `ps2_bios_romdir.rs`, `firmware_scan_rule.rs`, `ps2_bios_pick.rs`): the first system
    with **no HLE fallback**. `parse_ps2_bios(bytes)` walks the 16-byte ROMDIR records from `RESET` to `ROMVER`
    (14 ASCII bytes → `Ps2BiosVersion { major, minor, region, console, date }`, `Ord` newest-first; label
    "v1.60 · USA · 2002-02-07", region J / A / E → JP / US / EU else `ANY_REGION`, v1.00 "discouraged" warning);
    valid iff ROMVER found and 4 MiB ≤ size ≤ 8 MiB, **no md5 table** (`.ROM1` / `.DIFF` have no ROMVER → invalid).
    `scan_firmware` dispatches on `CoreSpec.firmware_rule`: `KnownFiles` = the unchanged PS1 / DC flow,
    `Ps2Romdir` = every regular 4–8 MiB file under `<system>/pcsx2/bios/` that parses (`BiosFileStatus` +=
    `label`, `ps2_version`). One picker for both consumers — `ps2_bios_pick::choose(report, disc_region)`: valid
    files of the disc region (PAL → EU; NTSC: serial prefix SLUS / SCUS → US, SLPS / SLPM / SCPS / SCAJ / SLKA → JP,
    SLES / SCES → EU), else any valid, highest version, then name order — feeds the Settings region rows
    (`bios_region_views.rs`) and the runner (`bios_option_switch/ps2_bios_option.rs`: one scan per launch memoised
    per folder, `.m3u` → first disc, answers `pcsx2_bios=<file>` + one log line "PlayStation 2 BIOS: <file>
    (<label>)"). Import (launcher `ps2_bios_import.rs` + `bios_sidecar_import.rs`): any extension (`.BIN`, `.ROM0`;
    picker filter `bin / rom0`), 8 MiB cap, stored as `<stem lower>.bin`, sidecars `<stem>.{ROM1,ROM2,EROM,NVM,MEC}`
    copied as `<stored stem>.<ext lower>` (`.part` + rename, existing targets kept, never `.DIFF` / `.INF`);
    refusal "`<name>` is not a PlayStation 2 BIOS (no ROMDIR/ROMVER entry; .ROM1 / .DIFF / .NVM are not the
    BIOS)." Settings shows the labels, the v1.00 warning and "No BIOS: PlayStation 2 cannot start without your own
    console's BIOS dump." instead of the HLE text. **Zero valid BIOS → the runner refuses before loading the core**
    (`runner_session_config::prepare_core(system, core, system_dir, rom)` after `ensure_core_assets`;
    `runner_exit_codes/ps2_bios_check.rs` → `RomValidationError::Unplayable` "PlayStation 2 needs your BIOS dump —
    Settings → BIOS" → exit 4; the launcher toast shows the generic exit-4 headline + this detail). **The launcher
    checks first**: `play_game` → `commands/bios_required_check::require_bios` (core without HLE fallback + no valid
    file in `scan_firmware`) → typed `CommandError::bios_missing` (`kind: "bios_missing"`, `coreId`) →
    `BiosRequiredDialog` (mounted by `AppShell` inside `NavigationProvider` and `ResumeFlowProvider`; it
    uses both): "Choose BIOS file…" runs the
    Settings import (`useAddBiosFile`) and plays the game when a file was added, "Settings" opens Settings → Gameplay with BIOS first (`{ page: "settings", category: "gameplay", section: "bios" }`);
    the runner's exit-4 refusal stays as the last line of defence (folder emptied between the check and the launch).
    PCEE2 itself
    would load with no BIOS and show a silent black screen (spike). The core writes `<stem>.nvm` (1 KiB) / `.mec`
    (4 B) beside the dump, so the folder must stay writable; `disc_bios_log` stays a no-op (no firmware list).
  - *Runner / states*: `need_fullpath` (native paths only — PCEE2's VM init fails silently on a forward-slash
    Windows path; the test `repo()` helper builds native separators). `Serialized` → run-ahead / rewind refused;
    `serialize_size` is a constant 96 MiB from before frame 1 (no `requery_state_size`, no boot hold: a real state
    `unserialize`s before frame 1 and runs), serialize ≈ 0.1–0.25 s, `exact_state_size`, 128 MiB cap,
    `strict_state_version` (states are core-specific), host length + CRC guard (the core accepts half-length and
    middle-flipped blobs), PS2 content tag (above; the core loads a state from another disc silently). Resume point
    every 3 min (`LARGE_STATE_SYSTEMS`). `keep_library_loaded` (§3.3, as Dolphin): after `retro_unload_game` +
    `retro_deinit` the core still has a thread / window callback inside its DLL — `FreeLibrary` made the runner
    hang ~8 s and die with `0xC000041D` in `pcee2_libretro.dll_unloaded` (first manual Quit, 2026-11-09) — so the
    library stays mapped and `main` ends the session with `process_hard_exit::exit_now` after saves + reporting. Pads: DualShock 2 on ports 1–2 (`SET_INPUT_DESCRIPTORS` ids: Cross = B,
    Square = Y, Circle = A, Triangle = X, L1 / R1 / L2 / R2 / L3 / R3, both sticks analog idx 0 / 1); pressure
    (analog idx 2) not exposed, `GET_RUMBLE_INTERFACE` refused (`CoreSpec.rumble` is off), `pcsx2_multitap` /
    `pcsx2_lightgun` / `pcsx2_usb_mouse` disabled. LT / RT hold hotkeys yield to `l2` / `r2`
    (`input_conflicts_ps2_tests.rs`).
  - *Files*: no SAVE_RAM, `memory_cards: &[]`; shared cards `<system>/pcsx2/memcards/Mcd001.ps2` / `Mcd002.ps2`
    (8 650 752 B each, created by the core on the first VM start; `pcsx2_memcard_slot1_file` would accept any name,
    kept shared on purpose); the core also creates `<system>/pcsx2/{cache, inis, …}`; nothing in the save folder
    but states, nothing in the cwd. `data_folder_move` copies `system/` whole → BIOS + cards move (test); there is
    no backup feature.
  - *RA*: console 21, `rc_hash_ps2` through `hash_cd_reader` (path-based; `.chd` / `.cso` / `.zso` hash like the
    `.iso` while rcheevos' default reader returns `None`); LBA math `u64` end to end (`FileTrackReader`, `DiscTrack`,
    the FFI `cd_read_sector`, and the pure `chd_dvd_reader::hunk_of`) proven at sector 2 097 157 (> 4 GiB) over the
    virtual disc; memory maps EE 0x0 32 MiB + scratchpad 0x70000000 16 KiB = rcheevos' layout (regions ready at
    frame 1). Hardcore rules = registry only (`hardcore_rules_tests::pcee2_rules_come_from_the_registry_alone`).
  - *Tests*: probe / identity / RA-hash / LBA / BIOS-rule / picker / option / exit-4 tests need no DLL and no BIOS.
    The real-core suites (`ps2_real_core_suite_tests.rs`, achievements loader arm, RA memory row, launcher parity
    case, `tests/runner_ps2_real_core_tests.rs`) are gated on **`NOSTYRA_PS2_BIOS_DIR`** (a flat folder with the
    user's dump; `ps2_bios_test_gate.rs` copies the files that parse as `<stem lower>.bin`, never sidecars) and
    skip with one note otherwise — so they never run in CI (`ci.yml` fetches the core only). No BIOS in the repo,
    ever.
- **Core choice**: a system can have several cores. Our own (`own_core_specs.rs`, §3.9–§3.22) plays by
  default (`default_core_for_system`), and `SystemSpec.standard_core_id` names the released libretro core that stays
  beside it for games that ours does not run. In `CoreSpec`, `source` says where a core comes from
  (`Buildbot` = downloaded, `Bundled` = built and shipped with the app: never downloaded, version = app version),
  `experimental` gives it the badge, and `state_stem_prefix` keeps its state files apart.
  - *Which core plays*: the launcher asks `core_resolution::chosen_core_for_platform` wherever it needs the core of
    a game; netplay guests take the host's (§3.8). The runner goes by the library it was given: `core_for_library`
    finds the spec from the file name, and an unknown name gets the standard core's rules and a warning.
  - *Where the player chooses*: `CorePicker` on the game's page and in the Play dialog (`ResumeDialog`), and Settings:
    one stored choice per system. The picker says that our core is still being tested and which core to turn to.
    `resumeDecision` opens the dialog without a resume point, too, where there is a choice: in `resume.mode` `ask`, or
    when the other core has kept states of the game. The dialog reads the resume point again after a switch.
  - *Stored choice* (`config_layers::core_choice_store`): `<data>/config/core-choices/<system>.json`,
    `{"core":"<core id>"}`, read at every Play. No file = never chosen. Going back to the default writes its id and
    deletes nothing. On this device only the player writes a choice, in Settings, on the game's page or in the Play dialog (`set_core_choice`), and only a core it
    can use; the sync puts files from other devices in place as they are.
  - *Fallback*: resolving only reads. A stored core this device cannot use (unknown id, wrong system, library
    missing) stays stored, the default core plays (the standard one in a copy of the app without ours), and the player is told once per system and core in one run of the
    app (event `core-fallback-notice`; on phones the start message). Settings shows it as "not available".
  - *Library files* of our cores (`<stem>` = `CoreSpec.library_stem`):

    | Platform | Place |
    |---|---|
    | Windows | `<stem>.dll` beside `Nostyra.exe` |
    | macOS | `lib<stem>.dylib` in `Nostyra.app/Contents/Frameworks` |
    | Linux and dev builds | `lib<stem>.so` / `.dylib` / `<stem>.dll` beside the launcher in `target/<profile>/` |
    | Android | `libnostyra_<core id>.so` in the APK |
    | iOS | `<stem>.framework` in the app's `Frameworks` |

    On desktop `bundled_core_path.rs` searches `NOSTYRA_BUNDLED_CORES` (debugging, tests), the launcher's folder, then
    `../Frameworks`. Packaging: [deployment guide](deployment-guide.md#nostyras-own-cores-in-a-release).
  - *State files*, all in the game's save folder; no core lists, loads or overwrites another group's. The Detail
    page says how many the other core has (`get_other_core_states`):

    | Files | Written by |
    |---|---|
    | `slotN.*`, `auto.*` | the system's standard core (on phones only Snes9x and Genesis Plus GX, §1.2) |
    | `nostyra-slotN.*`, `nostyra-auto.*` | our own core, on every platform, the web edition included |
    | `web-slotN.*`, `web-auto.*` | the web edition's EmulatorJS cores |

  - *Sync of the choice* (`cloud_core_choice_sync.rs`): the folder is a cloud unit of its own,
    `shared/core-choices`, limited to `<name>.json` files of at most 4 KiB. It is sent right after a choice and
    checked with every library pass; `core-choices-changed` refreshes the UI. Files merge one by one, so changes to
    different systems never meet. For the same system the later change wins without a question
    (`ConflictRule::NewerWins`, only this unit; in the same second the cloud's), and the losing file goes to the
    backups. A choice for a core this device lacks is kept and passed on as it is, never replaced by the fallback.
    Older app versions do not know the unit and leave it alone.
  - *Later change* means the file time. A pulled file has the time of its download, so
    `<data>/cloud/received/shared/core-choices.json` records which files only came from the cloud: these never win.
    An older choice can still win when
    - the clocks of two devices differ;
    - `<data>/cloud/` is lost, or a tool that does not keep file times copied the data folder;
    - a device tries another core, goes back and syncs before an earlier change made offline elsewhere arrives (its
      file equals the cloud's, so the time of going back is not sent);
    - the app dies between placing a pulled file and recording it (milliseconds).

    A choice that came from one account also loses to any choice in the next account. In all cases picking the core
    again settles it.
  - The web edition reads and writes the same files (`core-choice-file.ts`), so a shared Data folder has one choice. It offers our own core and EmulatorJS's, the latter under the id of the desktop's standard core. Any other stored core plays ours. A system without an EmulatorJS core plays ours, whatever is stored.
- **Battery memory** (runner `sram_persistence`): `SAVE_RAM` → `save.srm`, and `RETRO_MEMORY_RTC` →
  `rtc.bin` when the core keeps a cartridge clock apart from SRAM (mGBA's Game Boy MBC3 games: 48 bytes,
  restored before the first frame so the in-game clock advances by the time the game was closed; GBA
  cartridge clocks read the host clock, nothing stored). Both load right after `retro_load_game`, flush
  every 60 s if changed and on exit, at the core's size at that moment: mGBA reports a 128 KiB GBA save
  buffer until the game first touches its save chip, so a shorter file just fills its start; a longer one
  is kept as `<file>.bak` just before the first save that trims it (loading writes no file: netplay guests
  load, too). Genesis Plus GX reports 64 KiB before the
  first frame, then only up to the last non-0xFF byte (2 bytes for the test ROMs; 0 = untouched → no file
  written), so `save.srm` is small and loads as a prefix. Mupen64Plus-Next exposes one 296 960-byte
  SAVE_RAM (EEPROM at offset 0, 4 controller paks, SRAM, Flash; RetroArch layout), formatted inside
  `retro_load_game` and loaded after it.
- **One save, two cores**: the cores of a system share the game's save folder, and a save made with one goes on
  in the other. Exceptions: Nostyra PSP cannot read the saves that PPSSPP encrypts (§3.20), and Nostyra GameCube and
  Nostyra PS2 begin with a copy of the other core's saves and then keep their own (§3.21, §3.22). Registry data says where a core differs: `CoreSpec.save_ram_file` (Nostyra Lynx:
  `content.eeprom`, which Handy reads and writes itself), `visible_save_file` (Nostyra PS1: `pcsx-card2.mcd`, which both
  PlayStation cores read and write themselves; Nostyra GameCube: `gamecube-card-a.raw`, for the Wii `wii-saves.bin`
  through `other_visible_save_file`; Nostyra PS2: `ps2-card-1.ps2`), `rtc_file` (Nostyra SNES: `rtc.nostyra.bin`) and
  `save_ram_mirror` (Nostyra NES: a 256- or 128-byte `SAVE_RAM` of a mapper 16 or 159 cartridge is also kept in
  Mesen's `<content>.eeprom<size>`; other boards with as little battery RAM, mappers 19, 80 and 207, use
  `save.srm` in both cores). `runner_data_paths` builds the paths from the spec of the loaded core.
  - *Mirror* (`ipc_protocol::battery_save_source`, runner `save_ram_mirror`): a file counts if it has exactly the
    size and is not blank (all `0x00` or all `0xFF`). The newer one is loaded, `save.srm` when the times are
    equal, and every flush writes both. If they differed, the first flush writes both even without new progress,
    and copies the one that lost to `<file>.before-import-older` first (only the latest is kept). If that copy
    fails, the file is not overwritten and the next flush tries again. File times are data here: whoever puts an
    older version of a save back must give it its old time. The web edition writes only `save.srm`. Phones
    follow the same rule as the desktop, but sync only `save.srm`: a mirror is named after the ROM file, so each device
    would add one of its own.
    Mesen never reads that file, and it writes its own at every exit, also without new progress (measured), so
    opening a game in Mesen is enough to make its file the newer one.
    Known limit: a cloud pull gives files the time of their download, one after the other in name order. When
    `save.srm` and a mirror with other contents arrive in the same sync, the one with the later name counts as
    newer, whichever was played last; the other is kept as `.before-import-older`.
  - *Backup before a core switch* (`ipc_protocol::backup_before_core_switch`, called before the core is loaded,
    never for netplay guests and spectators): when our core, or the standard core after
    another one, first meets a save file, the file is copied to `<file>.before-import-<core id>`. At most one copy
    per file and core, never overwritten or removed, not synced to the cloud. A game without a save gets the
    empty marker `no-save.before-import-<core id>`, so that the way back is backed up; so does one whose only
    copies failed. The player sees "In-game save backed up before switching to <core>" instead of the menu hint,
    or just "In-game save backed up" when that core already has a copy or marker for the game. If a copy fails, a message says so, the
    game starts all the same and the next start tries again. `--print-config` makes no copy and gives the core an
    empty save folder.
  - The launcher's `sram-newer` check reads the file the runner would load
    (`StateLoadRule::battery_save_file`).
  - Tests: `cross_core_save_exchange_tests` (in both directions, with the real cores; no Dreamcast, GameCube, Wii or
    PlayStation 2 there).
- **Staged content (M9)**: a core that loads content by path (`need_fullpath`, e.g. Genesis Plus GX)
  ignores preloaded bytes. The runner preloads a cartridge when it is soft-patched or its path has 256+
  UTF-8 bytes (the core truncates longer paths); libretro-host (`SessionConfig.staging_dir`) then writes
  the bytes to `<data>/temp/staged-content/<pid>/content.<ext>` (same extension: the core picks the
  system by it) and passes that path; the file is deleted after unload, and folders of crashed runners
  older than 1 h are removed at the next runner start. A staged path of 256+ bytes itself fails with
  `HostError::StageContent` (exit 4). Discs are never preloaded. `CoreSpec.stage_content` (M17, Handy;
  `SessionConfig.stage_content`): the runner always preloads the cartridge and the host stages it even though
  the core is not `need_fullpath` (rule `need_fullpath || stage_content`; data pointer still passed). Handy
  ignores the bytes and re-reads `info->path`, so soft patches apply and its EEPROM is always named
  `content.eeprom` (stable across ROM rename, ZIP and patch).

### 5.2 Web edition library and player (M16, `apps/launcher/src/backend/web/`)
The browser build (`vite --mode web`) runs the same React launcher over in-page
commands named like the Rust ones. Library data lives in its own SQLite (sqlite-wasm,
OPFS, desktop migrations unchanged); the desktop `nostyra.db` is never opened.
- **Folders:** `open({directory})` → `showDirectoryPicker` → opaque ref → `add_library_folder`
  stores row `library_folders.path = web:<token>` + the handle in IndexedDB (token = random
  8 hex). `games.rom_path = web:<token>/<relative path>`; wasm reads it as `/web/<token>/…`.
- **Cloud saves** (`cloud/`, `crates/web-cloud-sync`, `crates/web-disk`): the sync of the desktop (planner, executor, Local folder provider),
  compiled to a module of its own that runs in a worker. Its files are those of the page, which answers with promises, so the
  module's file calls suspend it (WebAssembly JavaScript Promise Integration; without it `capabilities.cloudSaves` is off).
  - `cloud-sync` reaches files and the clock only by `crate::disk`: `std` compiles for the browser and then fails without a word
    (`scripts/check-wasm-crates.*` looks for it). A new file there appears whole when it is closed, and a move is a copy; so the save
    that a pull replaces is copied to the backups and stays in place until the new one is written (`take_before_replacing`).
  - The module sees `/data` (Data folder), `/data/cloud` (this browser's notes, OPFS `nostyra-cloud/<token of the Data folder>`:
    a desktop app on the same Data folder has its own), `/data/cloud/backups` (the desktop's) and `/cloud` (sync folder).
    Notes of one Data folder with the files of another would make saves look deleted: whatever changes a folder
    runs in `withoutSync`, which stops the sync and drops work that began before.
  - `sync-queue.ts`: one request at a time; a waiting player goes first and stops what runs. Before the game reads its saves the
    queue is empty (`clearForPlay`). `cloud-jobs.ts`: before a game (15 s), after it, at the start, on Sync now, after a core choice.
  - Scope: that of a phone plus the EmulatorJS cores' files (`SyncScope::web_files`), so no states of cores for computers.
- **Scan** (`scan/`): page side `scan-command.ts` (one scan, rerun queue, DB writes, events
  `scan-progress`/`scan-finished` with desktop payloads + `desktopOnly`), module worker
  `scan-worker.ts`: pass A per folder = walk (dot-folders and Windows system folders skipped)
  → register every file in wasm (`FileReaderSync` `read_at`, 64 KiB read-ahead) → classify
  (`classify_for_scan` / `zip_single_rom`; unchanged cartridges keep their stored system)
  → `group_disc_files` → non-web systems counted only; page marks vanished rows missing.
  Pass B = changed entries → `identify` (hash + DAT + metadat, desktop rules) → upsert in
  batches of 50 (guarded statements: update / sha1 relink / insert). DAT-gated `.bin` (M17, desktop
  rules, loose files only): `scan-dat-pending.ts` `splitDatPending` moves still-failing `.bin` files to a
  pending list after `hiddenFailures` (archives never pending; pending paths count as present);
  `scan-hashing.ts` `resolvePending` asks wasm `dat_pending_candidates(path)` and `dat_hit(path, systemId,
  &WebDat)` (borrowed DAT handle) per candidate in registry order with the cached system DAT, first hit →
  a normal game; miss → `dat_pending_hint`; a DAT load error stays a problem, retried next scan. Fingerprint = size +
  `File.lastModified` (ms, stored in `file_mtime_ns`). Cancel terminates the worker.
- **DAT/metadat:** `scripts/copy-web-libretro-database.*` copies the web systems' files
  (registry-driven via the wasm catalog, ~30 MB for 18 systems) to `public/libretro-database/`
  (`publicDir` only in web mode), fetched lazily per system (`catalog/system-dat.ts`).
- **Artwork** (`artwork/`): TS port of the thumbnail name rules (tests = desktop table);
  GitHub tree index per repo cached 7 d in OPFS `artwork/index/` (+ETag); images from
  `raw.githubusercontent.com` only; covers → ≤ 600 px JPEG q0.85, heroes = validated PNG,
  in OPFS `artwork/<gameId>-cover.jpg|-hero.png`; refs `opfs:artwork/…` → `nostyra-asset:`
  tokens → object URLs. Same job rules as desktop (4 parallel, 7-day retry, transient breaker,
  auto-fetch after scan).
- **Missing removal:** web DB rows + cached art only; shared saves/config are never deleted.
- **Player** (`player/`, `play/`, phase 06): EmulatorJS 4.2.3 vendored by
  `scripts/fetch-emulatorjs.*` (sha256 pinned per file; runtime from the EJS CDN, core builds
  from npm `@emulatorjs/core-*`, core list checked against the registry's `web_core`) into
  `public/emulatorjs/4.2.3/` (git-ignored; `-legacy-wasm.data` per core + PCSX `-wasm.data`,
  reports, 7z/zip extractors, LICENSE, SOURCE.txt). Eight web cores (`WEB_CORES`): fceumm, snes9x, mgba,
  genesis_plus_gx, pcsx_rearmed and (M17) stella2014, prosystem, handy. `fceumm` and `stella2014` are web-only
  (`WEB_ONLY_CORES`: no shared `config/core/` layer; 2600 web states never meet desktop Stella); prosystem and
  handy are the desktop's libretro cores (`SAME_LIBRETRO_CORE`, shared core layer). Atari saves on the web =
  states only (no SRAM; Handy's `.eeprom` is not synced). Play opens one same-origin
  `public/player.html` iframe (plain `player-boot.js`, no inline code; z 45 above the launcher,
  React Exit button + slot picker above it) and posts `boot` (content `File`, BIOS bytes,
  SRAM bytes, state to load); the iframe sets the `EJS_*` globals (no core options, D6;
  netplay/cheats/export/quick-slot/settings buttons hidden; `checkForUpdates` no-op) and, in
  `saveDatabaseLoaded`, wipes IDBFS `/data/saves` and writes `<save dir>/game.srm|.rtc` and the
  BIOS files (content dir = RetroArch system dir). Every content file is named `game.<ext>`
  so the save path is known; after `start` it must equal `/data/saves/<dir>/game.srm`, else
  write-back is off for the session. Content prep (`content-prepare.ts`): cartridge File;
  single-ROM ZIP → wasm `read_zip_rom`; patch chain beside the ROM (desktop lookup rules) →
  wasm `apply_patch` (failure → unpatched); PS1 cue with one track → its `.bin` directly (D10),
  more tracks → store-only zip `Blob` of `game.cue` + the original track Files (streamed
  CRC); m3u → first disc; CHD/others as is.
- **Own player** (`nostyra-player.html`, `src/player/`): plays every system it has a core for, unless the
  user has chosen the standard core, which EmulatorJS then runs. EmulatorJS has none for Nintendo DS, Nintendo 64,
  Dreamcast, PSP, GameCube, Wii and PlayStation 2 (`play-core.ts`, `playsInBrowser`). `scripts/build-web-cores.*` builds the cores of `scripts/own-cores.txt` with SIMD into
  `src/player/cores/` (git-ignored); Vite serves them hashed under `assets/`. A build without them offers EmulatorJS only.
  - *Threads:* the core runs in `core-worker.ts` (a disc read must be synchronous: `FileReaderSync`), paced by the worker's
    `requestAnimationFrame` (`frame-pacer.ts`), and draws on an `OffscreenCanvas` (`picture-painter.ts`: whole-number
    enlargement, then the browser fits it). Sound goes over a `MessagePort` directly to an `AudioWorklet`
    (`audio-stream.ts` resamples). A core that draws by itself gets a canvas for WebGPU, from which the painter copies; for its
    states the game stands still until the pictures are there (§3.21). No `SharedArrayBuffer`, so no COOP / COEP headers; no `unsafe-eval`.
  - *Page:* `own-player.ts` speaks the messages of `player-messages.ts`, so sessions, the slot picker, write-back and
    bindings (`player-input.js`, `player-pads.js`) are the same code for both players. Held fast forward runs frames for
    11 ms of every picture. Full screen is asked of the launcher page, whose Exit button and slot picker lie above.
  - *Content:* cartridges keep their file name (after unzipping and patching), because some cores tell the console by
    the ending. For discs every track, and every disc of an `.m3u`, is passed as a `File`
    (`.m3u`, `.cue` and `.gdi` sheets are read for them). CDI, WIA and ELF files count as games for the desktop app (`opensInBrowser`).
  - *Files:* exactly the desktop's: `CoreSpec` names for battery RAM, clock and memory card 2, the core's own names for the
    Dreamcast's cards (only those that `is_card_file_name` accepts), states
    `nostyra-slotN` / `nostyra-auto` with the desktop's sidecar (`own_core_states_json.rs`). Write-back starts from the
    memory as loaded, so a game that saves nothing leaves no file; a memory card of another size is never written.
    Not written: the copy that Mesen reads (`save_ram_mirror`), as on phones. The Nintendo DS core changes the length of
    its battery RAM while a game runs (`CoreSpec::unsettled_save_ram`): it always writes `save.srm`, at the length the
    desktop would (`sramInFile`). A file that gets shorter is first copied to `save.srm.bak`, and a state names the CRC of
    the file, not of the memory.
  - *Memory stick* (`memory-stick-store.ts`, `memory-stick-sync.ts`): the PSP core has no folder in a browser. It hands
    out its files when they change (`Machine::kept_files`), at most once a second, and gets them back at the start.
    Only saves are kept; a game that writes anything else is told so. Before several files change, the new ones
    go into a journal, `memory-stick.web.tmp`, which the next start finishes. If somebody else (the desktop app, another
    tab, a sync tool) has changed the saves since they were read, nothing is written over: the session's
    files go to `memory-stick.conflict-<time>`. That file has the journal's format, which no app reads yet. Moving to
    another Data folder leaves a save out as a whole if the folder has any file of it.
  - *Pen:* a core with a touch screen gets the mouse, a finger or a pen on its picture (`pen-state.ts`; one at a time, a
    tap between two frames still counts for one). The toolbar then lies at the top. There are no core options, so the DS
    lid stays open.
  - *First switch:* `core-switch-backup.ts` makes the desktop's `.before-import-<core>` copies; the rule is
    `plan_core_switch_backup` in `ipc-protocol`, shared through wasm. Memory sticks: `memory-stick-backup.ts`.
- **Saves:** `saves/<sys>/<rom key> [ID]/` found/created via wasm `find_entry_name` /
  `new_entry_name`. SRAM rule (D7, `sram-rule.ts`): load `save.web.srm` if present else
  `save.srm`; write `save.srm` unless an existing one has another length → `save.web.srm` (not for a core that learns the length from the game, see *Own player*)
  (desktop never reads it). Write-back (`sram-sync.ts`): player `saveSaveFiles` bytes on the
  30 s flush, tab hidden, EJS menu and exit; CRC-compared, atomic `DataDir.writeFile`; failures
  retried 1 s / 5 s / next flush, still failing at exit → OPFS `pending-saves/saves/…` +
  launcher banner (Retry; also retried at every start). Each file is written and parked on its own; one that cannot be
  parked either (browser storage full) is named in the error of the session. mGBA `.rtc` ↔ `rtc.bin`.
- **States / resume** (EmulatorJS cores): `web-slot0..9` / `web-auto` `.state/.json/.png` in the same folder
  (wasm `web_state_stem`, sidecar `web_state_sidecar` with `build:"web"`, `core_version
  emulatorjs-4.2.3`, SRAM + patch CRCs); `web_state_refusal` refuses another core/build
  ("Made by another EmulatorJS version"). EJS Save/Load buttons → `web-slot-picker` event →
  React picker → `web_slot_picker_choose`. Exit with `resume.auto_save` (config layers via
  wasm `config_resolve`) writes `web-auto.*`; `get_resume_info` gives the desktop warnings
  (`sram-newer`, `patch-changed`, `state-incompatible`). Thumbnails are `datadir:` asset refs.
- **Sessions:** `session-started` / `session-launch-timeout` (60 s) / `session-ended` with the
  desktop payloads (start failure → `{kind: core}`, disc hint "CHD needs much less memory");
  play time → web `play_sessions` (source key = pending file name) and, for a picked Data
  folder, `sessions/pending/<ms>-web.json` (wasm `web_pending_session_json`, with
  `content_sha1`). BIOS: Settings → BIOS lists `system/` files (size, signature, known names;
  no md5 on the web) and "Add BIOS file…" copies a picked file (`showOpenFilePicker`).
- **Settings + controls** (`config/`, `controls/`, phase 07): the same TOML layers as the desktop,
  read from the Data folder (`config-scope.ts`: global scope = `config/global.toml` alone; a game =
  global, `system/<sys>`, `core/<coreLayerId>` only when non-null (NES: none, Q9),
  `game/<sys>/<entry>.toml`) and edited by the shared Rust rules through wasm:
  `gameplay_settings_view` (= `config_layers::gameplay_config_view`, the desktop's view),
  `config_set_known_value` (unknown / global-only-in-game keys refused), `config_assign_binding`
  (`config_layers::plan_assign`, steal on the scope's resolved binds), `config_reset_controls`,
  `input_catalog_json`; the edited text is written atomically (refused while the picked folder
  needs Reconnect), unknown keys survive → the desktop reads the same file. The web catalog
  lists only the hotkeys the browser player has (`WEB_HOTKEYS`: pause, save/load state via the
  slot picker, fast-forward); shader, scaling, run-ahead and rewind rows are hidden
  (capabilities). Keyboard capture = DOM `code` (= stored winit name, `Meta*` ↔ `Super*`);
  gamepad capture polls `navigator.getGamepads()` per frame (standard layout only; index ↔
  positional name in `lib/web-input-map.ts`; label style from the pad id).
  In the player: `lib/web-input-map.ts` `playerInput` builds `EJS_defaultControls` for pads
  (first standard-button bind per game button, all 4 players; stick actions keep EJS's axes;
  other pad binds shown "Not used in the browser" in the editor, kept in the TOML) and the
  tables `public/player-input.js` reads: port-1 keyboard by physical `KeyboardEvent.code`
  (both binds, `simulateInput`), web hotkeys for keyboard and pads, fixed Esc / Guide (tap =
  pause/resume, hold 1 s = `exit-request` → Exit), Select+Start held = pause/resume. EJS's
  control-remap menu is hidden (`EJS_Buttons.gamepad = false`). Keyboard focus (0.3.2, macOS):
  `player-frame.ts` focuses the iframe's window on `load` and forwards bound keys / Esc that
  land on the launcher page as `{type: "key"}` (skipped while a `<dialog>` is open), then
  refocuses the player; `player-input.js` focuses its window at start and on pointerdown.
- **Packaging + hosting** (phase 09): `scripts/build-web.{ps1,sh}` → `build-web.mjs` runs the
  wasm build, EmulatorJS fetch (sha256), DAT copy, licence notices (`public/notices/`: Nostyra
  GPL-3.0, `GPL-2.0.txt` + `Handy-zlib.txt` from `third-party/core-licences/` (M17: the Stella 2014 and Handy
  archives ship no `license.txt`), cargo-about for `wasm32` over `crates/web-bindings` and every own core with crates of its own, by
  `scripts/generate-rust-notices.mjs` with `about-parts.hbs`; the licences of Noto Sans and Noto Sans JP (PSP and GameCube cores) and of FFmpeg's ATRAC3+ decoder (PSP core); npm notices
  `--web` without Tauri), `npm run build:web`, `check-web-bundle`, then writes
  `dist/nostyra-web-<version>/` = `play/` (served at nostyra.com/play/, ~62 MB / ~218 files),
  `vercel.headers.json`, `DEPLOY.md` (= `docs/web-edition-deploy-guide.md`), `build-info.json`,
  + zip; prints bytes per part and checks Vercel's 100 MB / 15,000-file CLI upload limits.
  Headers have one source, `apps/launcher/web-headers.mjs` (rules never set one key twice on a
  path): launcher CSP (no `'unsafe-eval'`; artwork from api.github.com / raw.githubusercontent.com)
  and `/play/player.html` CSP with `'unsafe-eval'` (EJS asm.js extractors, D3), `no-cache`
  pages, `immutable` `assets/` + `emulatorjs/`, 1 day `libretro-database/`, wasm / data
  Content-Type, `nosniff`, `Referrer-Policy: no-referrer`, no COOP/COEP. The web-only Vite
  plugin `web-vite-plugin.mjs` serves them per path in `vite preview --mode web`, injects the
  classic `public/browser-gate.js` before the module entry (no `showDirectoryPicker` or mobile →
  static "needs Chrome or Edge on a computer" page; `main.tsx` does not start the app when
  `<html data-unsupported-browser>` is set) and stamps the version into `public/licences.html`
  (`static-page.css`; Nostyra source link = tag `v<version>`). Web mode uses `appType: "mpa"`
  (a missing file is a 404, as on the host). Deploy is manual into the separate nostyra.com
  Vercel project (no Git-triggered builds / CI).

## 6. File Locations (per-user, via `directories` crate)
Root = `ipc_protocol::data_root()`: the folder chosen in Settings → Data folder, stored as one UTF-8 path in `ProjectDirs.config_dir()/data-location.txt` (`%APPDATA%\Nostyra\config\data-location.txt`, outside the root so it survives a move), while that folder exists; else the default: `<exe dir>/data` in a portable copy (`portable.txt` beside the exe, `ipc_protocol::portable_dir`; the location file then also lives beside the exe), otherwise (`ipc_protocol::default_data_root` → pure `choose_default_data_root`, M16) the legacy `ProjectDirs("", "", "Nostyra").data_dir()` (`%APPDATA%\Nostyra\data`, `~/Library/Application Support/Nostyra`, `~/.local/share/nostyra`) **while it holds `nostyra.db`** (an install from before M16: never moved silently), else `<Documents>/Nostyra` (`UserDirs::document_dir()`; new installs, so the web edition can share the folder: Chrome refuses AppData), else (no Documents folder) the legacy folder. The Windows installer writes two files into `%APPDATA%\Nostyra\config` at the first setup: `data-location.txt` with the chosen data folder, and, if a ROM folder was chosen, `installer-rom-folder.txt`, which the app imports and deletes at its first start. The installer's own default is `<Documents>\Nostyra`, or `%USERPROFILE%\Nostyra` when Documents is inside OneDrive and holds no `Nostyra\nostyra.db`. Settings → Data folder shows a hint to move a root under AppData to share it with Nostyra Online. Runner `--data-dir` overrides it (the launcher always passes it). Changing the folder (`data_folder_commands`) refuses while a game/scan/artwork fetch/core download runs, optionally moves the entries below (`data_folder_move::DATA_ENTRIES` only, so a shared folder keeps other files): DB connection closed, everything copied first (a failed copy reopens the old DB, nothing changes), location written, copied originals deleted; existing target files are overwritten only on request (else kept, their originals stay behind). The app then restarts. `cores.library_path` (absolute, unread) goes stale after a move. `<rom>` = ROM file stem, Unicode kept, Windows-forbidden chars → `_`, reserved device names suffixed; the per-game folder/file is `<rom> [<ID>]` where `<ID>` is the content id (see 5.1 "Per-game file names"), so same-named ROMs with different content do not share saves. The name is computed by `ipc_protocol::game_folder_key` and `rom_key` (shared by runner and launcher: `saves_dir_for_game`, `game_config_path_for_game`). M0 creates only `saves/` and `system/`.
```
<root>/
├── nostyra.db    # M1+
├── cores/        # M1+: downloaded cores (our own are in the app, §5.1)
├── config/       # M3: global.toml, system/<id>.toml, core/<id>.toml, game/<platform>/<rom> [<ID>].toml; core-choices/<system>.json = the core chosen for a system (§5.1)
├── cloud/        # M19: sync state: base/<account>/ (last synced file lists), received/ (core choices that came from the cloud), backups/, device id, sign-in (desktop)
├── sessions/pending/ # M1: runner play-session records awaiting import by the launcher; M16: <ms>-web.json from the web edition (rom_path = web:<folder>/<path>, matched by content_sha1 = games.sha1, any case; kept up to 30 days while no game has that sha1, then dropped)
├── temp/staged-content/<pid>/ # M9: content.<ext> staged for a path-loading core while a game runs
├── saves/        # <platform>/<rom> [<ID>]/ = one folder per game (ps2 on PCEE2: save states only, M18): save.srm, rtc.bin (cartridge clock, M7), rtc.nostyra.bin (Nostyra SNES), <file>.before-import-<core id> (copy before a core switch), <file>.before-import-older (the older of two NES EEPROM saves), nostyra-slotN.* / nostyra-auto.* (states of our own cores, same format), PSP/SAVEDATA/<dir>/ (the memory stick of both PSP cores; its copies before a core switch are PSP%2FSAVEDATA%2F<dir>%2F<file>.before-import-<core id>; complete.nostyra.tmp and *.nostyra.tmp = a write of our core that the next start finishes), slotN.state + slotN.json {core_name, core_version, created_at, sram_crc32?, save_file_crc32? (the file of `CoreSpec::visible_save_file_on`), card_files_crc32? (Dreamcast cards), rom_patch_crc32?, state_len?, state_crc32?, content_tag? (M14)} + slotN.png thumbnail (clean core frame); auto.* = resume point (M4); M16 web edition files in the same folder: web-slot0..9.* / web-auto.* (never listed, loaded or deleted by the desktop; removing a missing game deletes them with the folder), save.web.srm (web-only SRAM, never read by the desktop), memory-stick.web.tmp (a write of PSP saves that the next start finishes), memory-stick.conflict-<time> (PSP saves that met newer ones); User/ = Dolphin's GCI memory card, Wii NAND and shader cache (gc / wii, M14); content.eeprom = Lynx cartridge EEPROM, written by Handy (M17) and Nostyra Lynx; pcsx-card2.mcd = PlayStation memory card 2; <product>.A1.bin … .D1.bin = Dreamcast memory cards; gamecube-card-a.raw / wii-saves.bin (Nostyra GameCube); ps2-card-1.ps2 (Nostyra PS2)
├── achievements/ # M15: credentials.json {user, token} (plaintext, 0600 on Unix), pending/<ms>-<rand>.json offline journal, games/<sha1>.json runner snapshot for the launcher tab, offline-cache/<user>/ last server answers (login2.json incl. the token, sets/<hash>.json, sessions/<hash>.json; removed on logout / login expiry / account switch)
├── cache/achievement-badges/ # M15: <badge>.png, <badge>_lock.png, game_<icon>.png (shared by runner and launcher)
├── logs/         # v0.1.0: launcher-<YYYYMMDD-HHMMSS>.log per launcher start, runner-<stamp>-<system>.log per game session (10 MiB cap), nostyra-bug-report-<stamp>.zip; cleanup at every start keeps 10 launcher + 30 runner logs, drops logs > 14 days and zips > 7 days (`ipc_protocol::log_files`); not moved by a data-folder change
├── artwork/      # M2: <game_id>-cover.jpg (≤ 600 px, JPEG q85), <game_id>-hero.png (snap/title), index/<system>-tree.json(+.etag) per system; served via asset:// (scope = this folder + `saves/` for state thumbnails); clearable in Settings
└── system/       # core system dir (BIOS/firmware if a core needs it); pcsx2/bios/ = the user's PS2 BIOS dump(s) as <stem>.bin + .rom1/.rom2/.erom/.nvm/.mec sidecars (imported by Settings → BIOS; the core writes .nvm/.mec there) and pcsx2/memcards/Mcd001.ps2 + Mcd002.ps2 = the shared PS2 memory cards (M18; both move with the data folder, no backup feature); dolphin-emu/Sys/ = Dolphin's system files, copied from <cores>/dolphin-emu/ (M14); melonDS DS/ = wfcsettings.bin written by melonDS DS (M13); PPSSPP/ = PPSSPP's system files, copied from <cores>/PPSSPP/ (M12); dc/ = dc_boot.bin + dc_nvmem.bin (Flycast, M11); Mupen64plus/ = Mupen64Plus-Next's mupen64plus.ini + GLideN64 shader cache (M10)
```
Chrome swap files (`*.crswap`, `ipc_protocol::is_browser_swap_file`) are what an interrupted web write leaves beside its target: the desktop skips them (state listing, pending-session import, legacy-entry copies), the runner removes ones older than 1 day (`STALE_BROWSER_SWAP_AGE`) in the game's folder when a game starts, the import does the same in `sessions/pending/`, and a data-folder move drops them instead of copying.

## 7. Platform Notes
- **Windows**: DX12/Vulkan via wgpu; released as a portable zip (`scripts/build-portable.ps1`) and as an NSIS installer per user (`scripts/build-installer.ps1`: the files of the zip without `portable.txt`, packed by the Tauri bundler). There is no MSI.
- **OpenGL cores (M10)**: need an OpenGL 3.3 driver (the hidden GL context may sit on an iGPU of a hybrid laptop: CPU readback cost only). macOS has no 3.x compatibility profile: Mupen gets a core profile there (OpenGL 4.1 on Metal). Two macOS-only workarounds: the runner reads SDL's event queue without pumping Cocoa while SDL video is active (`sdl_event_queue`; a pump inside a winit handler aborts the process), and `gl_vertex_attrib_fix` gives an enabled attribute without a buffer a default pointer (GLideN64 leaves one, and Apple's driver then rejects the draw: black screen). SDL windows are main-thread only on macOS, so the in-binary GL suite skips there; the N64 process tests (`runner_n64_gl_tests`) do run on a Mac that has the core. Linux CI runs the GL tests on Mesa llvmpipe (`SDL_VIDEO_DRIVER=offscreen`, `NOSTYRA_REQUIRE_GL=1`).
- **PCEE2 tests (M18)**: every real-core PS2 suite needs the user's BIOS (`NOSTYRA_PS2_BIOS_DIR`), so none runs in CI on any OS; with GL refused the suites take the core's readback path. Linux / macOS builds of the core exist on the buildbot (`fetch-pcee2-core.sh`) but are untested; Windows is the only verified target so far.
- **Dolphin tests (M14)**: Null-renderer suites (`dolphin_renderer=Null`: boot, MEM1 field counter, pad words, audio, clean state refusal) run on every OS; the GL suites (pixels and every state / slot / guard / strict-version / content-tag / resume suite) are GL-gated, so they run on Linux CI (llvmpipe) and a dev GPU but **not on Windows CI** (no GL 3.3 there; accepted) and not on macOS (SDL main-thread limit). Suites stay in-process in the runner test binary (keep-loaded makes several Dolphin sessions per process safe); process tests that spawn a Dolphin runner use `support::output_within` (deadline, kill on timeout). macOS arm64 JIT needs the `allow-jit` entitlement for a hardened runner; `scripts/release-macos.sh` signs the runner with it.
- **macOS**: Metal; universal or per-arch builds; cores must be signed/notarized.
- **Linux/Steam Deck**: Vulkan; Flatpak primary (deferred, Later); gamescope single-fullscreen-window behavior must be validated (launcher may hide while runner active).
