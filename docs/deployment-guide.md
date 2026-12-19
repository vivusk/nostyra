# Deployment guide — releases

## Android development build

The Android prototype targets ARM64 devices on Android 10 or later. Install Node.js,
the pinned Rust toolchain with `rustup target add aarch64-linux-android`, Android
SDK platform 37, NDK 28.2.13676358 and JDK 21. Set `ANDROID_HOME`, `NDK_HOME`,
`JAVA_HOME` and `CMAKE_TOOLCHAIN_FILE` to the NDK's
`build/cmake/android.toolchain.cmake`. From `apps/launcher`, run `npm ci`, then
`npm run tauri -- android build --apk --target aarch64 --debug`. Install the
result from `src-tauri/gen/android/app/build/outputs/apk/universal/debug/` with
`adb install -r` on an ARM64 device.

The debug APK uses a debug signing key. Before testing Drive, register the SHA-1
of the APK you install and application ID `com.nostyra.launcher` as an Android
OAuth client in the desktop app's Google Cloud project. Store the beta signing
key outside the repository. For a signed beta build, set
`NOSTYRA_ANDROID_KEYSTORE` to the absolute path of the keystore and set
`NOSTYRA_ANDROID_KEYSTORE_PASSWORD`, `NOSTYRA_ANDROID_KEY_ALIAS`, and
`NOSTYRA_ANDROID_KEY_PASSWORD` in the build environment. Run
`npm run tauri -- android build --apk --target aarch64` from `apps/launcher`.
All four values are required together; keep them out of the repository and build
logs. The pinned core archives and their source revisions are listed in
`apps/launcher/src-tauri/gen/android/app/cores/NOTICE.txt`.

For Google Play, run `scripts/build-android-release.sh`: it creates the upload key on the
first run (outside the repository, see the script header), builds the signed AAB and APK
and copies them to `dist/`. The Play version code is set by hand in
`apps/launcher/src-tauri/tauri.android.conf.json` (`bundle.android.versionCode`, started at 1):
raise it by 1 before every upload, since Play rejects a code it has already seen. The script also
writes `dist/Nostyra-<version>-android-arm64-native-debug-symbols.zip`; upload it for each new
version in Play Console (App bundle explorer → the version → Downloads → Native debug symbols)
so native crashes and ANRs show function names. The manual equivalent is the upload keystore plus
`npm run tauri -- android build --aab --target aarch64 --ci`. Publish the matching
source tag with the core notices, patches and build instructions for that bundle.
The **Release** workflow builds the same bundle as its `android` artifact
(`Nostyra-<version>-android-arm64.aab`) when the `ANDROID_UPLOAD_KEYSTORE_BASE64`,
`ANDROID_UPLOAD_KEYSTORE_PASSWORD`, `ANDROID_UPLOAD_KEY_ALIAS` and
`ANDROID_UPLOAD_KEY_PASSWORD` secrets are set; upload it in Play Console by hand.
Play App Signing re-signs the app with Google's key, so Drive sign-in on a Play
install needs its own Android OAuth client with the SHA-1 of the **app signing**
key (Play Console → Test and release → App integrity), not the upload key.
The store listing links the privacy policy at `https://nostyra.com/privacy/`.

### Playing on Android

The Android beta supports 13 systems with cores bundled in the ARM64 APK.

| Core | Systems | ROM files |
| --- | --- | --- |
| Mesen | NES | `.nes` |
| Snes9x | SNES | `.sfc`, `.smc` |
| mGBA | Game Boy, Game Boy Color, Game Boy Advance | `.gb`, `.gbc`, `.gba` |
| Genesis Plus GX | Mega Drive / Genesis, Master System, Game Gear, SG-1000 | `.md`, `.gen`, `.smd`, `.bin`, `.sms`, `.gg`, `.sg` |
| Stella, ProSystem | Atari 2600, Atari 7800 | `.a26`, `.a78`, DAT-matched Atari `.bin` |
| Handy | Atari Lynx | `.lnx`, `.lyx`, BS93 `.o` / `.bll` |
| PCSX ReARMed | PlayStation | `.cue` with same-folder `.bin` tracks, single `.bin`, `.iso`, `.chd`, `.pbp` |

