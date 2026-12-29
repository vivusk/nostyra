# Nostyra

> **Old Worlds. New Ways.**

Free, open-source retro game launcher and libretro frontend. Point it at one ROM folder, organised any way
you like: every file is identified by its content, and moving or renaming a ROM keeps its history and saves.

| System | Nostyra core (default) | Other core | Desktop | Web | Android | iOS |
|---|---|---|:-:|:-:|:-:|:-:|
| SNES | Nostyra SNES | Snes9x | ✅ | ✅ | ✅ | ✅ |
| NES | Nostyra NES | Mesen | ✅ | ✅ | ✅ | ✅ |
| Game Boy / Color | Nostyra GB | mGBA | ✅ | ✅ | ✅ | ✅ |
| Game Boy Advance | Nostyra GBA | mGBA | ✅ | ✅ | ✅ | ✅ |
| Mega Drive / Genesis, Master System, Game Gear, SG-1000 | Nostyra Sega | Genesis Plus GX | ✅ | ✅ | ✅ | ✅ |
| Atari 2600 / 7800 | Nostyra Atari | Stella / ProSystem | ✅ | ✅ | ✅ | ✅ |
| Atari Lynx | Nostyra Lynx | Handy | ✅ | ✅ | ✅ | ✅ |
| PlayStation | Nostyra PS1 | PCSX ReARMed | ✅ | ✅ | ✅ | ✅ |
| Nintendo 64 | Nostyra N64 | Mupen64Plus-Next (OpenGL) | ✅ | ✅ ¹ | ✅ ¹ | ✅ ¹ |
| Nintendo DS | Nostyra DS | melonDS DS | ✅ | ✅ ¹ | ✅ ¹ | ✅ ¹ |
| PSP | Nostyra PSP ² | PPSSPP (OpenGL) | ✅ | ✅ ¹ | ✅ ¹ | ✅ ¹ |
| Dreamcast | Nostyra Dreamcast | Flycast (OpenGL) | ✅ | ✅ ¹ | ✅ ¹ | ✅ ¹ |
| GameCube | Nostyra GameCube ³ | Dolphin (OpenGL) | ✅ | ✅ ¹ | ✅ ¹ | ✅ ¹ |
| Wii | Nostyra GameCube ³ | Dolphin (OpenGL) | ✅ | ✅ ¹ | ✅ ¹ | ✅ ¹ |
| PlayStation 2 | Nostyra PS2 ³ | PCEE2 / PCSX2 (OpenGL, your own BIOS) | ✅ | ✅ ¹ | ✅ ¹ | ✅ ¹ |

