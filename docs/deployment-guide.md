# Deployment guide — releases

## Google Drive in macOS debug builds

When no Google client ID is configured at runtime or build time, the macOS debug
launcher reads `~/Documents/nostyra-google-oauth.txt`. Set `NOSTYRA_GOOGLE_CLIENT_ID`
and `NOSTYRA_GOOGLE_CLIENT_SECRET` there as two unquoted `NAME=value` lines.
Keep the file private and outside the repository. Release builds ignore it.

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

Every Android build also compiles [Nostyra's own cores](#nostyras-own-cores-in-a-release): the Gradle task
`buildOwnCores` runs `cargo build --release --target aarch64-linux-android` for each line of
`scripts/own-cores.txt`, links with the clang of `NDK_HOME` and packages the result as
`lib/arm64-v8a/libnostyra_<core id>.so`. The build stops if a core or the NDK is missing.

The device tests (`src/androidTest`) need a finished `android build` first. Then run in
`apps/launcher/src-tauri/gen/android`:

```sh
./gradlew :app:connectedUniversalDebugAndroidTest -x rustBuildArm64Debug \
  -PabiList=arm64-v8a -ParchList=arm64 -PtargetList=aarch64
```

They install over the debug app and Gradle removes it afterwards, with its saves: use an emulator or a
test device. `assembleUniversalDebugAndroidTest` with the same options only compiles them.

For Google Play, run `scripts/build-android-release.sh`: it creates the upload key on the
first run (outside the repository, see the script header), builds the signed AAB and APK
and copies them to `dist/`. The Play version code is set by hand in
`apps/launcher/src-tauri/tauri.android.conf.json` (`bundle.android.versionCode`, started at 1):
raise it by 1 before every upload, since Play rejects a code it has already seen. The script also
writes `dist/Nostyra-<version>-android-arm64-native-debug-symbols.zip`; upload it for each new
version in Play Console (App bundle explorer → the version → Downloads → Native debug symbols)
so native crashes and ANRs show function names. The script needs `cargo-about` 0.9.2 (as for iOS, below):
`scripts/generate-mobile-notices.sh android` writes the licence notices to `apps/launcher/src-tauri/android-notices/`, and the
script stops when one is missing in the APK or AAB. The manual equivalent is the upload keystore plus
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

The Android beta supports 20 systems with cores bundled in the ARM64 APK.

| Other core | Nostyra core (default, experimental) | Systems | ROM files |
| --- | --- | --- | --- |
| Mesen | Nostyra NES | NES | `.nes` |
| Snes9x | Nostyra SNES | SNES | `.sfc`, `.smc` |
| mGBA | Nostyra GB, Nostyra GBA | Game Boy, Game Boy Color, Game Boy Advance | `.gb`, `.gbc`, `.gba` |
| Genesis Plus GX | Nostyra Sega | Mega Drive / Genesis, Master System, Game Gear, SG-1000 | `.md`, `.gen`, `.smd`, `.bin`, `.sms`, `.gg`, `.sg` |
| Stella, ProSystem | Nostyra Atari | Atari 2600, Atari 7800 | `.a26`, `.a78`, DAT-matched Atari `.bin` |
| Handy | Nostyra Lynx | Atari Lynx | `.lnx`, `.lyx`, BS93 `.o` / `.bll` |
| PCSX ReARMed | Nostyra PS1 | PlayStation | `.cue` with same-folder `.bin` tracks, single `.bin`, `.iso`, `.chd`, `.pbp` |
| none | Nostyra DS (the only core) | Nintendo DS | `.nds` |
| none | Nostyra N64 (the only core) | Nintendo 64 | `.z64`, `.n64`, `.v64` |
| none | Nostyra Dreamcast (the only core) | Dreamcast | `.gdi` with same-folder `.bin`, `.raw` or `.iso` tracks, `.cue` with same-folder `.bin` tracks, `.chd` |
| none | Nostyra PSP (the only core) | PSP | `.iso`, `.cso`, `.chd`, `.pbp` |
| none | Nostyra PS2 (the only core) | PlayStation 2 | `.iso`, `.cue` with same-folder `.bin` tracks, `.bin`, `.cso`, `.zso`, `.chd` |
| none | Nostyra GameCube (the only core) | GameCube | `.iso`, `.gcm`, `.ciso`, `.gcz`, `.rvz`, `.dol` |
| none | Nostyra GameCube (the only core) | Wii | `.iso`, `.ciso`, `.gcz`, `.rvz`, `.dol` |

The Nostyra core plays until you pick the other one, on the game's page, when you press Play or in
**Settings → Emulation → Core per system**. The choice counts from the next Play. Both cores use the same in-game save. Save states are separate
and stay on the device when you switch: those of a Nostyra core are `nostyra-slotN.*` and
`nostyra-auto.*` in the game's save folder.

For PlayStation games with CD audio, keep the original `.cue` and all its
tracks together or use a single `.chd`. The app temporarily copies disc data
into its cache for scanning and play, so allow free space for a copy of the largest
disc. PlayStation defaults to a digital pad with L1/R1 and L2/R2. Tap the portrait **ANALOG** chip or
choose **Analog pad** in the in-game menu to enable the two touch sticks for this session.
Tap either stick briefly to press L3 or R3. Android does not read the sticks, L3 and R3 of a controller, with
either core. PlayStation supports memory cards and save states. Both cores have a built-in BIOS. For PCSX ReARMed an
optional BIOS dump from your own console may improve game compatibility. Nostyra PS1 can make the controller, or a
phone that has a motor, vibrate, and its save states [hold both memory cards](user-guide.md#nostyra-ps1-experimental). Android supports
single-disc launches. The integrated disc picker and multi-disc
`.m3u` launches are available in the desktop app.

Nintendo DS shows both screens in 4:3, and a finger on the lower one is the pen. The button with the arrows
changes their sizes: in portrait equal or full width with smaller buttons, in landscape equal, lower screen
large or upper screen large. The choice is kept for each game and each way to hold the device. Hold the
microphone button to blow into the microphone; the lid is in the in-game menu. On an almost square display
(an unfolded phone) the controls are below the screens in both orientations. Nintendo 64 has Z on the left
shoulder, the control stick, a small D-pad and four C buttons. Android does not read the stick of a
controller, so Nintendo 64 needs the touch controls there. Neither system has rewind on phones.

Dreamcast has the same stick and D-pad as Nintendo 64, A, B, X and Y as on the console, and L and R, which always go all
the way down. The stick of a controller is not read on Android here either.

Dreamcast discs have about 1 GB, so the app reads them where they are, for scanning and for play. This works in folders on the
device and on its SD card. A folder of a cloud app on Android needs free space for a copy of the disc; without it the app
says so. iOS clones the files, which takes no space on the device's own storage, but does on a USB drive. If the card is pulled out during play, the game is told
that there is no disc. The four memory cards sync like other in-game saves. Save states have 29 MB each and stay on
the device: they neither go to a sync destination nor come from one. Rewind is off, and a game of several discs plays the disc that was started.
No BIOS file is needed.

PSP has the stick and D-pad of the Dreamcast layout, ✕ ○ □ △, L and R, Select and Start, and a picture in the console's
shape. The stick of a controller is not read on Android here either. Games of up to 4 GiB are read where they are, under
the same conditions as Dreamcast discs. The in-game saves of a game sync, each as a whole; updates and add-ons do not, and save
states (about 37 MB each) stay on the device. Rewind is off. Encrypted games do not start:
[limits](user-guide.md#nostyra-psp-experimental).

GameCube has touch controls after the console's controller, with a C stick; L and R always go all the way down. The sticks of
a controller are not read on Android here either. Discs are read where they are, under the same conditions as Dreamcast discs. The
memory card syncs; save states (about 48 MB each) stay on the device. Rewind is off, and the picture always has the console's
resolution: [limits](user-guide.md#nostyra-gamecube-experimental).

PlayStation 2 has the touch controls of the PlayStation, with both sticks always on. For the Wii the in-game menu has a row
**Controls**: Remote with Nunchuk, Remote, sideways Remote, or a GameCube controller. Each has touch controls of its own, and
the choice is kept for each game. With the first two a finger on the picture points. The sticks of a controller are not read on Android here
either. The PlayStation 2 card and the Wii saves sync; save states (about 51 and 100 MB each) stay on the device, and rewind is
off. Discs are read where they are. Android copies no file of more than 4 GiB, so a larger disc plays only from the device or its SD card.
Limits: [PlayStation 2](user-guide.md#nostyra-ps2-experimental), [Wii](user-guide.md#wii-games-with-nostyra-gamecube-experimental).

Select or rescan the ROM folder in Settings. Portrait places the game above
the toolbar and touch controls. Landscape places controls on either side of the
game. SNES, PlayStation, PlayStation 2, Nintendo 64, Dreamcast and GameCube display in 4:3, and the Wii in 16:9. Other systems keep their original
aspect ratio within the 4:3 game area.

Open **Menu** to pause, resume, save, load, change the active slot, change game
speed, or exit. The portrait toolbar also has **Quick save** and **Quick load**
for the active slot.

The other cores of SNES and Sega are the same as on desktop, Snes9x and Genesis Plus GX. Both platforms
can load each other's slots 0–9 when the state formats match. Each slot consists of
`slotN.state` and `slotN.json` in `saves/<system>/<rom key> [ID8]/`. These slots are shared
across Google accounts on the device. Android saves a resume point on clean exit by default. The next Play offers Continue or
Start fresh according to the resume setting. Android creates local previews for numbered slots and resume points.
Load from the in-game menu. The other cores of the remaining systems have device-local slots 0–5; Nostyra cores
have slots 0–9 on every system.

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

Android keeps live saves in private app storage. Choose one sync destination in
**Settings → Online → Cloud saves**. Drive requires Google Play services and an
Android OAuth client registered in the desktop client's Google Cloud project.
Local folder works on both Android builds through the system folder picker.
Neither destination syncs games that Android cannot play.

Both cover in-game saves, cartridge clocks, Lynx EEPROM, the memory cards of PlayStation, Dreamcast, GameCube and PlayStation 2 (Nostyra PS2's and Nostyra GameCube's, not the files of PCEE2 and Dolphin), and the saves of PSP and Wii games.
Android automatically includes numbered slots 0–9 for Snes9x, Genesis Plus GX and Nostyra cores, except Nostyra Dreamcast, Nostyra PSP, Nostyra GameCube and Nostyra PS2 (29 to about 100 MB each).
Enable **Also sync save states** on desktop. Local slots are shared across accounts.
Android excludes resume points, web states and other cores' states. Thumbnails stay local.

#### Set up a folder with Syncthing

1. In Syncthing, pair dedicated send-and-receive folders on the desktop and phone.
   Never share a live `saves/` directory. Keep the desktop and Android ROM libraries separate.
2. In desktop Cloud saves, choose **Local folder** and select the paired parent of
   `nostyra-cloud/`. The `nostyra-cloud/v1/` layout is for Nostyra only.
3. On Android, turn off the previous destination, select **Local folder → Choose folder**
   and pick the corresponding parent. Grant persistent read/write access and confirm
   the account change. A write probe must succeed. Use **Sync now** on both sides.
4. Exit the game and let both Nostyra and Syncthing finish before switching devices.
   On a pending transfer, wait and sync again. If access expires, reselect the same folder.
   A changed tree ID after moving a folder starts a new sync history. Do not downgrade
   after setting a Local folder owner. Earlier builds cannot interpret that ownership.

#### Reproduce the SAF measurements

Use an isolated debug installation with a matching signing certificate. Check
`adb devices`, the package's DEBUGGABLE flag, version and signature before installing.
Never overwrite a Play installation with a debug build. Generate a fresh fixture on macOS.

```sh
out=$(mktemp -d)/fixture
cargo run -p cloud-sync --example generate_cloud_folder_fixture -- "$out" 1000
cargo test -p cloud-sync document_folder -- --ignored --nocapture
adb shell mkdir /sdcard/Documents/NostyraBenchmark && \
  adb push "$out/nostyra-cloud" /sdcard/Documents/NostyraBenchmark/
```

Use a fresh debug profile on a dedicated test device with no personal data. Stop if
the directory already exists. In the clean debug app select Documents/NostyraBenchmark
in Settings. Leave the ROM library empty. **Sync now** skips synthetic IDs, so use
the [temporary Rust harness](android-folder-benchmark.rs) to reproduce the samples.
It accepts all fixture IDs and writes test data. Never use it on a personal account.

In a disposable checkout, append this line to `apps/launcher/src-tauri/src/cloud_app_host.rs`.

```rust
#[cfg(all(target_os = "android", debug_assertions))]
include!("../../../../docs/android-folder-benchmark.rs");
```

In the same file replace only `spawn_startup_cloud_sync(&handle, &data_root)` in
the Android worker with `bench(handle, &data_root)`. In the Android project's
`SyncTreePlugin.kt`, temporarily replace the entire `val docs = trees.getOrPut…`
line with these lines to exercise a stalled provider and force generic traversal.

```kotlin
if (File(activity.dataDir, "p7stall").delete()) Thread.sleep(30000)
val docs = if (File(activity.dataDir, "p7generic").exists()) SyncDocuments(id, false)
    else trees.getOrPut(args.uri) { SyncDocuments(id, uri.authority == EXTERNAL) }
```

Repeat the [debug build](#android-development-build) with the same test package
and certificate. Set `pkg` to that package. Launch once and wait several minutes
for the `after` row. Keep the app open without starting other sync jobs.

```sh
adb shell monkey -p "$pkg" -c android.intent.category.LAUNCHER 1
adb shell run-as "$pkg" cat p7.log
```

Direct provider calls time five lists and writes (512 bytes of metadata and a
fresh 8 KiB blob) per path. The host maps fixture keys to separate private save
folders. The outer timers include request creation and job scheduling for five
first pulls (`changed`) and their immediate repeats (`unchanged`), one initial
pass and five unchanged passes. Expect ten Synced results, 995 initial downloads,
zero pending or failed units, then Offline on the injected stall and a free job
slot on the next pass. Discard incomplete runs.

Once the initial pass has populated the local folders, each subsequent launch
appends only a first and repeat listing. Repeat the following pair five times,
waiting for a new `list1` row before stopping again.

```sh
adb shell am force-stop "$pkg"
adb shell monkey -p "$pkg" -c android.intent.category.LAUNCHER 1
adb shell run-as "$pkg" cat p7.log
```

Use the microseconds in `p7.log` for the table. A fresh fixture lists 1,000 entries.
The original restart samples also included one game from the gameplay check.
Separately, `adb logcat -d --pid="$(adb shell pidof "$pkg")" | grep 'folder sync job'`
reports diagnostic timings. The inner game timer starts after claim. Operation
counts and times accumulate over the cached account, so subtract consecutive totals.
Discard both temporary source edits and reinstall a clean matching debug build
before normal use. Never distribute the instrumented APK.

The host fixture took 26.10 s to generate. The host baseline took 10.90 s for 1,000
full unchanged unit syncs. The Android library scan can skip unchanged units.

**TECNO POVA 7 (LJ6), Android 16, ARM64 debug 0.7.0 code 2, isolated package.**
Times in ms, five samples per row, nearest-rank p95 (maximum). First listings
used a fresh app process with the OS still running. The generic path used the same
shared storage with direct ID resolution disabled. No second writable sync provider
was selected. Neither path hung during ordinary operations.

| Operation | Median | p95 |
|---|---:|---:|
| First listing after process restart, 1,001 entries | 1795.5 | 1935.5 |
| Immediate repeat, 1,001 entries | 956.8 | 1039.9 |
| Metadata write | 110.9 | 235.4 |
| Blob write | 188.7 | 190.9 |
| Generic listing, 1,000 entries | 990.4 | 1090.5 |
| Generic metadata write | 172.5 | 253.5 |
| Generic blob write | 141.6 | 172.8 |
| Pre-play pull, unchanged | 60.0 | 73.2 |
| Pre-play pull, one incoming save | 117.5 | 123.1 |
| Sync now worker, 1,000 unchanged units | 213.7 | 240.4 |

#### Debug device checklist

Pass means the described check succeeded. Open items still need direct verification.

| Check | Result |
|---|---|
| macOS ↔ Android over adb | Pass. The phone loaded desktop slot 1 with the project SNES ROM, saved an updated slot and returned it and 2 KiB SRAM. The macOS core booted from SRAM and restored the slot, confirming the counter changed from 0x41 to 0x42 and back to 0x41. |
| Manifest before blob | Pass. Two pending pulls kept the save. Aging the test observation timestamp produced a damaged-copy result on attempt three. Delivering the blob restored sync. Verify the visible warning on release. |
| Offline edits | Pass. Both edits triggered a choice. Taking the remote save backed up the local one. Confirm dialog rendering on release. |
| Syncthing conflict copy | Pass. A hand-made conflict copy stayed on disk and was absent from the provider listing. |
| Interrupted overwrite | Pass. Force-stopped the isolated package with a one-byte manifest. On restart the journal recovered it and macOS pulled the matching save. |
| Storage full | Pass with injected ENOSPC at SAF import. QuotaFull preserved the save hash. Settings showed one error and one pending upload. Retry succeeded. Verify explicit low-space wording on release. |
| Revoke, reselect and turn off | Pass on the sample folders. Banner and reselection worked. Write access was released. When the sync folder was also the ROM folder, persisted permissions changed from read/write to read only. |
| Owner switches | Folder switch and cancellation passed. Verify pending saves across Drive and folder switches with a registered OAuth package. |
| Hung provider | Injected 30 s stall returned Offline at 15,003.6 ms. The next scan finished in 223.8 ms without a busy slot. Exit returned to game details while the stalled upload ran in the background. Turning off and choosing another folder after a stall succeeded. |
| Large library | Pass. Initial 995 pulls took 149 s. Settings opened during the pass. The test process logged zero ANRs or skipped-frame bursts. |

#### Owner release gates

1. **Syncthing — pending owner run.** Pair fresh folders on both Android builds in turn.
   With a project test ROM, change an in-game save and slot 1 on desktop. Quit, wait for
   both syncs, then load each on Android. Repeat in reverse. Pause delivery after
   the manifest, verify the waiting message and unchanged local save, then resume.
   Edit offline on both sides. Verify the conflict dialog, backup and untouched Syncthing copies.
2. **Windows — pending owner run.** Repeat both directions using Windows Local folder,
   check the native folder dialog, save contents and slot compatibility, then repeat
   delayed delivery and offline conflict resolution.
3. **Signed release — pending owner run.** Back up and verify saves before changing
   signatures. A same-package signing change requires uninstalling and deletes app data.
   Build with `scripts/build-android-release.sh`, install through the intended distribution
   channel and repeat every row above. Include a populated upgrade with Drive, a reboot
   before cold listings, a separate writable document provider, a low-space test volume,
   and a stalled provider while quitting and changing folders. Confirm Play falls back
   to local saves and the next sync starts immediately.

For computers, Nostyra ships as a Windows x64 installer, a Windows x64 portable zip and a universal macOS DMG on GitHub Releases: <https://github.com/vivusk/nostyra/releases>.


### iOS save sync

iOS keeps live saves in app-private storage (`Application Support`). Choose one sync destination in
**Settings → Online → Cloud saves**:

- **Google Drive:** uses an **iOS** OAuth client registered in the **same Google Cloud project** as
  the desktop and Android clients (required because the `drive.file` scope only sees files created by
  the same Cloud project), with bundle ID `com.nostyra.launcher`. No client secret is used on iOS.
  Sign-in runs through `ASWebAuthenticationSession` with PKCE (`com.googleusercontent.apps.<client-id-prefix>:/oauth2redirect`),
  and the refresh token is stored in the iOS Keychain (`com.nostyra.launcher.google-drive`,
  `AfterFirstUnlockThisDeviceOnly`). Sign out removes the token from this device's Keychain.
  To disconnect all devices, remove Nostyra's access in Google Account → Security → Third-party apps & services.
- **Local folder:** opens the iOS Files picker and persists access with a security-scoped bookmark
  (`nostyra-sync://<uuid>` under `Application Support/sync-bookmarks/`). The
  `nostyra-cloud/folder-id` marker keeps the save owner stable when you choose the same folder again.
  If two pre-release installations already used the same folder, each keeps its active local owner
  while the bookmark is retained. After disconnecting or losing its bookmark, the installation
  that did not create the marker uses the marker's owner when it reconnects.
  Reads and writes use `NSFileCoordinator` and atomic `replaceItemAt`. iCloud Drive and On My iPhone are recommended;
  third-party File Providers that do not fully support bookmarks or file coordination may fail with
  an access error.
- **Post-session push:** exiting a game triggers an immediate foreground push wrapped in
  `UIApplication.beginBackgroundTask` as a grace period if you leave the app; if the grace period
  expires, the push cancels cleanly. With **Sync when Nostyra starts** enabled, the next startup or
  return to the app runs a library sync pass if no game or sync job is active.

#### iOS development build

Create an **iOS** OAuth 2.0 Client ID in Google Cloud Console (APIs & Services → Credentials → Create
Credentials → OAuth client ID → Application type: **iOS**, Bundle ID: `com.nostyra.launcher`) in the
same Google Cloud project as desktop/Android, then export its client ID before building:

```sh
export APPLE_DEVELOPMENT_TEAM=<your-team-id>
export TAURI_NOSTYRA_GOOGLE_IOS_CLIENT_ID=<prefix>.apps.googleusercontent.com
cd apps/launcher && npm ci && npm run tauri -- ios build --debug
```

The `TAURI_` prefix lets Tauri forward the ID to Xcode's Rust build. Without an iOS client ID,
Google Drive reports unavailable while Local folder sync remains usable. The release script reads
`NOSTYRA_GOOGLE_IOS_CLIENT_ID` from `signing.env` and exports it with the prefix.

#### iOS release (local build, manual upload)

iOS is **never** built on GitHub Actions (`.github/workflows/release.yml` and `.github/workflows/ci.yml`
do not include iOS jobs). Because there is no iOS CI, run a quick compile check before every release:

```sh
cargo build -p nostyra-launcher --target aarch64-apple-ios
```

1. **Build number:** leave `bundle.iOS.bundleVersion` in `apps/launcher/src-tauri/tauri.ios.conf.json`
   alone. When App Store Connect already has that build number for the version, Xcode picks the next
   free one while exporting the IPA. This needs a network connection and an Xcode account (or the API
   key below) with access to the app. The script prints the final number and records it in the build
   info. Only uploaded builds count: rebuilding before an upload gives the same number again.
2. **Prepare signing secrets outside the repository:** create
   `~/Shinra/importances/nostyra/ios/signing.env` (`chmod 600`; override directory with
   `NOSTYRA_IOS_SECRETS_DIR`):

   ```sh
   APPLE_DEVELOPMENT_TEAM=<10-char-team-id>
   # Google Drive iOS OAuth client ID (public client, PKCE, no client secret)
   NOSTYRA_GOOGLE_IOS_CLIENT_ID=<prefix>.apps.googleusercontent.com
   # Optional: App Store Connect API key for non-interactive signing
   # APPLE_API_KEY=<key-id>
   # APPLE_API_ISSUER=<issuer-uuid>
   # APPLE_API_KEY_PATH=AuthKey_<key-id>.p8
   ```

   Never commit `.p8`, `.p12`, `.mobileprovision`, or `signing.env`.
3. **Build and verify locally:**

   Install `cargo-about` 0.9.2 with `cargo install cargo-about --version 0.9.2 --locked --features cli`.
   The release script runs `scripts/generate-mobile-notices.sh ios`, which writes the notices of the Rust crates (app and
   own cores), npm packages, rcheevos, game database and shaders to `apps/launcher/src-tauri/ios-notices/`, and verifies
   them and the font's licence in the IPA (`scripts/licence-checks.sh`). They appear in
   **Settings → App → About → Open-source licences**. Development builds need no generated notices.

   ```sh
   bash scripts/build-ios-release.sh
   ```

   The script runs the entitlement tests and requires a positive build number, a clean Git tree,
   and the iOS Drive client ID. Set `NOSTYRA_IOS_ALLOW_DIRTY=1` to deliberately build a dirty tree
   or `NOSTYRA_IOS_ALLOW_NO_DRIVE=1` to build without Drive. The script warns when an override
   takes effect and records both settings in the build info.

   The script clears inherited desktop OAuth credentials, verifies pinned core checksums, and
   deletes `apps/launcher/src-tauri/gen/apple/build/` before each build. It accepts the IPA and
   archive only at their expected output paths. It checks the signature, team, version, build
   number, bundle identifier, exact application entitlement identifier, and release entitlements.
   It also checks export compliance, the privacy manifest, licence notices, that the app holds
   exactly the pinned and Nostyra's own core frameworks, and the configured iOS Drive client ID. Debug achievement symbols, the
   `ios-bench` sentinel, desktop OAuth secrets, and test ROMs fail verification.
   Run `bash scripts/test-ios-release-checks.sh` on macOS to exercise the metadata,
   binary, framework and licence checks with unsigned fixtures.

   The script publishes the verified IPA after its checksum, dSYMs, and build info are in place.
   The verified output contains:

   - `dist/Nostyra-<version>-ios.ipa` + `.sha256`
   - `dist/Nostyra-<version>-ios-dSYMs.zip`
   - `dist/Nostyra-<version>-ios.build-info.txt` with the version, build number, commit, branch,
     dirty state, UTC timestamp, release overrides, and IPA SHA-256.
4. **Upload by hand:**
   - Optional pre-upload check with an App Store Connect API key:

     ```sh
     xcrun altool --validate-app --type ios -f dist/Nostyra-<version>-ios.ipa \
       --apiKey <KEY_ID> --apiIssuer <ISSUER_ID>
     ```
   - Open **Apple Transporter**, drag the verified `dist/Nostyra-<version>-ios.ipa`, and click **Deliver**.
     If using **Xcode → Window → Organizer**, distribute only the archive produced by this run at
     `apps/launcher/src-tauri/gen/apple/build/nostyra-launcher_iOS.xcarchive`.

**Export compliance:** `Info.plist` sets `ITSAppUsesNonExemptEncryption = false`. Nostyra only uses
standard HTTPS (TLS) for optional user-initiated authentication/sync and local AES-GCM encryption to
protect on-device cached data, which qualifies as exempt under Apple's encryption export regulations.

**App Store Connect manual checklist:**
- Create the iOS app record with bundle ID `com.nostyra.launcher` and primary category **Games**.
- **Pricing and Availability:** Free in all territories; **uncheck "Make this app available on Mac"**
  (macOS ships as its own signed DMG). No in-app purchases, no ads, no subscriptions.
- Complete [Age Rating](app-store-listing.md#age-rating-app-store-connect-questionnaire),
  [App Privacy](app-store-listing.md#app-privacy-app-store-connect-answers), and
  [export compliance](app-store-listing.md#app-review-notes) using the listing answers.
- Use version **0.8.0** for internal TestFlight and let the export pick the build number.
  Paste the [What to Test text](app-store-listing.md#what-to-test-testflight) into the build's test information.
- The first App Store version was 0.7.1 ([release notes](release-notes-v0.7.1.md)). For every update, include an iOS
  section in that release's `docs/release-notes-v<version>.md` covering changes since the previous release, and use
  it for **What's New in This Version**. [Apple platform version information](https://developer.apple.com/help/app-store-connect/reference/app-information/platform-version-information).
- **Privacy Policy URL:** `https://nostyra.com/privacy/` — external dependency: ensure the iOS
  privacy section is published in the separate `nostyra-web` repository before submitting for review.
- **Listing & screenshots:** follow [app-store-listing.md](app-store-listing.md) and the **Free
  forever** rules in `CLAUDE.md` (screenshots only from `test-assets/roms`, no third-party brand
  logos or hardware images).
- **App Review notes:** explain that Nostyra is an open-source emulator under Guideline 4.7 with no
  bundled or downloadable games, and attach/point reviewers to a self-authored GPLv3 test ROM from
  `test-assets/roms/` (e.g. `nostyra-test.sfc`).
- **Internal TestFlight matrix before review:** install on iPhone 11 Pro, iPhone Air, and iPad Pro
  M1; on each device verify adding a ROM folder, playing one game per bundled core, save states,
  Google Drive sync round-trip, RetroAchievements login, silent switch muting audio (iPhone), and
  Split View + rotation (iPad).

### Bundled iOS cores

The iOS build uses the [pinned XCFrameworks](../apps/launcher/src-tauri/ios-cores/NOTICE.txt).
Each contains arm64 slices for iOS 16 and the Apple Silicon simulator. PCSX ReARMed uses
the interpreter. From the repository root, run `bash scripts/unpack-ios-cores.sh`
and `bash scripts/build-ios-own-cores.sh` before opening Xcode on a fresh checkout. The Tauri CLI
does this automatically. The first script checks ZIP hashes and extracts to `gen/apple/cores-build`. When Xcode itself
runs it and a core was replaced, the build stops and asks to build again, or the app would keep the old one. Xcode signs the
selected frameworks on copy. The app includes the Android core licence files alongside
the iOS notices in Settings → App → About → Open-source licences.

To rebuild from source, install Xcode and CMake and run
`bash scripts/build-ios-cores.sh --out "$(mktemp -d)"` at the repository root.
Append one or more core IDs to limit the build. The script downloads the exact
Android source revisions and prints binary and ZIP hashes. Compare the binary hashes
with the notices using the same Xcode and SDK. ZIP metadata can vary.

[Nostyra's own cores](#nostyras-own-cores-in-a-release) are not pinned: `scripts/build-ios-own-cores.sh`
compiles every line of `scripts/own-cores.txt` for `aarch64-apple-ios` and `aarch64-apple-ios-sim`, wraps
each library as `<library stem>.framework`, checks both slices (arm64, platform, iOS 16.0, install name,
`retro_run`) and writes `gen/apple/cores-build/<library stem>.xcframework`. It needs both Rust targets:
`rustup target add aarch64-apple-ios aarch64-apple-ios-sim`. An unchanged core is left alone. Xcode runs
the script too, but a core that changes during its build comes too late to be embedded: that build stops
and asks to build again. Run the script first to avoid this. A new core also needs its framework entry in `gen/apple/project.yml`; then run `xcodegen generate`
in `gen/apple`. It takes the app version from `tauri.conf.json`, as `tauri ios build` does.

The fourteen device frameworks take 22.8 MiB and 9.9 MiB compressed, so an IPA grows by about that much
(0.7.1 without them: 23,005,082 bytes). Measured on the unsigned frameworks of `dev` (version 0.8.0, 2026-12-28), not on
a signed IPA.

PCSX ReARMed is built with `MAXPATHLEN=1024` for every file. Apple's `sys/param.h` says 1024 and the core's own
`config.h` 256; only `libretro.c` saw the first one. The two sides then disagreed about every offset in the core's
`Config` behind the first path. The build of 0.7.1 and before therefore never wrote memory card 2, ignored a BIOS file
and every core option kept in `Config`, and reported European discs as NTSC (they still ran at 50 Hz). Android and
macOS see 256 everywhere. After a change of its revision, check that `testCardsAreOnDiskAfterAFlushAndPassBetweenTheCores`
passes.

### Keeping shared cores in step

Desktop fetches nightly cores. Android pins revisions in the
[core notices](../apps/launcher/src-tauri/gen/android/app/cores/NOTICE.txt).
Snes9x reads older snapshots and refuses newer ones. Genesis Plus GX can accept an
incompatible state of the same fixed length. The desktop test loads the Android
fixture and checks the test ROM's frame counter to detect layout changes.

After updating an Android source pin, run `bash scripts/build-ios-cores.sh --pin <core-id>`
and update the iOS notices with the source, toolchain, binary hashes and clean rebuild
result. Commit the updated ZIP, notices and checksums together. Rebuild the iOS app
and run the hosted `BundledCoreTests`, `OwnCoresTests`, `SharedCoreStateTests`, `PlayStationCoreTests` and
`OwnPlayStationCoreTests` suites on a device before releasing, from the repository root:

```sh
bash scripts/build-ios-own-cores.sh
cd apps/launcher/src-tauri/gen/apple
TEST_RUNNER_OS_ACTIVITY_MODE=disable \
xcodebuild test NOSTYRA_XCTEST=YES SKIP_COPYING_TEST_FRAMEWORKS=NO \
  -project nostyra-launcher.xcodeproj -scheme nostyra-launcher_iOS \
  -destination 'platform=iOS,name=<device>' \
  -only-testing:NostyraPluginTests/BundledCoreTests \
  -only-testing:NostyraPluginTests/OwnCoresTests \
  -only-testing:NostyraPluginTests/SharedCoreStateTests \
  -only-testing:NostyraPluginTests/PlayStationCoreTests \
  -only-testing:NostyraPluginTests/OwnPlayStationCoreTests
```

For a simulator, which needs no signing, use `-destination 'platform=iOS Simulator,id=<UDID>'`. The tests
read the licence files that the last `tauri ios build` put into `gen/apple/assets`. The variable matters:
Xcode copies the system log to stderr, Tauri copies stderr to the system log, and the app hangs.
Results are in the `.xcresult` file that `xcodebuild` names, not in its output.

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

### Linux from source

There is no Linux package. With the packages listed above (the launcher also needs those under
[Launcher](#launcher-tauri-2--react)):

```sh
cargo build --release -p nostyra-runner -p nostyra-snes -p nostyra-nes -p nostyra-gb \
  -p nostyra-gba -p nostyra-sega -p nostyra-atari -p nostyra-lynx -p nostyra-psx \
  -p nostyra-nds -p nostyra-n64 -p nostyra-dreamcast -p nostyra-psp -p nostyra-gamecube \
  -p nostyra-ps2
cd apps/launcher && npm ci && npx tauri build --no-bundle
../../target/release/nostyra-launcher
```

The launcher finds the runner and Nostyra's own cores (`lib<stem>.so`) beside it in `target/release/`.
Build it with `tauri build`: a plain `cargo build` of the launcher makes a dev build that waits for the
dev server at `localhost:1420`.

### Nostyra's own cores in a release

The cores written for Nostyra (GPL-3.0-or-later) are built from this repository and ship inside the
desktop, Android and iOS apps and with Nostyra Online; all other desktop cores are downloaded on first use. `scripts/own-cores.txt` lists them, one
`<cargo package> <library stem>` per line (a third word, `gpu`, marks a core that draws with the graphics card), and the packaging scripts build, copy and count what it
lists. Everything else a new core needs is in the [code standards](code-standards.md#own-emulation-cores)
("Adding a finished core to the apps"). The launcher looks beside its executable, then in
`../Frameworks` (`bundled_core_path.rs`).

| Core | Library stem | arm64 (bytes) | macOS universal (bytes) |
| --- | --- | ---: | ---: |
| Nostyra SNES | `nostyra_snes_libretro` | 1,127,520 | 2,372,704 |
| Nostyra NES | `nostyra_nes_libretro` | 687,776 | 1,375,904 |
| Nostyra GB | `nostyra_gb_libretro` | 553,920 | 1,110,976 |
| Nostyra GBA | `nostyra_gba_libretro` | 768,816 | 1,555,248 |
| Nostyra Sega | `nostyra_sega_libretro` | 1,912,112 | 3,763,504 |
| Nostyra Atari | `nostyra_atari_libretro` | 841,248 | 1,709,600 |
| Nostyra Lynx | `nostyra_lynx_libretro` | 517,008 | 1,041,296 |
| Nostyra PS1 | `nostyra_psx_libretro` | 1,212,976 | 2,441,776 |
| Nostyra DS | `nostyra_nds_libretro` | 943,264 | 1,909,920 |
| Nostyra N64 | `nostyra_n64_libretro` | 742,240 | 1,528,672 |
| Nostyra Dreamcast | `nostyra_dreamcast_libretro` | 1,416,848 | 2,907,792 |
| Nostyra PSP | `nostyra_psp_libretro` | 4,796,032 | 9,645,696 |
| Nostyra GameCube | `nostyra_gamecube_libretro` | 7,082,256 | 14,291,216 |
| Nostyra PS2 | `nostyra_ps2_libretro` | 6,896,416 | 14,007,072 |
| **Total** | | **29,498,432** | **59,661,376** |

Measured on macOS with release builds of `dev` (version 0.8.0), before signing (2026-12-28).

On Android (ARM64) the fourteen cores take 28,606,408 bytes stripped. They add about 11.7 MiB to a release
APK or AAB (measured by compressing the stripped libraries of version 0.8.0 on 2026-12-28, not from a signed release). All use 16 KB pages; check a build with
`llvm-readelf -lW <library> | grep LOAD` (last column `0x4000`).

### Release (GitHub Actions)

Bump the version and add `docs/release-notes-v<version>.md` on `dev`, push, then run
Actions → **Release** (`.github/workflows/release.yml`) with the version and a headline. It
commits `dev`'s tree on `main`, tags `v<version>`, builds the portable zip and the installer below and the
signed + notarized macOS DMG (`scripts/release-macos.sh`), and publishes the GitHub Release with
all three files. Secrets: `MAC_CERT_P12_BASE64`, `MAC_CERT_PASSWORD`, `APPLE_ID`,
`APPLE_APP_PASSWORD`, `APPLE_TEAM_ID`, optionally `NOSTYRA_GOOGLE_CLIENT_ID` /
`NOSTYRA_GOOGLE_CLIENT_SECRET`. The Release workflow does **not** build iOS; build iOS releases
locally with `scripts/build-ios-release.sh` and upload them by hand (see
[iOS release](#ios-release-local-build-manual-upload)).

### macOS app and DMG

`scripts/release-macos.sh` builds the universal (Apple Silicon + Intel) `Nostyra.app`, signs it with the
Developer ID, has Apple notarize it and packs `dist/Nostyra-<version>-macos-universal.dmg`; its header lists
the one-time setup. The runner sits in `Contents/MacOS`, Nostyra's own cores in `Contents/Frameworks`. The
script signs each core before the app, stops when a core is missing or not universal, and loads every core
once per architecture the Mac can run. It takes the local symbols out of the app (about 30 MB) and keeps the
binaries with them in `dist/Nostyra-<version>-macos-symbols.zip`: needed to read a crash report of that release,
not to be published.

`Contents/Resources/licenses` holds the same licence texts as `licenses\` of the Windows zip.
`scripts/generate-macos-notices.sh` writes them (needs cargo-about 0.9.2), and the release stops when one is
missing or incomplete (`scripts/macos-release-checks.sh`). `bash scripts/test-macos-release-checks.sh` tests that
check and compares file names and native libraries with the Windows scripts: add a new one to both.

`SKIP_NOTARIZE=1` signs only. `SKIP_SIGN=1` needs no certificate: it stops at the unsigned app in
`target/universal-apple-darwin/release/bundle/macos/` and leaves `dist/` alone, for a check on this Mac.

### Portable build (Windows, no installer)

```powershell
.\scripts\build-portable.ps1               # -SkipBuild reuses target\release\*.exe and the core DLLs
```

Writes `dist\Nostyra-<version>-windows-x64-portable.zip`: `Nostyra.exe`,
`nostyra-runner.exe`, [Nostyra's own cores](#nostyras-own-cores-in-a-release)
(`nostyra_*_libretro.dll`), the Visual C++ runtime DLLs the runner needs (copied app-local
from `System32`), `libretro-database\`, `shaders\`, `licenses\` (Nostyra's GPL-3.0, the rcheevos MIT
licence, the OFL-1.1 texts of Noto Sans and Noto Sans JP, the LGPL-2.1 of FFmpeg for the ATRAC3+ decoder, the libretro-database `LICENSE` / `SOURCE.txt` and slang-shaders
`SOURCE.txt`, plus generated notices: `THIRD-PARTY-RUST.txt` from [cargo-about](https://github.com/EmbarkStudios/cargo-about)
0.9.2 with `about.toml` / `about.hbs`, `THIRD-PARTY-NATIVE.txt` from `scripts/generate-native-notices.ps1` (SDL3,
glslang, SPIRV-Cross, SQLite, VC++ runtime; Tauri NSIS template / plugin and NSIS, which only the installer uses) and `THIRD-PARTY-NPM.txt` from `scripts/generate-npm-notices.mjs`),
`RELEASE-NOTES.md` (copied from `docs/release-notes-v<version>.md`, which must exist) and `portable.txt`.
Needs `cargo install cargo-about --version 0.9.2 --locked --features cli`, Node.js and `npm ci` in
`apps/launcher`. Users unzip
and run `Nostyra.exe`. The `portable.txt` marker keeps everything in the folder: data in
`data\` beside the exe (Settings → Data folder can still move it; that choice is stored
beside the exe, never in `%APPDATA%`). All other cores download on first Play as usual. Needs the
Microsoft Edge WebView2 Runtime (built into Windows 11 and updated Windows 10); without
it the launcher shows a message box with the download link instead of closing silently.

### Installer build (Windows)

```powershell
.\scripts\build-portable.ps1     # first: its stage folder is the input
.\scripts\build-installer.ps1
```

Writes `dist\Nostyra-<version>-windows-x64-setup.exe`, an NSIS installer for one user that needs no administrator
rights. It compiles nothing: it packs `dist\Nostyra-<version>-windows-x64-portable` again without `portable.txt`, so both
downloads hold the same files. The script checks that every file and every core of `scripts/own-cores.txt` went in.
The installer is not signed. Work files are in `target\installer`, not in the normal target folder.

- **Settings:** `apps/launcher/src-tauri/tauri.installer.conf.json`, passed with `--config` by the script only. It does not
  affect `tauri dev` or other builds.
- **Template:** `apps/launcher/src-tauri/windows-installer/installer.nsi` is the NSIS template of `@tauri-apps/cli` 2.12.3
  plus one marked `NOSTYRA:` block that inserts our pages. The script stops when `package.json` names another CLI version. Then
  copy the template of the new version (`crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi` in the Tauri
  repository), add the header and the marked block again, and update the version in the script.
- **Pages and checks:** `nostyra-installer-hooks.nsh` and `nostyra-installer-helpers.nsh` in the same folder.
- **First setup:** when `%APPDATA%\Nostyra\config\data-location.txt` is missing or blank and there is no
  `%APPDATA%\Nostyra\data\nostyra.db`, the installer asks for the data folder and the ROM folder. It writes them to
  `data-location.txt` and `installer-rom-folder.txt` in `%APPDATA%\Nostyra\config` (one path each, UTF-8 without BOM). The
  app takes the second file once, at the ROM folder step of its first start (`installer_handoff_commands.rs`): it deletes
  the file, then adds and scans the folder if it exists. If the library already has ROM folders, the app only deletes the
  file. A portable copy never touches it. A silent install (`/S`) takes the default data folder and writes no ROM folder.
- **Upgrade:** asks for no folders and writes neither file. The installer runs the uninstaller of the old version first, so
  files that the new version dropped do not stay behind.
- **Install into a portable copy:** a folder with `portable.txt` stays portable; the installer asks and writes nothing.
- **Running game:** install and uninstall stop while `nostyra-runner.exe` is in use. They never close a game.
- **Uninstall:** removes the program only. The data folder and `%APPDATA%\Nostyra` stay
  ([what the checkbox does](user-guide.md#uninstall)).

Tests, on Windows:

```powershell
powershell -File scripts/test-windows-installer-helpers.ps1   # path and file helpers, on their own
powershell -File scripts/test-windows-installer.ps1           # install, upgrade, running game, uninstall
```

The second one installs silently into a temporary folder and never starts the app. It stops with exit code 2 when Nostyra is
installed for the current user or when the installer would change an existing profile. For the upgrade it builds an
installer with `build-installer.ps1 -VersionOverride 0.0.1 -OutDir target\installer-test`; that option is only for such
tests. Do not run two of them at the same time: they share the user's registry keys.

The scripts do not see the pages. Before a release that changes the installer, also check by hand on another Windows PC
without Nostyra data: first setup with both pages, OneDrive Documents, a library that already exists, upgrade, a running game, uninstall.

### Launcher (Tauri 2 + React)

Also requires Node.js LTS (npm). Linux additionally needs `libwebkit2gtk-4.1-dev
librsvg2-dev libxdo-dev libssl-dev`.

```sh
cd apps/launcher
npm ci && npm run build   # once, and after UI changes, before cargo builds the launcher
npm run tauri dev         # dev window with hot reload (also builds nostyra-runner and Nostyra's cores)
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
- **`dev`** — all daily work, pushed to GitHub. Full commit history lives here.
- **`main`** — one commit per release, pushed to GitHub together with the release tag (`v<major>.<minor>.<patch>`). Each release commit has exactly dev's tree at release time and the previous release as parent (the first release, v0.1.0, has none).
- Other local branches (`core/*`, `spike/*`, `hd-remaster`) are never pushed.
- CI (`.github/workflows/ci.yml`) starts only by hand (`workflow_dispatch`), never on a push or a pull request; the local gates below replace it.
- A pull request on GitHub targets `main`; bring its change into `dev` by hand (cherry-pick / re-apply), then it ships with the next release.

## Releasing a version
1. On `dev`, bump the version in all three places (RetroAchievements requires an increasing numeric version in the User-Agent, built from `CARGO_PKG_VERSION`):
   - `Cargo.toml` → `[workspace.package] version`
   - `apps/launcher/src-tauri/tauri.conf.json` → `version`
   - `apps/launcher/package.json` → `version`
2. Write `docs/release-notes-v<version>.md` (only what changed since the last release) and add a `docs/project-changelog.md` entry. Replace the entries of the app's What's New page in `apps/launcher/src/lib/whats-new-entries.ts` with what changed since the last release (`npm test` fails while its version is not the one in `package.json`). Commit on `dev`.
3. Run the gates (fmt, clippy `-D warnings`, workspace tests, `npm test`, `npm run typecheck` + `npm run build`).
4. `powershell -File scripts/release.ps1 <version>` — checks the branch, a clean tree, the three versions and the release notes; creates the release commit on `main` with `git commit-tree` (never conflicts; deletions carry over) and the annotated tag `v<version>`. It never pushes.
5. Build the zip, then the installer from it: `powershell -File scripts/build-portable.ps1` and `powershell -File scripts/build-installer.ps1` ([Installer build](#installer-build-windows)). The first one needs `cargo-about` installed and `npm ci` in `apps/launcher`; `dev` has the same tree as the release commit, so both files match the tagged source as GPL-3.0 requires. The Google Drive OAuth client (`NOSTYRA_GOOGLE_CLIENT_ID` / `NOSTYRA_GOOGLE_CLIENT_SECRET`, a Google "Desktop app" client of the published Nostyra project, scope `drive.file`) must be in the user environment: the script embeds it at build time and warns when it is missing (that build then has no Google Drive); check with `Select-String -Path target\release\nostyra-launcher.exe -Pattern apps.googleusercontent.com -SimpleMatch -Quiet` style search of the exe. Never commit the client secret (GitHub push protection flags `GOCSPX-`). On a Mac, `bash scripts/release-macos.sh` builds the DMG ([macOS app and DMG](#macos-app-and-dmg)) and takes the same two variables.
6. Push only main and the tag: `git push origin main v<version>`.
7. GitHub → Releases → Draft a new release → tag `v<version>`, paste the release notes, attach `dist/Nostyra-<version>-windows-x64-setup.exe`, `dist/Nostyra-<version>-windows-x64-portable.zip` and `dist/Nostyra-<version>-macos-universal.dmg`, publish.

## If something went wrong before pushing
The release commit and tag exist only locally until step 6: delete the tag (`git tag -d v<version>`) and move `main` back (`git update-ref refs/heads/main <previous release commit>`), fix on `dev`, run the script again.

## Web edition (nostyra.com/play)
The web edition is a static build deployed by hand into the **separate nostyra.com website
project on Vercel** — never by Git-triggered builds or GitHub Actions.
1. Release first (above) so the tag `v<version>` holds this source: the web licences page links
   `https://github.com/vivusk/nostyra/tree/v<version>` (GPL-3.0). The build warns when it does not.
2. `powershell -File scripts/build-web.ps1` (or `bash scripts/build-web.sh`; needs wasm-pack
   0.15.0 (it also fetches the wasm-bindgen that `scripts/web-core-glue.mjs` uses), cargo-about 0.9.2, `npm ci` in `apps/launcher`, network for the first EmulatorJS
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
can override it with the build-time env `NOSTYRA_NETPLAY_SERVER`, a user under Settings → Online → Netplay →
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
deploy, open the other sites once to make sure they still serve.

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