For PlayStation games with CD audio, keep the original `.cue` and all its
tracks together or use a single `.chd`. The app temporarily copies disc data
into its cache for scanning and play, so allow free space for a copy of the largest
disc. PlayStation defaults to a digital pad with L1/R1 and L2/R2. Tap the portrait **ANALOG** chip or
choose **Analog pad** in the in-game menu to enable the two touch sticks for this session.
Tap either stick briefly to press L3 or R3. PlayStation supports memory cards
and local save states. The core has a built-in HLE BIOS. An optional BIOS dump
from your own console may improve game compatibility. Android supports single-disc
launches. The integrated disc picker and multi-disc
`.m3u` launches are available in the desktop app.

Select or rescan the ROM folder in Settings. Portrait places the game above
the toolbar and touch controls. Landscape places controls on either side of the
game. SNES and PlayStation display in 4:3. Other systems keep their original
aspect ratio within the 4:3 game area.

Open **Menu** to pause, resume, save, load, change the active slot, change game
speed, or exit. The portrait toolbar also has **Quick save** and **Quick load**
for the active slot.

SNES and Sega use the same cores as desktop, Snes9x and Genesis Plus GX. Both platforms
can load each other's slots 0–9 when the state formats match. Each slot consists of
`slotN.state` and `slotN.json` in `saves/<system>/<rom key> [ID8]/`. These slots are shared
across Google accounts on the device. Android saves a resume point on clean exit by default. The next Play offers Continue or
Start fresh according to the resume setting. Android creates local previews for numbered slots and resume points.
Load from the in-game menu. Other systems have five device-local slots.

Before upgrading from a beta, save in the game's own menu. Android warns once per game
when it finds old SNES or Sega beta states (including Supafaust, bsnes, BlastEm and
Gearsystem). These states cannot be loaded. In-game saves remain available. SRAM and
`rtc.bin` use the desktop formats. Older BlastEm SRAM may have a different layout.
Android backs up existing Mega Drive SRAM once beside the save as
`save.srm.before-import-blastem` (with an account suffix for Drive users), without converting it.

A desktop state made with a different Genesis Plus GX FM sound engine may load incorrectly
on Android. In-progress RetroAchievements tracking does not transfer between platforms.
Unlocked achievements stay unlocked. See **Settings → About** for core licences.

In SNES portrait mode, hold **Rewind** to step back through recent play at twice
normal speed with audio muted. Release to resume from that point. The picture
holds when you reach the oldest capture. Android records up to 32 MiB of history
while playing at 1x and clears it when you load a save state. RetroAchievements
softcore treats each rewind step as a state load and resets achievement tracking.

Open **Menu → Game speed** to choose 0.5x, 1x, 2x, 5x, or 10x. Tap **»** to
toggle unlimited fast-forward. Hold it to fast-forward temporarily, then release
to restore the previous speed. Audio plays at 1x.
The highest speeds depend on the core, the game and the device.