¹ On Nostyra's own core, the only one there.
² Encrypted games do not start, and encrypted saves cannot be read ([limits](docs/user-guide.md#nostyra-psp-experimental)).
³ Needs a graphics card with Vulkan, Direct3D 12 or Metal, on the web a browser with WebGPU. Wii discs must be decrypted
already. On iPhone and iPad only light games of these systems can reach full speed.

Games play on Nostyra's own cores by default. They are written in Rust, need no BIOS files, and their save states work
the same on every platform. They are still experimental: if a game does not run on one, choose the other core
([how to choose](docs/user-guide.md#choosing-an-emulator-core-experimental)).

Android and iOS bundle ARM64 builds of the other cores from the same source revisions; the web edition has those of
EmulatorJS.
Save states of SNES and Sega games use the desktop format on these, too. See the
[Android core list](apps/launcher/src-tauri/gen/android/app/cores/NOTICE.txt) and
[iOS core list](apps/launcher/src-tauri/ios-cores/NOTICE.txt).

**Features:** save states with thumbnails and a resume point, rewind, fast-forward, run-ahead, CRT / LCD
shaders, soft patches (IPS / UPS / BPS), RetroAchievements (softcore), online co-op with rollback for up to
4 players, and cloud saves through Google Drive or a synced folder.

## Get Nostyra

- **Windows (x64):** download the installer (`Nostyra-<version>-windows-x64-setup.exe`, for your user account, no
  administrator rights needed) or the portable ZIP (`Nostyra-<version>-windows-x64-portable.zip`, unzip and run) from
  [GitHub Releases](https://github.com/vivusk/nostyra/releases) only. With either one Windows may show "Windows
  protected your PC", because Nostyra is not code-signed yet: click **More info → Run anyway**.
  [How to install](docs/user-guide.md#install-windows).
- **macOS:** download the signed DMG from [GitHub Releases](https://github.com/vivusk/nostyra/releases) only.
- **Latest desktop version:** [v0.8.0 release notes](docs/release-notes-v0.8.0.md).
- **Web:** [nostyra.com/play](https://nostyra.com/play) in desktop Chrome or Edge. Nothing is uploaded.
- **Android (beta, ARM64, Android 10+):** in closed testing on Google Play. Meanwhile, install the test APK from
  [GitHub Releases](https://github.com/vivusk/nostyra/releases) (see its release notes before switching to the Play
  version later) or [build it yourself](docs/deployment-guide.md#android-development-build). [Google Drive sync](docs/deployment-guide.md#android-save-sync) can include SNES and Sega save slots 0–9 and those of Nostyra's own cores.
- **iOS (iPhone and iPad, iOS 16+):** install from the
  [App Store](https://apps.apple.com/app/nostyra/id6849864456) (free, no ads or in-app purchases),
  or [build it yourself](docs/deployment-guide.md#ios-development-build). [iOS save sync](docs/deployment-guide.md#ios-save-sync)
  supports Google Drive and Local folders (such as iCloud Drive) and includes SNES and Sega save slots 0–9 and those of Nostyra's own cores.

Nostyra never includes games or BIOS files: use games you own and a BIOS dumped from your own console.

## Documentation

- [User guide](docs/user-guide.md): install and updates, cloud saves, web edition, ROM folder, controls,
  settings, RetroAchievements, online co-op, notes for each system, logs and bug reports.
- [Building and releasing](docs/deployment-guide.md): build from source, Android, releases, web edition,
  netplay server.
- [Codebase summary](docs/codebase-summary.md), [architecture](docs/system-architecture.md),
  [product overview](docs/project-overview-pdr.md), [roadmap](docs/development-roadmap.md),
  [changelog](docs/project-changelog.md).

Quick build (the other cores are downloaded into `./cores/` by `scripts/fetch-*-core.sh` / `.ps1`):

```sh
cargo build --workspace && cargo test --workspace
cd apps/launcher && npm ci && npm run tauri dev
```

## Legal

Nostyra is licensed under GPL-3.0-or-later with two extra permissions (see [LICENSE](LICENSE)): it may be
shipped with, and load through the libretro API, cores whose licences are not GPL-3-compatible (Snes9x,
Genesis Plus GX, ProSystem) as long as each core's own terms are met, and it may be shipped through app
stores such as Google Play and the Apple App Store. Snes9x and Genesis Plus GX forbid commercial use, so every
Nostyra edition stays free: no price, ads, in-app purchases or paid tiers.

- **Cores:** Nostyra's own cores (GPL-3.0-or-later) come with every edition. The desktop app downloads
  all other cores from the libretro buildbot on first use; Android and iOS bundle ARM64 builds of them
  ([Android sources and licences](apps/launcher/src-tauri/gen/android/app/cores/NOTICE.txt),
  [iOS sources and licences](apps/launcher/src-tauri/ios-cores/NOTICE.txt)). Licences: Snes9x and
  Genesis Plus GX non-commercial; Mesen, melonDS DS, PCEE2 GPL-3.0(-or-later); PCSX ReARMed, Mupen64Plus-Next,
  Flycast, PPSSPP, Dolphin, Stella GPL-2.0-or-later; ProSystem GPL-2.0; mGBA MPL-2.0; Handy zlib. PPSSPP's and
  Dolphin's system files come from the buildbot with the core and are never bundled.
- **Game data:** No-Intro and Redump DATs and `metadat` files from
  [libretro-database](https://github.com/libretro/libretro-database) (CC-BY-SA-4.0), bundled in
  `third-party/libretro-database/` (the PlayStation metadat has its long `description` lines removed). Cover
  art from [libretro-thumbnails](https://github.com/libretro-thumbnails/libretro-thumbnails), downloaded per
  game at runtime, never bundled.
- **Shaders:** `crt-easymode` (GPL), `crt-geom`, `zfast-lcd` (GPL-2.0-or-later) and `crt-lottes` (public
  domain) from [libretro/slang-shaders](https://github.com/libretro/slang-shaders), unmodified in
  `third-party/slang-shaders/`, run through [librashader](https://github.com/SnowflakePowered/librashader)
  (used under MPL-2.0).
- **Achievements:** [rcheevos](https://github.com/RetroAchievements/rcheevos) v12.5.0 (MIT), vendored in
  `third-party/rcheevos/`; overlay text in Noto Sans (SIL OFL-1.1, Copyright 2022 The Noto Project Authors)
  from `assets/fonts/`, rasterized by fontdue. The PSP and GameCube cores draw letters with the same font, and
  Japanese ones with a modified version of Noto Sans JP (SIL OFL-1.1, © 2014-2021 Adobe). Achievement data and badges come from
  [RetroAchievements](https://retroachievements.org) at runtime.
- **ATRAC3+ sound** in the PSP core: the decoder of [FFmpeg](https://ffmpeg.org) n8.0, ported to Rust in
  `crates/nostyra-psp/src/atrac3plus` (LGPL-2.1-or-later, Copyright 2006-2013 Maxim Poliakovski, 2006-2008 Benjamin
  Larsson).
- **Online co-op:** [GGRS](https://github.com/gschup/ggrs), [matchbox](https://github.com/johanhelsing/matchbox)
  and [webrtc-rs](https://github.com/webrtc-rs/webrtc) (MIT OR Apache-2.0); the server side uses
  [coturn](https://github.com/coturn/coturn) (BSD-3-Clause), never shipped.
- Every Rust crate's notice is in `THIRD-PARTY-RUST.txt` of the release: in `licenses\` of the Windows zip and in
  `Nostyra.app/Contents/Resources/licenses` on macOS (right-click the app → Show Package Contents). On Android and iOS it
  is under **Settings → App → About → Open-source licences**.

Network use is optional: everything but downloads, achievements, cloud saves and online co-op works offline.
`NOSTYRA_OFFLINE=1` disables all launcher downloads.

## Privacy

RetroAchievements is optional and off until you log in (Settings → RetroAchievements).
Your password is sent once to retroachievements.org to get a login token and is never
stored. On desktop, the username and token are saved **unencrypted** in
`<data folder>/achievements/credentials.json`: anyone who can read files of your PC account
can read the token (it is not your password and can be revoked by changing your RA
password). On iOS, the username and token are stored in the device Keychain
(`ThisDeviceOnly`: excluded from iCloud Keychain sync and device backups), and the offline
answer cache is encrypted with a separate Keychain key (AES-GCM); no `credentials.json` is
written. On Android, the username, token, and offline answer cache are encrypted with a
device-bound Android Keystore key. Log out deletes the stored login and the account's cache. The launcher hands the token to the game runner through
environment variables (not the command line). While logged in, the runner sends your
unlocks, leaderboard entries and rich presence to RetroAchievements; unlocks earned offline
wait in `<data folder>/achievements/pending/` and are sent the next time you play or start the
launcher. Games played online keep the last server answers (login, achievement set, unlock list) in
`<data folder>/achievements/offline-cache/<user>/` so they work offline; the cached login answer holds the
token, so the folder is just as sensitive as `credentials.json`. It is deleted on Log out, when RA rejects
the token, and when you log in as another account. To find the game's achievement set the runner sends the game's RetroAchievements hash
(an MD5 of the game data, never the file itself) and a user agent naming Nostyra, the core and
rcheevos versions. Per-game achievement lists and badges are cached in `<data folder>/achievements/games/`
and `<data folder>/cache/achievement-badges/`. Nothing else is sent.

The desktop launcher checks for a new release: on by default, at most once a day at start (plus whenever you
click **Settings → Updates → Check now**), it sends one request to
`https://api.github.com/repos/vivusk/nostyra/releases/latest` with the user agent `Nostyra/<version>` and no
identifiers, ROM, library or account data. The answer is kept in the local library database (settings keys
`update_check_enabled`, `update_check_last_at`, `update_check_etag`, `update_check_latest`,
`update_skipped_version`). Untick **Settings → Updates → Check for updates at startup** to stop the automatic
check (Check now still asks when clicked), or set `NOSTYRA_OFFLINE=1` to stop every request. The update check sends nothing else.

Cloud saves have no Nostyra server. With **Google Drive** (only while signed in) the browser signs in at
`accounts.google.com` (on iOS, via `ASWebAuthenticationSession` with PKCE), then Nostyra uses `oauth2.googleapis.com` and `www.googleapis.com` to move the save files and
file lists of your games and reads your account name / email once to show who is signed in; on desktop the sign-in is kept in
`<data folder>/cloud/refresh-token.bin` (encrypted with Windows DPAPI on Windows); on iOS the refresh token is stored in the device Keychain (`AfterFirstUnlockThisDeviceOnly`, excluded from iCloud Keychain sync and device backups) with no token file in the app container; **Sign out** deletes the stored token from this device.
To disconnect all devices, remove Nostyra's access in Google Account → Security → Third-party apps & services. A **Local folder** contacts no server: Nostyra copies files between `<data folder>` and the
folder you chose (via a security-scoped bookmark on iOS, e.g. iCloud Drive or On My iPhone), and your own sync app moves them. `<data folder>/cloud/` holds the sync state (last-synced file lists,
backups, a random device id and your device name, which your other devices show in the conflict dialog).

Online co-op (netplay, desktop only, nothing happens until you pick **Play online**):
- **Everyone in the room — players and spectators — may learn your IP address.** The PCs connect to each
  other directly (peer to peer, every PC with every other PC), so each one sees the others' addresses.
  Only play with people you are fine sharing your IP address with.
- **Settings → Netplay → Prefer relay (best effort)** puts the relay server first in the connection list,
  but the PCs **still connect directly whenever a direct path works**: it does **not** hide your IP address from the others.
- The Nostyra netplay server (`netplay.nostyra.com`, or the server you set under Advanced) sees your IP
  address, the nickname you chose, the room code, and the game's SHA-1 hash, title, system and core id /
  version (so the others know which game to load). It never receives ROM files, saves or save states, and it
  keeps nothing after the room closes (rooms live in memory; its logs hold only a short hash of the room id,
  never codes, tokens or IP addresses). The relay server (coturn on the same machine) sees the IP addresses of
  the connections it relays.
- What travels between the PCs: button presses every frame, the host's save data (SRAM, cartridge clock) and
  a save state of the moment the game starts, nicknames and pings. Guests never write the host's save data to
  disk.
- Nostyra's own logs and bug reports never contain the room code, room tokens, relay passwords or the others'
  IP addresses (the network libraries' own logs, which print addresses, are switched off).

Logs stay on your PC: `<data folder>/logs/` holds the launcher and game logs. They contain file paths
(ROM, core and data folder paths, which may include your Windows user name) but never your RetroAchievements
password or token. Nothing is uploaded automatically: a bug report is a zip you create and attach yourself
(see [Logs and bug reports](docs/user-guide.md#logs-and-bug-reports)).

Nostyra Online (web edition) reads your ROM and Data folders in the browser only; it uploads nothing and has
no account. Its only network requests besides the site's own files are cover art and the cover index from
GitHub (`raw.githubusercontent.com`, `api.github.com`), the same cover-art sources as the desktop. It does not
check for updates (the site always serves the deployed version).
