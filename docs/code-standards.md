# Nostyra — Code Standards

Last updated: 2026-12-27

## Principles
- YAGNI · KISS · DRY. Build only what the current milestone needs.
- Files < 200 lines; split by responsibility.
- File names: kebab-case, self-describing (Rust modules use snake_case per language rules: `frame_converter.rs`; crates/dirs use kebab-case: `libretro-host`).

## Rust
- Edition 2021+, stable toolchain pinned in `rust-toolchain.toml`.
- `cargo fmt` + `cargo clippy -- -D warnings` must pass in CI.
- Errors: `thiserror` in library crates, `anyhow` in binaries. No `unwrap()`/`expect()` outside tests and truly unreachable cases (comment why).
- `unsafe` only inside `libretro-host` FFI boundary, the `hw-render-gl` OpenGL backend (glow calls, SDL GL symbol lookup for cores) and the `achievements` rcheevos FFI (its private `ffi` module only: declarations, `#[repr(C)]` mirrors checked by C size/offset probe tests, rc_client trampolines, safe wrappers) and `nostyra-core-kit`'s `frontend` and `export_macro` modules (the core side of the libretro C interface; our emulators themselves are safe Rust), plus direct `sdl3::sys` / OS calls the safe wrappers lack (keep each in one small fn with an item-level `#[allow(unsafe_code)]`); every `unsafe` block has a `// SAFETY:` comment. Every other crate / app root carries `#![deny(unsafe_code)]`, so the build enforces the rule.
- Never let a Rust panic unwind across `extern "C"` callbacks — wrap callback bodies in `std::panic::catch_unwind`.
- Logging: `tracing`; no `println!` in library crates.
- Settings that both apps read go through `config-layers` and paths keyed by ROM go through `ipc_protocol` (`rom_key`, `game_folder_key`, `saves_dir_for_game`, `game_config_path_for_game`, `state_file` / `StateSlotId`, `SRAM_FILE_NAME`): one owner per rule.
- Input / action / hotkey names, pad labels, reserved inputs and default bindings live only in `config-layers::input_binding_names`; binding conflicts are resolved only by `config_layers::resolve_input_conflicts`. `input-mapping` converts names to winit / SDL types (parity test: every name converts and round-trips); the launcher UI gets the lists from `get_input_catalog`, never a hand-kept TS copy.
- System and core facts (ids, extensions, size limits, header rules, DAT / thumbnail names, pad actions, per-system pad button names, core per system) live only in `crates/system-catalog`; every other crate and the UI (`get_systems`, `get_setup_state.cores`) read them. `scripts/check-system-literals.*` (CI) rejects `"snes"` / `"nes"` / `"snes9x"` / `"mesen"` / `".sfc"`-style literals in non-test code elsewhere (allow-list inside the script).
- Core quirks are registry flags, never `if core == …` in host or runner code: `CoreSpec.hw_render_required` (a refused GL request is fatal; states need the hw context), `strict_state_version`, `keep_library_loaded` (the runner then ends the process with `process_hard_exit::exit_now` after all saves and reporting), `requery_state_size`, `exact_state_size`, `port_devices`, `process_env`, `rumble` (only then the host answers `GET_RUMBLE_INTERFACE`; today only `nostyra_psx`), `analog_sticks` and `extra_pad_actions` (what a core reads beyond its system; ask `analog_sticks_for`, `pad_actions_for` and `pad_actions_of_every_core`, never the `SystemSpec` fields), `visible_save_file`, `firmware_rule` (M18: how BIOS files are validated — `KnownFiles` md5 / size list or `Ps2Romdir` ROMDIR parse — and which core option receives the chosen file; the one picker `system_catalog::ps2_bios_pick` serves both Settings → BIOS and the runner, so they never disagree), `hardcore_required_options`.
- Save-state files are loaded only through the runner's `StateFileGuard` (name, version, content tag, cap, length, CRC before the core); the launcher's verdict comes from the same `ipc_protocol::state_incompatibility`.
- Core process environment (`CoreSpec.process_env`) is set only through `libretro_host::set_process_env` (it also updates msvcrt's copy on Windows, which MinGW-built cores read); never call `std::env::set_var` for a core directly.
- RetroAchievements (M15): every `rc_client` call goes through `achievements::AchievementClient` on the session thread (`!Send`); HTTP work leaves that thread only as `Send` data (`ServerRequest`, background jobs) and its results come back through the client's drain; never hand a C callback or `cb_data` to another thread. Credentials, journal, snapshot and badge paths have one owner each in `crates/achievements` (`credentials_path`, `PendingJournal`, `snapshot_path`, `badge_path`; badge / icon names validated). Hardcore visibility is the single const `achievements::HARDCORE_UI_ENABLED` read through `hardcore_ui_enabled()`; core-option rules per core are registry data (`CoreSpec.hardcore_required_options`), never `if core == …`.
- Overlay text (M15): Unicode text (achievement titles, descriptions, user names) is drawn only with `video-renderer::TtfText` (embedded Noto Sans, NFC-normalised, cached glyphs, `.notdef` box for missing glyphs); the 5×7 bitmap font stays for ASCII-only status and menu labels. Fonts are loaded lazily on the first achievement overlay need, never at runner start; a new font must ship with its licence text in `assets/fonts/` and in the portable `licenses\` folder.
- Files written while a game may run (SRAM, states, thumbnails, config layers) use `config_layers::write_atomically`.
- Hot paths (per-frame/per-sample): no allocation, no locks contended with UI thread.
- Doc comments (`///`) on all public items; explain *why*, not *what*.
- Web edition (M16): crates the browser uses (`rom-identity`, `system-catalog`, `rom-patch`, `disc-image`, `ipc-protocol` / `config-layers` without default features, `web-bindings`, our own cores) must build for `wasm32-unknown-unknown` (`scripts/check-wasm-crates.sh`): OS access (`fs`, `directories`, clocks, logging setup) only behind the `native` / `fs` features; pure rules take bytes, text or a `read_at` callback. `wasm-bindgen` / `js-sys` only in `crates/web-bindings`, under `cfg(target_arch = "wasm32")`. A rule both editions need (naming, identity, config) is written once in Rust and exported to the web, never re-implemented in TS.

- Netplay (M20): **never log, print or put in an error text** a room code, room / seat token, TURN username / credential, ICE server list, ICE candidate or a peer's IP address — in the launcher, the runner and the server (the server logs an 8-hex hash of the room id). The session env `NOSTYRA_NETPLAY_SESSION` is taken out of the process env at runner start and listed in `REDACTED_ENVS`; structs that carry secrets (`RunnerLaunch`, `NetplayPlay`, REST responses, `NetplaySessionEnv`) redact them in `Debug`; transport crate log targets (webrtc, rtc_*, matchbox, tungstenite) stay off in the shared log setup; new netplay keys go into the launcher's `log_secret_scrub` with a test. Codes travel in the env / REST bodies only, never on a command line.
- Netplay is registry data: support level (`CoreSpec.netplay`: Yes / Experimental / No) and the 4-player setup (`CoreSpec.multitap`: devices per port, core options, room cap per system) live in `system-catalog`; eligibility goes through `netplay_eligibility` (registry + runtime serialization quirks), never `if core == …`. Port devices and options come from the room's `max_players` on **every** role before load (same function for host, players, spectators), so fingerprints agree.
- Rollback path = hot path: `RollbackDriver::tick`, save / load into the reused state ring, `NetplayInputSource::set_frame_inputs` and the input callback allocate nothing per frame and take no locks shared with other threads; only the matchbox message loop runs on its own thread, and talks to the core thread through lock-free channels. Side effects (SRAM tick, achievements, presentation, IPC) run on the forward path only (`frame > head_frame`), never during re-simulation.
- Netplay protocol changes bump the wire / lobby versions (`WIRE_VERSION`, lobby version tag) and the server API path (`/v1`); ggrs packets always go through the epoch-framed `SharedGgrsChannel`, never matchbox's own ggrs socket impl.
- `netplay-session` keeps its layering: no tauri / tokio / input-mapping / libretro-host / SDL / winit; the launcher uses it with `default-features = false, features = ["rest"]` only (no webrtc / ggrs in the Tauri binary); the pure part (no default features) must stay wasm-buildable for web peers.

## Own emulation cores
Cores we write ourselves, starting with `crates/nostyra-snes`.

**Which systems share a core**
- Same line of CPU *and* same line of video chip: one core. This is the case when one machine is an upgrade of the other or contains its hardware.
- Only the CPU in common: separate cores that use the same CPU crate.
- Nothing in common: separate cores. Never build one core for everything: a fix for one system must not force a new release and new tests for unrelated ones.

| Core | Systems | Why | Status |
|---|---|---|---|
| `nostyra_snes` | SNES | Nearly nothing in common with the NES | In the apps, experimental |
| `nostyra_nes` | NES | Own video and sound hardware | In the apps, experimental |
| `nostyra_gb` | Game Boy, Game Boy Color | The Color is an upgraded Game Boy | In the apps, experimental |
| `nostyra_gba` | Game Boy Advance | Different CPU and video from the Game Boy; its sound chip contains the Game Boy's | In the apps, experimental |
| `nostyra_sega` | Mega Drive, Master System, Game Gear, SG-1000 | Z80 in all four, video chips of one line | In the apps, experimental |
| `nostyra_atari` | Atari 2600, Atari 7800 | The 7800 contains the 2600 hardware | In the apps, experimental |
| `nostyra_lynx` | Atari Lynx | Own video and sound hardware, and a newer CPU (65C02) than the other Atari consoles | In the apps, experimental |
| `nostyra_psx` | PlayStation | Nothing in common with the other systems | In the apps, experimental |
| `nostyra_nds` | Nintendo DS | Own video and 3D hardware and two processors. Its ARM7 is the CPU of the Game Boy Advance, but it runs together with an ARM9 in one interpreter; sharing it would slow one of the two | In the apps, experimental; the only core on phones and the web |
| `nostyra_n64` | Nintendo 64 | Nothing in common with the other systems | In the apps, experimental; the only core on phones and the web |
| `nostyra_dreamcast` | Dreamcast | Nothing in common with the other systems. Its sound chip has an ARM7, but without Thumb and with a time line of its own | In the apps, experimental; the only core on phones and the web |
| `nostyra_psp` | PSP | Nothing in common with the other systems but the rules of the PlayStation's sound chip | In the apps, experimental; the only core on phones and the web |
| `nostyra_gamecube` | GameCube, Wii (desktop only) | Nothing in common with the other systems. Unlike them it translates code and draws with the graphics card, so it does not run everywhere | On the desktop, experimental; the only core on Android and the web |
| `nostyra_ps2` | PlayStation 2 | Nothing in common with the other systems; its second processor is the PlayStation's, but runs another system's modules on a time line of its own. It translates code and draws with the graphics card, as the GameCube core does | On the desktop, experimental |

Systems not in the table stay on their current libretro cores. "In the apps, experimental" means that the core plays its systems by default, and that the user can choose the system's standard libretro core instead ([Core choice](system-architecture.md#51-systems-classification-and-relink-m6-m7-m8-m9-m10-m11-m12-m13-m14-m17-m18)).

**Shared code**
- `crates/nostyra-core-kit` has what every core needs: the libretro boundary (`Machine`, `export_libretro_core!`), save states (`SavedState`, `StateCodec`, `state_fields!`), the local time and the benchmark. What only some machines have is off by default in `Machine`: games opened by path, core options, analog sticks, rumble, a touch screen, options that change while the game runs, changing discs, messages, a second save file, a frame rate that changes, memory that is completed in the background (`memory_place`, `prepare_memory`), files that the machine writes itself, for a page without a folder (`kept_files`). The kit knows nothing about any one system.
- `crates/nostyra-gb-sound` is the sound chip of the Game Boy, for `nostyra-gb` and `nostyra-gba`. What only the Game Boy Advance has is behind `Model::Advance`.
- Move more code into a shared crate when a second core needs it, not before. `crates/nostyra-cpu-6502` is the 6502 for the NES and Atari cores. The Z80 is needed by the Sega core only and stays in it.
- The Game Boy CPU resembles the Z80 but differs too much to share it.

**What every own core must meet**
- Written from scratch, not a fork. The core it replaces is compared only from the outside: picture, sound, speed and memory.
- Faster than the core it replaces. Measure both with every frame drawn and with frame skip.
- Runs on Windows, macOS, Linux, Android, iOS and the web (`wasm32-unknown-unknown`), without a JIT.
- In-game saves (`.srm`) have the same size and layout as in the replaced core and work in both directions. Test both directions.
- Save states of the replaced core are not converted. Ours have file names of their own (`nostyra-slotN.*`), so neither core ever loads or overwrites the other's.
- Save states are identical on every platform: fixed-size little-endian fields, no pointers or `usize`. The header names the system and the format version, and newer versions of the core still load older states.
- Naming: crate `nostyra-<family>`, library `nostyra_<family>_libretro`.

**Starting a core** (`crates/nostyra-snes` is the example)
1. Add the crate as `cdylib` and `rlib` with `#![deny(unsafe_code)]`, and give it `codegen-units = 1` in the root `Cargo.toml` like `nostyra-snes`.
2. Implement `SavedState` and `Machine` for the machine and call `export_libretro_core!` once.
3. Add `examples/bench.rs` with one call to `nostyra_core_kit::bench::run`.
4. Keep the fingerprint of every released state version in a test (`StateCodec::describe`, behind the `describe` feature that only `[dev-dependencies]` turn on; see `state_tests.rs`).
5. Compare with the replaced core: `cargo run --release -p libretro-host --example compare_cores -- <our core> <other core> <rom>`.

**Adding a finished core to the apps** (follow `nostyra_lynx` through the tree). Launcher, runner and UI code read the registry and need no change, unless the core has a save file with a new name (step 2) or needs rules of its own on phones (step 6).
1. Registry (`crates/system-catalog`): a `CoreSpec` in `own_core_specs.rs` built on `OWN_CORE`, listed in `CORES` (`core_specs.rs`) and exported in `lib.rs`. Say there where its saves differ from the standard core's (`save_ram_file`, `save_ram_mirror`, `rtc_file`, `memory_cards`, `visible_save_file`). `OWN_CORE` offers a core online, so write `netplay: NetplaySupport::No` until step 7 has shown that it does not desync. Two more things to say there:
   - Controllers: a core that reads sticks or stick clicks that its system's standard core does not gets `analog_sticks` and `extra_pad_actions`. Do not add them to `SystemSpec.pad_actions`: the web edition reads that list and would no longer use the left stick as the D-pad. Settings lists the actions of every core of the system, the runner binds those of the core that plays. `rumble: true` gives the core the controller's motors, on phones the phone's own, if it has one, when no controller has any.
   - A second save file that the core writes itself and that is part of its save states (memory card 2 of `nostyra_psx`): return it from `Machine::save_file` and name it in `visible_save_file`. Resume points then record its CRC (`save_file_crc32` in the sidecar) and Continue warns when it is newer, and phones write it at every checkpoint. Loading a state takes such a file back in time: say so in the user guide.
2. Save files with a new name, also those the core writes itself. Without this there is no backup before a core switch, and phones do not sync the file or refuse to save it:
   - `SAVE_FILES` or `SAVE_ENDINGS` in `crates/ipc-protocol/src/core_switch_plan.rs`;
   - the phone list in `crates/cloud-sync/src/sync_scope.rs` (`excluded_path`); a name that joins it now also needs a `LateName`. Mirrors stay out of it;
   - if the app writes the file: `check_name` or `MIRROR_ENDINGS` in `apps/launcher/src-tauri/src/mobile_save_checkpoint.rs`, and, for systems whose save folder the accounts of a phone share, `is_extra` in `mobile_save_pair.rs`.

   A save of several files is one unit: `memory_stick_save` in `crates/ipc-protocol` says which files belong together, and the copies before a core switch, sync and the web follow it (`nostyra_psp`).

   `save_file_names_are_the_shared_ones` (`apps/runner/src/runner_core_spec.rs`) fails for a new name in the registry. It cannot see a file that a core writes itself and the registry does not name. `pcsx-card2.mcd` of both PlayStation cores is `SECOND_CARD_FILE_NAME`, in `SAVE_FILES`, the phone list and `check_name`.
3. Packages: one line in `scripts/own-cores.txt`. The macOS, Windows, Android, iOS and web builds read it; a test compares it with the registry. The third word `jit` marks a core that has to translate code and draws with the graphics card (`nostyra_gamecube`): it stays out of the iOS build, and for the web `scripts/web-core-glue.mjs` runs wasm-bindgen on it. `desktop` marks a core that only the desktop app has (`nostyra_ps2`).
4. Development builds: the package in `beforeDevCommand` of `apps/launcher/src-tauri/tauri.conf.json` and in `scripts/run-debug.ps1`, and `[profile.dev.package.<crate>]` with `opt-level = 3` in the root `Cargo.toml` (also for a new shared crate), or it is too slow to play. Release builds: `[profile.release.package.<crate>]` with `codegen-units = 1`, if *Starting a core* has not added it.
5. Literal gate: the id in the pattern of `scripts/check-system-literals.sh` and `.ps1`.
   Web: the crate also in `scripts/check-wasm-crates.sh` and `.ps1`. The web edition offers the core by itself, also for a system without an EmulatorJS core (`playsInBrowser` in `own-core-files.ts`). A touch screen (`Machine::HAS_POINTER`) works there without more. Core options do not exist there: the defaults have to suit a browser. Third-party crates of a core come into the notices of the web and the phones by themselves (`scripts/generate-rust-notices.mjs`); a licence that `about.toml` does not accept stops the build. A font or other data inside a core needs its licence in every package, as Noto Sans in `nostyra_psp`.
6. Phones: `ANDROID_OWN_CORES` in `system_groups.rs` (`IOS_OWN_CORES` is the same list today). iOS: the framework in `gen/apple/project.yml`, then `xcodegen generate` ([iOS cores](deployment-guide.md#bundled-ios-cores)). Name the core in both `NOTICE.txt` files. If it needs another picture shape or pad, `PadProfile.kt` and `PadProfile.swift`; if it can rewind there, `mobile_core_rewinds` (not for states of several MB: `nostyra_psx` has none). A core with a switch for its sticks needs `mobile_analog_pad_device`; `mobile_analog_pad_needs_chord` only if it also waits for L3 + R3 (PCSX ReARMed; to our core that chord would be buttons of the game). Options that phones have to set are in `mobile_core_options`. The host frees its copy of the game file after the load (`CoreSpec::copies_game_file`), so a core must have copied what it needs; the kit gives it no way to keep the borrowed file. On Android our own cores stay mapped until the app ends (`stays_mapped` in `mobile_game_session.rs`): Rust registers a function for the end of a thread, and Android would call it after the library is gone. That holds for every core with `CoreSource::Bundled`, so there is nothing to add.
7. Tests that list the cores: `own_core_specs_tests.rs`, `netplay_core_rules_tests.rs`, `hardcore_rules_tests.rs` and the tests in `system_groups.rs`; in the runner `own_cores_real_core_suite_tests.rs`, `cross_core_save_exchange_tests`, `own_cores_netplay_synctest_tests.rs` and `own_cores_achievements_suite_tests.rs`, for a new save file name also `runner_core_spec.rs`; for phones `PadProfileTest.kt`, `PadLayoutsTests.swift`, `OwnCoresTest.kt`, `OwnCoresTests.swift` and `BundledCoreTests.swift`; the framework list in `scripts/test-ios-release-checks.sh`.

   Online play: with `netplay: No` the synctest passes also when the core desyncs. Run it with `NOSTYRA_NETPLAY_SYNCTEST=1` and `--nocapture` and read its lines: every one must say `mismatches=0`. Then remove the `netplay` line from the spec; `own_core_specs_tests.rs` fails until it is gone. A core that desyncs keeps `No`, and that test needs an exception for it.
8. Achievements: if `SYSTEM_RAM` and `SAVE_RAM` do not cover what rcheevos reads (`consoleinfo.c`), the machine needs a `memory_map` with the console's addresses. `nostyra_psx` has one: its scratchpad (0x1F800000, 1 KiB) lies outside main RAM.
9. Docs: the table above; in the user guide the core table, the netplay table and the `core/<core>.toml` list; the core tables and the Linux build command of the deployment guide; `README.md`.

## TypeScript / React (M1+)
- Strict TS, function components, hooks.
- Components < 200 lines; one component per file, kebab-case filenames (`game-cover-card.tsx`).
- Server state via TanStack Query over Tauri commands; no ad-hoc global stores unless needed.
- Tailwind for styling; design tokens in one theme file.
- All interactive elements must be focusable (keyboard now; Big Picture spatial navigation later — deferred, Later).
- Routing: state-based route stack in `src/navigation/` (`navigate` replaces the root for sidebar
  pages, pushes Detail and an entry of What's New; `back`); no router library. Page-level view state that must survive Back
  (Library search/sort/filter/scroll) lives in the navigation provider. The settings route takes
  an optional `category` (`{ page: "settings"; category? }` is the deep link; no URL); the last
  category opened is remembered in `localStorage` via `navigation/settings-category-memory.ts`.
- Images: game art goes through `CoverImage` (tile colour + monogram fallback, `object-fit:
  contain` for covers, lazy + fade) and `assetUrl()`; only backend-provided absolute paths reach
  `convertFileSrc`, never user input.
- Long lists: virtualise (`@tanstack/react-virtual`) with fixed row heights; memoise row items and
  keep callbacks stable.
- Two editions, one UI: components and hooks import only `src/api/*` and `src/backend` (never `@tauri-apps/*` or `backend/tauri|web` directly); edition differences go through `capabilities` flags or `edition`, web-only code paths are guarded so `vite build` (desktop) drops them. The web bundle must not contain `@tauri-apps` (`scripts/check-web-bundle.*`). Files under `public/` (player, gate) are plain classic scripts: no inline scripts or styles (production CSP).
- Web pure helpers covered by `node --test` stay import-free (Node strips types but cannot resolve extension-less imports; pass dependencies in as parameters); `*.test.ts` live next to the code and are excluded from tsc.

## Testing
- Unit tests next to code (`#[cfg(test)]`).
- Integration tests in `crates/*/tests/`. Emulation tests use `test-assets/roms/nostyra-test.{sfc,nes,gb,gbc,gba,gen,sms,gg,sg,z64}` the PlayStation test discs `nostyra-test-psx*.{cue,bin,m3u}` and memory card program `nostyra-test-psx-cards.exe` (written by a Rust test, see README.txt), the Dreamcast test program and discs `nostyra-test-dc*.{elf,gdi,cue,m3u}` and the PSP test program and containers `nostyra-test-psp.{elf,iso,cso}` + `nostyra-test-psp/EBOOT.PBP` (the PSP DVD CHD is built in test code) the DS test ROMs `nostyra-test.nds` + `nostyra-test-save.nds` (the encrypted-dump fixture is built in test code; never Nintendo logo bytes) and the GameCube / Wii test programs `nostyra-test.dol` + `nostyra-test-wii.dol` (GC/Wii disc containers are header-only fixtures built in test code, `disc-image` `test_nintendo_images.rs`), the Atari ROMs `nostyra-test.{a26,a78,o,lnx}` + `nostyra-test-7800.bin` and the PlayStation 2 test program + disc `nostyra-test-ps2.{elf,iso}` (CHD / CSO / ZSO twins built in test code), all self-written, GPLv3, rebuilt reproducibly by Python scripts (see README.txt). Never commercial ROMs, discs or BIOS files in repo. Suites that need a BIOS the project cannot ship (PS2 on PCEE2: no HLE BIOS) gate on an env var pointing at the user's own dump (`NOSTYRA_PS2_BIOS_DIR`, flat folder; `ps2_bios_test_gate.rs` copies only files that parse as a BIOS into the temp data dir) and skip with one note otherwise — they never run in CI.
- Frame-hash smoke test: run N frames headless, assert frame checksum stable.
- One libretro core session at a time per process: in-binary real-core checks run inside one `#[test]` fn per core (`runner_real_core_suite`, `runner_real_core_suite_mesen`, …, `runner_real_core_suite_mupen64plus_next`) under a shared lock; separate test binaries are separate processes. Per-core quirks are explicit (`RunAheadExpectations`), never silently skipped.
- OpenGL tests (M10) go through one gate (`gl_test_gate` in `real_core_session_loader.rs` and `tests/support`, built on `hw_render_gl::probe_gl_context`; keep the two copies equal): without a GL 3.3 context they skip with a note, `NOSTYRA_REQUIRE_GL=1` turns that skip into a failure (Linux CI on Mesa llvmpipe, and the local gate), and `NOSTYRA_FORCE_NO_GL=1` makes the runner's context creation fail and the gates skip, so `cargo test --workspace` simulates a PC without OpenGL (the env hook is read only in debug builds). In-binary GL tests skip on macOS (SDL windows are main-thread only). A core that renders on the GPU also gets a software-renderer variant when it has one (Mupen: Angrylion via `--core-option`; PPSSPP: `ppsspp_backend=none`, plus one GL smoke; tests only), so CI without GL still covers core, saves, input, audio and states. Exception: Dolphin's states crash without a hw context, so its Null-renderer suite (`dolphin_renderer=Null`) covers boot, memory, pad and audio only and every Dolphin state suite is GL-gated (none on Windows / macOS CI). `NOSTYRA_FORCE_NO_GL=refuse` refuses the `SET_HW_RENDER` request itself (for cores that survive a refusal). Process tests that spawn a runner which might hang use `support::output_within` (deadline, kill, clear panic) instead of `output()`.
- Large unit-test modules live in a sibling `*_tests.rs` file (`#[cfg(test)] #[path = "…_tests.rs"] mod tests;`) to keep the code file < 200 lines. A module with children uses `name.rs` + `name/` (not `name/mod.rs`).
- Launcher/runner shared rules get a parity test against the real runner binary (`--print-config`); tests that need a core or the built runner skip with a note when it is missing.
- RetroAchievements tests never touch the network: in-process tests use `FakeTransport` with `RequestDispatch::Inline`; process tests use the debug-only `NOSTYRA_RA_FAKE_SERVER=<dir>` plus `NOSTYRA_OFFLINE=1`. Per-system fake sets live in `test-assets/achievements/` and are regenerated by `generate-fake-sets.py` (CI checks the output is unchanged); a test ROM change that moves its hash must regenerate them. Hardcore paths are tested by passing `hardcore_ui` in-process or `NOSTYRA_RA_HARDCORE_UI=1` for the runner binary, never by flipping the const.
- Consumers of runner stdout (`--print-config`, `--probe-core`, `--ipc`) parse one JSON value starting at `{`: cores print unterminated C stdio text around it.

## Git
- Conventional commits (`feat:`, `fix:`, `docs:`…).
- No ROMs, BIOS, or copyrighted assets committed.