Android applies cartridge ROM patches from the selected folder at launch. Keep
the patches beside their ROM with the same base name. Android follows the same
[patch order as desktop](user-guide.md#playing), including numbered patches such
as `.ips1`. Patching uses a temporary copy and keeps the original game's saves.
RetroAchievements checks the patched ROM first. If the service does not
recognise it and the original-ROM fallback is enabled in Settings, Android
tries the original ROM's achievement set in softcore mode.

### Android save sync

Google Drive sync covers all systems playable in the app. On Android, it syncs
in-game saves, cartridge clocks, Lynx EEPROM and PlayStation memory cards.
Google Drive automatically syncs numbered slots 0–9 for Snes9x
and Genesis Plus GX. Local slots are shared across Google accounts.
Android excludes resume points, web states and states for other cores. Save-state thumbnails stay local on Android and desktop.
Android currently keeps saves in private storage, so third-party folder sync apps
cannot access them. [Android Local folder sync](development-roadmap.md#android-local-folder-sync)
is under consideration. Google Drive sync requires Google Play
services and a registered Android OAuth client in the same Google Cloud project
as the desktop client. To switch devices, exit the game, wait
for cloud sync to complete, and check for errors or conflicts before opening
the game on the other device. Drive interoperability with released desktop
clients is still being verified.

Nostyra ships as a Windows x64 portable zip on GitHub Releases: <https://github.com/vivusk/nostyra/releases>.


### Keeping shared cores in step

Desktop fetches nightly cores. Android pins revisions in the
[core notices](../apps/launcher/src-tauri/gen/android/app/cores/NOTICE.txt).
Snes9x reads older snapshots and refuses newer ones. Genesis Plus GX can accept an
incompatible state of the same fixed length. The desktop test loads the Android
fixture and checks the test ROM's frame counter to detect layout changes.

Run `cargo test -p nostyra-runner` with the desktop cores installed.

- **older than the Android core** — run `scripts/fetch-snes9x-core.sh` and retest.
- **snapshot version changed** or **state layout changed** — rebuild the affected Android
  core following the notices, update the revision and binary hash there and the ZIP hash
  in `coreArchives` in the app's `build.gradle.kts`. Regenerate the
  [Snes9x](../test-assets/states/snes9x/README.txt) or
  [Genesis Plus GX](../test-assets/states/genesis_plus_gx/README.txt) fixtures.
  Rerun the desktop tests and Android instrumentation before releasing the updated APK.

## Building from source

### Build requirements

Requirements: Rust (version pinned in `rust-toolchain.toml`, installed
automatically by rustup), CMake on PATH (SDL3 is built from source; on Windows the
cmake bundled with Visual Studio works via the `CMAKE` env var), Python 3 (only to
rebuild the test ROM).
Linux also needs: `libudev-dev libasound2-dev libpulse-dev libpipewire-0.3-dev
libxkbcommon-dev libwayland-dev` and X11 dev packages.

```sh
# Fetch the libretro cores into ./cores/ (snes9x = SNES, mesen = NES, mgba = GB/GBC/GBA,
# pcsx_rearmed = PlayStation, genesis_plus_gx = Mega Drive/Master System/Game Gear/SG-1000,
# mupen64plus_next = Nintendo 64, flycast = Dreamcast, ppsspp = PSP + its system files in cores/PPSSPP/,
# melondsds = Nintendo DS, dolphin = GameCube + Wii + its system files in cores/dolphin-emu/,
# stella = Atari 2600, prosystem = Atari 7800, handy = Atari Lynx, pcee2 = PlayStation 2 (PCSX2; no BIOS
# is fetched — PS2 games need your own dump, see the PlayStation 2 section). fetch-lrps2-core.* fetches the
# ParaLLEl PS2 core for evaluation only; Nostyra does not use it.)
./scripts/fetch-snes9x-core.sh          # Linux / macOS / Git Bash
./scripts/fetch-mesen-core.sh
./scripts/fetch-mgba-core.sh
./scripts/fetch-pcsx-rearmed-core.sh
./scripts/fetch-genesis-plus-gx-core.sh
./scripts/fetch-mupen64plus-next-core.sh
./scripts/fetch-flycast-core.sh
./scripts/fetch-ppsspp-core.sh
./scripts/fetch-melondsds-core.sh
./scripts/fetch-dolphin-core.sh
./scripts/fetch-stella-core.sh
./scripts/fetch-prosystem-core.sh
./scripts/fetch-handy-core.sh
./scripts/fetch-pcee2-core.sh
.\scripts\fetch-snes9x-core.ps1         # Windows PowerShell
.\scripts\fetch-mesen-core.ps1
.\scripts\fetch-mgba-core.ps1
.\scripts\fetch-pcsx-rearmed-core.ps1
.\scripts\fetch-genesis-plus-gx-core.ps1
.\scripts\fetch-mupen64plus-next-core.ps1
.\scripts\fetch-flycast-core.ps1
.\scripts\fetch-ppsspp-core.ps1
.\scripts\fetch-melondsds-core.ps1
.\scripts\fetch-dolphin-core.ps1
.\scripts\fetch-stella-core.ps1
.\scripts\fetch-prosystem-core.ps1
.\scripts\fetch-handy-core.ps1
.\scripts\fetch-pcee2-core.ps1

cargo build --workspace
cargo test --workspace
cargo test -p artwork-cache -- --ignored   # optional: one real thumbnail download
```

### Release (GitHub Actions)

Bump the version and add `docs/release-notes-v<version>.md` on `dev`, push, then run
Actions → **Release** (`.github/workflows/release.yml`) with the version and a headline. It
commits `dev`'s tree on `main`, tags `v<version>`, builds the portable zip below and the
signed + notarized macOS DMG (`scripts/release-macos.sh`), and publishes the GitHub Release with
both files. Secrets: `MAC_CERT_P12_BASE64`, `MAC_CERT_PASSWORD`, `APPLE_ID`,
`APPLE_APP_PASSWORD`, `APPLE_TEAM_ID`, optionally `NOSTYRA_GOOGLE_CLIENT_ID` /
`NOSTYRA_GOOGLE_CLIENT_SECRET`.

### Portable build (Windows, no installer)

```powershell
.\scripts\build-portable.ps1               # -SkipBuild reuses target\release\*.exe
```

Writes `dist\Nostyra-<version>-windows-x64-portable.zip`: `Nostyra.exe`,
`nostyra-runner.exe`, the Visual C++ runtime DLLs the runner needs (copied app-local
from `System32`), `libretro-database\`, `shaders\`, `licenses\` (Nostyra's GPL-3.0, the rcheevos MIT
licence, the Noto Sans OFL-1.1 text, the libretro-database `LICENSE` / `SOURCE.txt` and slang-shaders
`SOURCE.txt`, plus generated notices: `THIRD-PARTY-RUST.txt` from [cargo-about](https://github.com/EmbarkStudios/cargo-about)
0.9.2 with `about.toml` / `about.hbs`, `THIRD-PARTY-NATIVE.txt` from `scripts/generate-native-notices.ps1` (SDL3,
glslang, SPIRV-Cross, SQLite, VC++ runtime) and `THIRD-PARTY-NPM.txt` from `scripts/generate-npm-notices.mjs`),
`RELEASE-NOTES.md` (copied from `docs/release-notes-v<version>.md`, which must exist) and `portable.txt`.
Needs `cargo install cargo-about --version 0.9.2 --locked --features cli`, Node.js and `npm ci` in
`apps/launcher`. Users unzip
and run `Nostyra.exe`. The `portable.txt` marker keeps everything in the folder: data in
`data\` beside the exe (Settings → Data folder can still move it; that choice is stored
beside the exe, never in `%APPDATA%`). Cores download on first Play as usual. Needs the
Microsoft Edge WebView2 Runtime (built into Windows 11 and updated Windows 10); without
it the launcher shows a message box with the download link instead of closing silently.

### Launcher (Tauri 2 + React)

Also requires Node.js LTS (npm). Linux additionally needs `libwebkit2gtk-4.1-dev
librsvg2-dev libxdo-dev libssl-dev`.

```sh
cd apps/launcher
npm ci && npm run build   # once, and after UI changes, before cargo builds the launcher
npm run tauri dev         # dev window with hot reload (also builds nostyra-runner)
npm run typecheck
```

Workspace cargo commands (`cargo clippy/test --workspace`) work without npm: the
launcher's `build.rs` creates an empty `apps/launcher/dist/` when missing.
The launcher looks for `nostyra-runner` next to its own executable; override with
the `NOSTYRA_RUNNER` env var.

Dev only: in a debug build, run `window.__TAURI_INTERNALS__.invoke("seed_fake_library", { count: 1000 })`
in the devtools console to insert fake games (capped at 5 000, re-runnable). Remove the
`seed-library` folder in Settings to clean up. Release builds return an error.

## Branch model
- **`dev`** — all daily work (local only, never pushed). Full commit history lives here.
- **`main`** — one commit per release, pushed to GitHub together with the release tag (`v<major>.<minor>.<patch>`). Each release commit has exactly dev's tree at release time and the previous release as parent (the first release, v0.1.0, has none).
- Other local branches (`spike/*`, `hd-remaster`) are never pushed.
- CI (`.github/workflows/ci.yml`) runs on pushes to `main` and on pull requests.
- A pull request on GitHub targets `main`; bring its change into `dev` by hand (cherry-pick / re-apply), then it ships with the next release.

## Releasing a version
1. On `dev`, bump the version in all three places (RetroAchievements requires an increasing numeric version in the User-Agent, built from `CARGO_PKG_VERSION`):
   - `Cargo.toml` → `[workspace.package] version`
   - `apps/launcher/src-tauri/tauri.conf.json` → `version`
   - `apps/launcher/package.json` → `version`
2. Write `docs/release-notes-v<version>.md` (features, systems Stable/Experimental, known limitations, privacy, reporting bugs) and add a `docs/project-changelog.md` entry. Commit on `dev`.
3. Run the gates (fmt, clippy `-D warnings`, workspace tests, `npm run typecheck` + `npm run build`).
4. `powershell -File scripts/release.ps1 <version>` — checks the branch, a clean tree, the three versions and the release notes; creates the release commit on `main` with `git commit-tree` (never conflicts; deletions carry over) and the annotated tag `v<version>`. It never pushes.
5. Build the zip: `powershell -File scripts/build-portable.ps1` (needs `cargo-about` installed and `npm ci` in `apps/launcher`; `dev` has the same tree as the release commit, so the zip matches the tagged source as GPL-3.0 requires). The Google Drive OAuth client (`NOSTYRA_GOOGLE_CLIENT_ID` / `NOSTYRA_GOOGLE_CLIENT_SECRET`, a Google "Desktop app" client of the published Nostyra project, scope `drive.file`) must be in the user environment: the script embeds it at build time and warns when it is missing (that build then has no Google Drive); check with `Select-String -Path target
elease
ostyra-launcher.exe -Pattern apps.googleusercontent.com -SimpleMatch -Quiet` style search of the exe. Never commit the client secret (GitHub push protection flags `GOCSPX-`).
6. Push only main and the tag: `git push origin main v<version>`.
7. GitHub → Releases → Draft a new release → tag `v<version>`, paste the release notes, attach `dist/Nostyra-<version>-windows-x64-portable.zip`, publish.

## If something went wrong before pushing
The release commit and tag exist only locally until step 6: delete the tag (`git tag -d v<version>`) and move `main` back (`git update-ref refs/heads/main <previous release commit>`), fix on `dev`, run the script again.

## Web edition (nostyra.com/play)
The web edition is a static build deployed by hand into the **separate nostyra.com website
project on Vercel** — never by Git-triggered builds or GitHub Actions.
1. Release first (above) so the tag `v<version>` holds this source: the web licences page links
   `https://github.com/vivusk/nostyra/tree/v<version>` (GPL-3.0). The build warns when it does not.
2. `powershell -File scripts/build-web.ps1` (or `bash scripts/build-web.sh`; needs wasm-pack
   0.15.0, cargo-about 0.9.2, `npm ci` in `apps/launcher`, network for the first EmulatorJS
   fetch) → `dist/nostyra-web-<version>/` + `.zip`, size per part printed.
3. Optional local check under the production headers: `cd apps/launcher && npx vite preview
   --mode web --port 4174 --strictPort` → `http://localhost:4174/play/`.
4. Hand the package to whoever works in the website repo: its `DEPLOY.md`
   ([web-edition-deploy-guide.md](web-edition-deploy-guide.md)) says where `play/` goes, how to
   merge `vercel.headers.json`, what must not happen (SPA fallback over `/play`, rebuilding or
   minifying the files, CI) and the post-deploy `curl` + browser checklist.

## Netplay server
Online co-op (M20) needs one small self-hosted service: the signaling server (`apps/netplay-server`)
plus coturn (STUN / TURN), deployed with Docker on the VPS that already serves other sites through
nginx. The desktop app defaults to `wss://netplay.nostyra.com` (`NETPLAY_DEFAULT_SERVER_URL`; a build
can override it with the build-time env `NOSTYRA_NETPLAY_SERVER`, a user under Settings → Netplay →
Advanced). Files: `deploy/netplay-server/` (its `README.md` is the short version of this section);
first-time VPS preparation (Docker, DNS, firewall, certbot placeholder vhost) is the plan's
`vps-prep-guide.md` (local, under `plans/`). It is never part of the portable zip and has nothing
to do with the release flow above.

### What runs where
| Piece | Where | Ports |
|---|---|---|
| `netplay-server` (container `nostyra/netplay-server:local`, built from the repo) | host loopback `127.0.0.1:3536` only | none public |
| nginx (already on the VPS) | vhost `netplay.nostyra.com`, certbot TLS, proxies REST + WebSocket to 3536 | 80 / 443 (already open) |
| coturn (`coturn/coturn:4.6.3`, `network_mode: host`) | STUN + TURN, plain (no TURNS in v1) | **3478/udp + 3478/tcp**, relay **49160–49400/udp** |

Do **not** open 3536 (loopback only) or 5349 (no TURNS). WebRTC data is DTLS-encrypted end to end
whether relayed or not.

### First deploy
```bash
# DNS: A (and AAAA if the VPS has IPv6) record netplay.nostyra.com -> VPS
sudo ufw allow 3478/tcp && sudo ufw allow 3478/udp && sudo ufw allow 49160:49400/udp
sudo ss -lunp | grep -E ':3478|:49[1-4][0-9]{2}'   # must print nothing before coturn starts
git clone https://github.com/vivusk/nostyra.git ~/nostyra   # build context = repo root
cd ~/nostyra/deploy/netplay-server
cp .env.example .env && chmod 600 .env
openssl rand -base64 48   # -> NETPLAY_SERVER_SECRET
openssl rand -base64 48   # -> TURN_SECRET
nano .env                 # paste both; TURN_RELAY_IP=<interface IP>[,<IPv6>]; TURN_EXTERNAL_IP=<public> only behind 1:1 NAT
docker compose up -d --build
docker compose ps         # netplay-server "healthy", coturn "running"
curl -s 127.0.0.1:3536/healthz   # -> ok
# TLS + vhost (see the header of nginx-netplay.conf.example):
sudo certbot certonly --nginx -d netplay.nostyra.com
sudo cp nginx-netplay.conf.example /etc/nginx/sites-available/netplay.nostyra.com
sudo ln -s /etc/nginx/sites-available/netplay.nostyra.com /etc/nginx/sites-enabled/
sudo nginx -t && sudo systemctl reload nginx
# check (from any machine with curl; turnutils_uclient for the TURN part):
sh ~/nostyra/scripts/netplay-server-smoke.sh https://netplay.nostyra.com
NETPLAY_SMOKE_TURN=1 sh ~/nostyra/scripts/netplay-server-smoke.sh https://netplay.nostyra.com
```
If the other vhosts are IPv4 only, drop the two `listen [::]:…` lines of the snippet. After the
deploy, open the other sites once to make sure they still serve. Until a release carries
`deploy/netplay-server/` on `main`, copy the repo to the VPS instead of cloning.

### Environment (`.env`, git-ignored, never committed)
| Variable | Default | Meaning |
|---|---|---|
| `NETPLAY_SERVER_SECRET` | required, ≥ 32 bytes | HMAC key of room tokens (30 min TTL) |
| `TURN_SECRET` | required, ≥ 16 bytes | coturn `static-auth-secret`; minted TURN credentials live 2 h |
| `TURN_HOST` / `PUBLIC_HOST` | `netplay.nostyra.com` | host in the `stun:` / `turn:` urls / coturn realm |
| `TRUSTED_PROXY_CIDR` | `127.0.0.1/32,172.16.0.0/12` | socket peers whose `X-Real-IP` is believed (nginx via loopback / docker bridge); narrow it to this compose network's gateway if other containers on the VPS are untrusted |
| `MAX_ROOMS` / `MAX_SPECTATORS` | `500` / `8` | global room cap / spectators per room |
| `TURN_RELAY_IP` | required | coturn `listening-ip` + `relay-ip` (public IPv4 on the interface, optional `,IPv6`); keeps docker bridge IPs out of relay candidates |
| `TURN_EXTERNAL_IP` | unset | coturn `external-ip` behind 1:1 NAT |
| `RUST_LOG` | `info` | server log level |

### Secret rotation
- **`NETPLAY_SERVER_SECRET`**: edit `.env`, `docker compose up -d`. Rooms live in memory, so a restart
  drops open lobbies and closes the signaling socket of running sessions (they may end); rotate when
  nobody plays.
- **`TURN_SECRET`**: the server and coturn read the same value from `.env`; `docker compose up -d`
  restarts both. Credentials minted with the old secret stop working for new relay allocations.
- A leaked secret: rotate it at once, then check `docker compose logs` for unusual volume.

### Quotas and limits (built in)
Per client IP (IPv6: per /64): 10 room creates / min, 30 joins / min, 20 WebSocket connects / min,
60 status polls + starts / min (429 above). Rooms accept joins for 2 h; an unused room goes after
5 min, an emptied room 60 s after the last peer left. Per socket: 50 signaling messages / s (burst
200, then closed with 1008), 64 queued outbound messages, 64 KiB per message. Container: 256 MB
memory, 256 pids. coturn: `user-quota=12`, `total-quota=1200`, relay range 241 ports (about 20 fully
relayed 4-player rooms; raise `max-port` and the firewall range together if rooms hit the quota),
no TCP relay, private / loopback / CGNAT / link-local peers denied.

### Logs
- `docker compose logs -f --tail=100 netplay-server`: one line per event with an 8-hex hash of the
  room id; never room codes, tokens, IP addresses, ICE candidates or TURN credentials.
- `docker compose logs coturn`: coturn logs peer addresses; docker keeps 3 × 10 MB per container
  (bounded, rotated). nginx has `access_log off` for this vhost (URIs carry codes and the WebSocket token).
- Nothing is written to disk by the server.

### Upgrade
```bash
cd ~/nostyra && git pull
cd deploy/netplay-server && docker compose up -d --build
docker compose ps && curl -s 127.0.0.1:3536/healthz
sh ~/nostyra/scripts/netplay-server-smoke.sh https://netplay.nostyra.com
docker image prune -f      # drop the old image layers
```
A protocol change (`/v1` → `/v2`, lobby wire version) must stay compatible with the desktop
versions in use or ship together with a release that names the minimum version. Certificates renew
through certbot's timer (nginx reload is automatic). coturn image upgrades: bump the tag in
`docker-compose.yml`, `docker compose pull coturn && docker compose up -d`.

### Local run (development, no Docker)
```sh
NETPLAY_SERVER_SECRET=$(openssl rand -base64 48) TURN_SECRET=$(openssl rand -base64 24) \
TURN_HOST=127.0.0.1 cargo run -p netplay-server
sh scripts/netplay-server-smoke.sh            # http://127.0.0.1:3536
```
The launcher's room client is HTTPS-only, so a launcher-driven test needs a TLS endpoint; the runner
loopback test (`NOSTYRA_NETPLAY_LOOPBACK=1 NOSTYRA_NETPLAY_SERVER_URL=http://127.0.0.1:3536 cargo test
-p nostyra-runner --test netplay_loopback_tests`) talks to the plain local server directly.
