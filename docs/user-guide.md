# Nostyra user guide

Everything about installing and playing. The short overview is in the [README](../README.md).

## Install (Windows)

There are two downloads with the same app. Take them from the
[official GitHub Releases page](https://github.com/vivusk/nostyra/releases) only, never from mirrors or re-uploads.

| Download | Choose it if |
| --- | --- |
| Installer, `Nostyra-<version>-windows-x64-setup.exe` | you want Nostyra in the Start menu and in the list of installed apps |
| Portable ZIP, `Nostyra-<version>-windows-x64-portable.zip` | you want everything in one folder that you can move or copy |

Both need Windows 10 / 11 x64 and the Microsoft Edge WebView2 Runtime (built into Windows 11 and updated
Windows 10; the installer downloads it if it is missing). See the [release notes](release-notes-v0.8.0.md) for
requirements, known limits and how to report bugs.

**"Windows protected your PC"**: Nostyra is not code-signed yet, so Microsoft Defender SmartScreen may block the
first start of a new download ("Unknown publisher"). Click **More info**, then click **Run anyway**.

### Installer

1. Run `Nostyra-<version>-windows-x64-setup.exe`. It installs for your user account only and needs no administrator
   rights. The suggested install folder is `%LOCALAPPDATA%\Nostyra`.
2. **Data folder**: where Nostyra keeps your library, saves, save states, settings and downloaded emulator cores. The
   suggestion is `Documents\Nostyra`. If OneDrive syncs your Documents folder, it is `C:\Users\<name>\Nostyra`
   instead, because syncing can damage the library while Nostyra uses it (a library that is already in
   `Documents\Nostyra` is still suggested).
   - To go on with a library you already have, choose the folder that contains `nostyra.db`.
   - Do not choose the folder of your cloud saves, the one that contains `nostyra-cloud`. The installer warns you
     about it.
3. **ROM folder** (optional): the folder with your games. Leave it empty to choose it later in Nostyra. Use ROMs you
   own. This page does not appear if the data folder already holds a library.
4. Start Nostyra. It opens with these folders, see [First launch on desktop](#first-launch-on-desktop).

The installer asks for the two folders only the first time. It does not ask if Nostyra already knows your data folder
or finds a library of an old version in `%APPDATA%\Nostyra\data`. You can change both folders later in the app's settings.

If an older version is installed, the installer offers **Uninstall before installing**. Keep that choice: the old
version's uninstaller opens first, and the installer goes on when it is done. Leave its
**Delete the application data** checkbox empty (see [Uninstall](#uninstall)). Only the program is replaced, and the
data folder stays. If the same version is installed, choose **Add/Reinstall components** to repair it or
**Uninstall Nostyra** to remove it.

Do not install into the folder of a portable copy: Nostyra would stay portable there and keep using that copy's `data`
folder.

For a silent install, run the installer with `/S`. It uses the suggested data folder and sets no ROM folder.

### Uninstall

Close your game, then remove Nostyra in Windows **Settings → Apps → Installed apps**. Your data folder with the
library and saves always stays, and so does `%APPDATA%\Nostyra\config`, which remembers where the data folder is. If
you install Nostyra again, it goes on with the same library.

The uninstaller has a checkbox **Delete the application data**. It removes only what the app's window keeps for itself
(the WebView cache and small things such as the last settings page you opened) and the remembered install folder. It
does **not** delete games, saves or settings. To remove your library, saves and settings too, delete the data folder
yourself. Your ROM folder is never touched.

### Portable ZIP

1. Optional: right-click the zip → **Properties** → tick **Unblock** → OK, before extracting. This clears the
   "downloaded from the internet" mark, so the extracted files do not inherit it and the SmartScreen warning
   usually does not appear.
2. Extract the zip to a folder you can write to (not `C:\Program Files`) and run `Nostyra.exe`.

Your data is in the `data` folder beside `Nostyra.exe`, unless you choose another one. To remove Nostyra, delete the
folder; move `data` somewhere else first if you want to keep your saves.

## Other platforms and updates

**iOS (iPhone and iPad, iOS 16+):** install from the
[App Store](https://apps.apple.com/app/nostyra/id6849864456) (free, no ads or in-app purchases) or build from source (see [iOS development build](deployment-guide.md#ios-development-build)).
Add a ROM folder from the Files app in **Settings → Library → ROM folders**; Nostyra keeps saves in
app-private storage and optionally syncs them via Google Drive or a shared Files folder (such as iCloud Drive).
On iPhone, toggling the hardware silent switch mutes game audio. To view the bundled licences, open
**Settings → App → About → Open-source licences**.

**Updates.** When a newer release with the Windows portable zip is out, the launcher shows a banner at the
top of the window: **Open release page**, **Skip this version** (hidden for good, a later version shows
again) or **Later** (hidden until the next start). **Settings → Updates** shows your version, the
**Check for updates at startup** toggle and **Check now**. To upgrade an
installed Nostyra, close it, then download the new [installer](#installer) and run it; it does not ask for your folders
again. To upgrade a portable copy, download the new zip and extract it over your Nostyra folder. Either way your games,
saves and settings are kept. The check is one GitHub API request at most once a day, with the user agent `Nostyra/<version>` and nothing else (see [Privacy](../README.md#privacy));
`NOSTYRA_OFFLINE=1` turns it off.

**What's New**, below Library, lists what changed in the version you have since the one before it, in every edition. Choose
an entry to read more about it. Only changes that apply to your device are shown.
A line at the top of Home points to it after an update; **Close** hides that line until the next version.

<a id="cloud-saves"></a>**Cloud saves** (desktop, Android, iOS and, with a local folder, [Nostyra Online](#cloud-saves-in-the-browser), experimental). **Settings → Online → Cloud saves** syncs saves for all desktop systems through
**Google Drive** (sign in in your browser; on iOS, via the system sign-in sheet; Nostyra only sees the files it creates, in a visible **Nostyra**
folder). **Local folder** sync supports all systems through a folder your OneDrive / Dropbox / iCloud Drive desktop app
(or a network share, or an iCloud Drive / On My iPhone folder in Files on iOS) already syncs (Nostyra keeps its copy in `<folder>/nostyra-cloud/`).
Saves download before a game starts and upload after you quit (on iOS, if you leave the app right after quitting, iOS grants a short background grace period and any unfinished upload retries the next time you open Nostyra). The launcher shows the upload status
and dismisses the result after 5 seconds. There is also a background pass at start
(**Sync when Nostyra starts**) and **Sync now**; a slow or missing folder never holds a game more than ~15 s.
On desktop, **Also sync save states** (default on) adds slots and the resume point. When you turn it on again, the
states from your other devices are downloaded; if a state was changed here meanwhile, Nostyra asks which copy to keep.
Android and iOS always sync slots 0–9 and the resume point: those of the
[Nostyra cores](#choosing-an-emulator-core-experimental) for every system, and those of the other cores of SNES, Mega Drive /
Genesis, Master System, Game Gear and SG-1000. Local slots are shared across accounts. The states of the newest consoles are
large, so before a game the in-game save is downloaded first: if the time runs out during a state, you play with the newest
save, and the state follows after the game. In-game saves of every system sync, too: the memory cards of the Dreamcast,
of [Nostyra GameCube](#nostyra-gamecube-experimental) and of [Nostyra PS2](#nostyra-ps2-experimental), the
[saves of a Wii game](#wii-games-with-nostyra-gamecube-experimental) (not the files of Dolphin and PCEE2), and the saves of a PSP game. A PSP save has several files, and they always move together. Updates and add-ons (DLC) of PSP
games sync between computers only. When you first turn cloud saves on on a phone, the PSP saves already on it are
copied into those of the account.
Web states and the states of all other cores are excluded on mobile. If you left a game on two devices before they
synced, the newer resume point wins without a question, and the older one goes to the backups below. PCEE2's PS2 memory cards sync between
computers with any PS2 game through Google Drive or Local folder. Per-game settings and files over 256 MiB do not sync. A save
changed on both devices opens a dialog (**This PC** / **Cloud** / **Play without syncing**); the other copy goes to
`<data folder>/cloud/backups/` (last 5 per game). Builds from source get Google Drive only
when `NOSTYRA_GOOGLE_CLIENT_ID` / `NOSTYRA_GOOGLE_CLIENT_SECRET` (desktop) or `NOSTYRA_GOOGLE_IOS_CLIENT_ID` (iOS) are set at build
time. **Sign out** removes the sign-in on this device. To disconnect all devices, remove Nostyra's access in Google Account → Security → Third-party apps & services.

**Share saves with Android or iOS through a folder**

1. On Android, pair two dedicated folders in a sync app such as Syncthing. On iOS, choose a shared folder in **iCloud Drive** (or **On My iPhone**; third-party Files providers may not support persistent folder bookmarks) and keep its contents downloaded offline on each device. Keep your live desktop `saves/` folder outside the sync folder.
2. Choose **Local folder** on desktop. Select the paired folder that will contain `nostyra-cloud/`.
3. On Android or iOS, open **Settings → Online → Cloud saves**. Turn off the current destination if necessary.
   Select **Local folder → Choose folder** and grant read and write access to the paired folder.
   Confirm any change of save owner. Mobile keeps the working saves in app storage even with sync off.
4. After quitting, let Nostyra and then the sync app (or iCloud Drive) finish before playing on another device.
   If files are still arriving, wait and press **Sync now**. If access expires, choose the same folder again.

Only Nostyra understands the folder format. Mobile skips games it cannot play.

## Nostyra Online (web edition)

The same launcher in the browser at **https://nostyra.com/play**: pick your ROM folder, browse the library
and play in the page on Nostyra's own cores or, if you choose them, on those of
[EmulatorJS](https://emulatorjs.org) 4.2.3 (self-hosted, GPL-3.0). Nothing is
uploaded: the site is static files, your ROMs and saves stay on your computer, unless you turn on
[cloud saves](#cloud-saves-in-the-browser).

- **Browsers:** desktop **Chrome or Edge** 122+ (Opera usually works). It needs the File System Access folder
  picker: Firefox, Safari, phones and tablets get a "use Chrome or Edge on a computer" page; Brave ships the
  picker turned off (turn on `brave://flags/#file-system-access-api`, restart Brave).
- **Systems:** NES, SNES, Game Boy, Game Boy Color, Game Boy Advance, Mega Drive / Genesis, Master System,
  Game Gear, SG-1000, PlayStation (multi-disc `.m3u`: disc 1 only; with PCSX ReARMed prefer `.chd` for big discs),
  Atari 2600, Atari 7800, Atari Lynx (with Handy, save states only: the cartridge EEPROM is not synced with the
  desktop), Nintendo 64, Nintendo DS, Dreamcast (not `.cdi`), PSP, PlayStation 2, GameCube and Wii (not `.wia`, `.wbfs`
  and `.elf`). Games in those left-out formats are counted ("N games need the desktop app") but not listed.
- **Nintendo 64, Nintendo DS, Dreamcast, PSP, PlayStation 2, GameCube and Wii** play on Nostyra's own cores; there is no other core to choose in the
  browser. Some Dreamcast games are [too heavy for full speed](#nostyra-dreamcast-experimental) there, and PSP games have
  [limits](#nostyra-psp-experimental) of their own. GameCube, Wii and PlayStation 2 games need [WebGPU](#nostyra-gamecube-experimental) and a fast computer. On the DS the mouse, a finger or a pen touches the lower screen, and the bar with the buttons is at the top. Not in the
  browser: closing the lid of the DS, rumble and the core options of the desktop's pause menu, except how you hold a
  [Wii Remote](#wii-games-with-nostyra-gamecube-experimental).
- **Nostyra's own cores (Experimental)** play by default. For the 13 other systems, Settings → Gameplay → Core per
  system offers the EmulatorJS core beside ours. In-game saves go on in both; before the first switch they are copied to
  `<file>.before-import-<core>`. With our cores the browser and the desktop app also share **save states** and the
  resume point, PlayStation memory card 2, the four Dreamcast cards, the cards of Nostyra GameCube and Nostyra PS2, the saves of PSP and Wii games and Lynx cartridge saves, if both use the same Data folder and the same
  core. The choice itself is shared as well: what you pick in the desktop app also plays here (on the Nintendo 64, the DS,
  the Dreamcast, the PSP, the PlayStation 2, the GameCube and the Wii the browser always plays our core). With our cores discs start at once,
  because only the parts the game asks for are read. The bar at the bottom (move the mouse) has Pause, Save state,
  Load state, Reset, Mute and Full screen. Not yet: changing discs, rumble.
- **Data folder (saves, settings, controls, BIOS):** the first run asks where to keep it — **browser
  storage** (nothing to set up, only in this browser profile, lost when the site's data is cleared) or **a
  folder on this PC**. Choose the desktop app's Data folder to share in-game saves (`save.srm`, `rtc.bin`),
  settings, controls and BIOS files with the desktop app. A new desktop install already uses
  `Documents\Nostyra`, which the browser can open. Chrome refuses folders inside **AppData** ("contains system
  files"), so an install made by v0.2.0 or earlier (`%APPDATA%\Nostyra\data`) must move its folder first:
  desktop Settings → Data folder → Change…, e.g. to `Documents\Nostyra`. Switching later from browser storage
  to a folder (Settings → Data folder) copies saves and settings across without overwriting anything.
  Chrome / Edge ask for folder access again on later visits unless you choose "Allow on every visit".
- **Not shared:** library, play history, favourites and covers (each edition keeps its own) and the save states
  of the EmulatorJS cores (they are `web-slot0..9` / `web-auto` in the same game folder; the desktop never lists them and
  the browser never loads desktop states). With the EmulatorJS cores, a browser save whose size differs from the desktop's file is kept
  as `save.web.srm`, which the desktop does not read. Play time from the browser joins the desktop's history
  once the desktop has scanned that ROM; a desktop app of v0.2.0 or earlier discards those browser play
  records, so update it first.
- <a id="cloud-saves-in-the-browser"></a>**Cloud saves (Experimental):** Settings → Online → Cloud saves → **Local folder**, then
  choose the folder that your other devices use, the one that holds `nostyra-cloud/` (for example a folder of iCloud Drive,
  OneDrive, Dropbox or Syncthing on this computer). In-game saves, save states, resume points and the choice of cores then go between
  the browser, computers and phones, for every system, by the rules of [the other editions](#cloud-saves): before a game,
  after it, when the page opens and on **Sync now**. The browser asks for access to the folder again on later visits, as for
  the others. Stay on the page until it says **Saves synced**: a page that is closed cannot go on uploading, and
  the rest follows at the next visit. Google Drive without its folder on the computer is not possible in the browser yet. This needs
  Chrome or Edge 137 or newer; in older ones the section is not shown.
- **Desktop app only** (shown disabled): core downloads, shaders, scaling modes, run-ahead, rewind,
  RetroAchievements, logs and bug reports, show in folder, memory-card import, PlayStation memory card 2 with
  PCSX ReARMed, the F2 slot picker. **Play online** shows on the same games as in the desktop app, but it only opens a
  notice ("Online co-op is available in the Nostyra desktop app only") with a link to https://nostyra.com/download/.
- **Do not play the same game in the browser and the desktop app at the same time:** the last one to save
  wins (PSP saves are [kept beside each other](#nostyra-psp-experimental) instead). In-game saves are written every 30 s
  while playing and on Exit game, so closing the tab mid-game can lose up to the last 30 s of in-game progress. PSP
  saves are written as soon as the game has saved. One Nostyra Online tab at a time: a second tab says it is
  already open.
- **Controls:** keyboard and standard-layout pads (Xbox, PlayStation, most others) use the same bindings as
  the desktop (Settings → Controls edits the shared files). Esc or the Guide button: tap = pause / resume,
  hold 1 s = exit the game. **PlayStation pad does nothing?** Steam (PlayStation controller support in Steam
  Input) or DS4Windows / HidHide hides it from the browser: exit Steam or turn off Steam Input for PlayStation
  controllers, reconnect the pad, then press a button on the page.
- **Licences:** the "Licences and source code" link (first run, Settings → About) lists EmulatorJS and every
  shipped core with its source (Snes9x and Genesis Plus GX are non-commercial: the site stays free, no ads).
  Deploying the site: [docs/web-edition-deploy-guide.md](web-edition-deploy-guide.md).


## ROM ZIP archives

Enable **Settings → ROM folders → Scan ZIP archives** to scan ZIPs containing one
NES, SNES, Mega Drive/Genesis, Master System, Game Gear, SG-1000, GBA, Atari 2600 (`.a26`),
Atari 7800 (`.a78`) or Atari Lynx (`.lnx`, `.lyx`, `.o`) ROM. A `.bin` inside a ZIP is checked only as a
Mega Drive ROM (Atari `.bin` files are listed only when loose, see [Atari](#atari-2600-7800-and-lynx)): unzip
it or rename it to `.a26` / `.a78`. The ROM may be in a subfolder alongside documents. ZIPs with several ROMs, ROMs of
other systems (e.g. arcade sets) or nested archives are skipped quietly; a damaged ZIP,
an unsafe member name or a ROM compressed with anything but standard Deflate (or a
password) is listed as a scan problem. The option is off by default;
changing it rescans the library. Turning it off keeps already scanned ZIP games
playable and still detects archives that were deleted.

Play extracts only the ROM to temporary storage and cleans it up when the session
ends. Saves, game settings and play history use the original archive identity;
the source ZIP is never modified. Soft patches go beside the ZIP with the same
basename (for example, `Game.zip` and `Game.ips`).

## Logs and bug reports

The launcher writes `<data folder>/logs/launcher-YYYYMMDD-HHMMSS.log` each time it starts, and every game
session writes `runner-YYYYMMDD-HHMMSS-<system>.log` (the game runner also keeps printing to stderr; the
error toast's **Details** shows its last lines). Timestamps are local time. Each file stops at 10 MiB with a
`log truncated (size limit)` line. Old files are deleted automatically at every launcher and game start: the
newest 10 launcher logs and 30 game logs are kept, any log older than 14 days and any bug-report zip older
than 7 days is removed. `NOSTYRA_LOG` (EnvFilter syntax, e.g. `set NOSTYRA_LOG=debug`) changes the level for
both, then `RUST_LOG`; the default is `info`. Changing the data folder starts a fresh `logs/` in the new
folder (old logs are not moved).

To report a bug: **Settings → About → Logs → Create bug report** (or **Create bug report** on a game's error
toast). It writes `<data folder>/logs/nostyra-bug-report-YYYYMMDD-HHMMSS.zip` with the current and previous
launcher logs, the 5 newest game logs and `system-info.txt` (Nostyra version, Windows version, data-folder
kind portable / default / custom, installed cores and versions), opens the folder with the zip selected and
shows "Bug report saved — attach it to your GitHub issue". Any `token` / `password` / `t=` value, and any netplay
room code, room token, ICE server list / relay credential or `candidate` line, is scrubbed from the copied logs
as a safety net. **Open logs folder** opens `logs/` itself.

## First launch on desktop

If you used the Windows installer, the data folder is already set, and Nostyra starts with step 2. A ROM folder that you
chose in the installer is added and scanned at the first start; if it is no longer there, Nostyra asks for one.

1. **Data folder**. Select **Continue** to use the suggested location (the `data` folder beside
   `Nostyra.exe` in the Windows portable ZIP, or `~/Documents/Nostyra` on a new macOS install).
   To reuse a previous library, choose **Browse…** and select the folder containing `nostyra.db`
   and `artwork/`. **Use folder and restart** opens that library in place, including its cached
   artwork, saves and settings. Keep that folder when removing the older app.
   Nostyra warns you if you pick the folder of your cloud saves (the one that contains `nostyra-cloud`): choose another.
2. **ROM folder**. If all saved folders are readable, Nostyra opens the library automatically.
   For a new library, choose **Choose ROM folder** to start scanning. If a saved folder is
   unavailable, use **Change…** to reconnect it or **Skip for now** to keep its path for next time.

## Your ROM folder

**iPhone and iPad.** Tap **Choose folder** and select a folder in Files. Use
**Settings → Library → ROM folders → Add ROM folder** for additional folders. Nostyra remembers
each folder and scans its subfolders. Keep external drives connected while scanning
or playing. Scanning iCloud Drive can download games, so allow time and free space.

If a folder becomes unavailable, reconnect the drive or sign in to its provider
in Files and tap **Rescan library**. If access has expired, remove the folder from
Nostyra and choose it again. Removing it leaves the original files intact.
Some providers cannot keep folder access between launches. Try **On My iPhone**,
**On My iPad** or **iCloud Drive** instead.

**Large games (desktop).** A scan lists PlayStation, Dreamcast, PSP and DS games over 32 MB by what the
beginning of the file says, so they show up at once, also from a slow drive. The files are read whole
afterwards, in the background, one at a time; this pauses while you play or scan. Until a game has been read,
its saves and settings are not shown, and a translation or hack may carry the original's cover and details.
Press **Play** on such a game and Nostyra reads it first and shows how far it is. This is needed once per game.
Games that you move to another folder or drive, with the same name and date, are recognised without reading them
again.

Add one folder (or several) in the launcher. Organise it any way you like: `ROM/SNES`,
`ROM/NES`, `ROM/Favorites`, everything mixed — folder names are never used. Each file is
classified by its extension and content: `.sfc` / `.smc` = Super Nintendo, `.nes` with an
iNES header = NES (a `.nes` without a header is listed as not scanned), `.gb` = Game Boy and
`.gbc` = Game Boy Color (both need the cartridge header logo bytes), `.gba` = Game Boy
Advance (needs the ARM branch at its start). A `.gb` renamed to `.gbc` (or back) still plays
but is not identified (the No-Intro DATs name them by extension). No BIOS is needed; mGBA
uses `gb_bios.bin` / `gbc_bios.bin` / `gba_bios.bin` from `system/` if you add them. PlayStation
discs are recognised by their content too (see [PlayStation](#playstation)), and so are Sega
files (see [Sega](#sega-mega-drive-master-system-game-gear-sg-1000)), Nintendo 64 files (see
[Nintendo 64](#nintendo-64)), Dreamcast discs (see [Sega Dreamcast](#sega-dreamcast)), PSP games (see
[Sony PSP](#sony-psp)), DS games (see [Nintendo DS](#nintendo-ds)), GameCube / Wii discs (see
[Nintendo GameCube and Wii](#nintendo-gamecube-and-wii)), Atari cartridges (see
[Atari](#atari-2600-7800-and-lynx); a loose `.bin` counts as Atari 2600 / 7800 only when the bundled DAT knows
it) and PlayStation 2 discs (see [PlayStation 2](#sony-playstation-2)). Moving a ROM to
another folder or renaming it keeps its play time, favorite, edited metadata, saves and
per-game settings. No emulator core has to be downloaded: Nostyra's own cores come with the app. If you
[choose another core](#choosing-an-emulator-core-experimental) on desktop, the first Play with it offers the download
(also in Settings → Emulator cores).

On desktop, choose **Delete game** in a Library card's menu or on the game's **Detail** page.
The confirmation lists the ROM files that will be permanently deleted. Related disc files are
included when they are inside the registered ROM folder and no other library entry uses them.
A game subfolder is removed when deleting the game leaves it empty. Registered ROM folders stay in place.
A ZIP can be deleted through the launcher when it contains one file. Nostyra removes the game's
library entry, cached artwork and per-game settings. Together with its local cloud sync records,
save data is kept by default. Check **Also delete save data** to remove them. Cloud copies and
save data or settings shared with another copy stay in place.

## Playing

```sh
cargo run -p nostyra-runner -- --core cores/snes9x_libretro.dll --rom path/to/game.sfc
cargo run -p nostyra-runner -- --core cores/mesen_libretro.dll --rom path/to/game.nes --system nes
cargo run -p nostyra-runner -- --core cores/mgba_libretro.dll --rom path/to/game.gba --system gba
cargo run -p nostyra-runner -- --core cores/pcsx_rearmed_libretro.dll --rom path/to/game.cue --system psx
cargo run -p nostyra-runner -- --core cores/mupen64plus_next_libretro.dll --rom path/to/game.z64 --system n64
cargo run -p nostyra-runner -- --core cores/flycast_libretro.dll --rom path/to/game.gdi --system dreamcast
cargo run -p nostyra-runner -- --core cores/ppsspp_libretro.dll --rom path/to/game.iso --system psp
cargo run -p nostyra-runner -- --core cores/melondsds_libretro.dll --rom path/to/game.nds --system nds
cargo run -p nostyra-runner -- --core cores/dolphin_libretro.dll --rom path/to/game.rvz --system gc
cargo run -p nostyra-runner -- --core cores/handy_libretro.dll --rom path/to/game.lnx --system lynx
cargo run -p nostyra-runner -- --core cores/pcee2_libretro.dll --rom path/to/game.iso --system ps2   # needs a BIOS in <data>/system/pcsx2/bios/
```

Default keyboard: arrows, Z = B, X = A, A = Y, S = X, Q/W = L/R, E/R = L2/R2, Enter = Start,
tap Right Shift = Select; on systems with analog sticks (Nintendo 64, Dreamcast, PSP, GameCube, Wii, PlayStation 2, and PlayStation with Nostyra PS1) I/J/K/L = left stick and
T/F/G/H = right stick (on the DS T/F/G/H move the touch cursor). Gamepads work out of the box (SNES layout by position).
While playing on desktop, hold **either Shift** and a bound gameplay key to repeat that input
(3 frames pressed, 3 frames released). Release the gameplay key or both Shift keys to stop
repeating. Right Shift sends Select on release when used on its own.
Default hotkeys: F1 save state, F2 select slot (opens the slot grid: arrows / D-pad
move, Enter / A use that slot, Esc / B cancel), F3 load state,
F11 fullscreen, F10 pause menu, P turbo A on / off (every system: player 1's A
button presses itself 3 frames on / 3 off, about 10 times a second, until P again;
"Turbo A: On/Off" on screen; off at each start). Buttons and hotkeys are rebindable (see
[Controls](#controls-and-hotkeys)); Esc, pad Guide and Select+Start held 0.5 s always
open the pause menu:
resume, save / load state with a thumbnail grid, reset game (soft reset, asks
"Reset game?", No by default; in-game saves kept), options (shader, scaling,
run-ahead, rewind; "Save for this game" / "Save as default" write the changed keys
to the game / global config layer, "Reset game settings" removes the game's keys), quit (asks "Quit game?", No by default).
Arrows / D-pad move, Enter / A confirm, Esc / Backspace / B back. The game is paused
while the menu is open (play time keeps counting). Closing the window (Alt+F4) quits
at once, SRAM saved (and a resume point, see [Resume](#resume)). Hold `` ` `` (key left of 1) or R2 on a gamepad to
fast-forward (uncapped speed, audio muted). With `rewind.enabled = true` in a
config layer (off by default), hold Backspace or L2 to rewind (2× speed, audio
muted; `rewind.buffer_mb`, default 64, or 256 with the
Nostyra N64 core, caps the history). **PlayStation with the Nostyra PS1 core:** loading a
state and rewinding also take both memory cards back to that time, see
[Nostyra PS1](#nostyra-ps1-experimental). The window title shows the current slot
and result, and F1–F3 also
show a short status ("Slot 3 · Saved") in the bottom-left of the picture for 3 s.
Options: `--fullscreen`, `--audio-sync` (force audio-paced timing; auto-selected on
non-60 Hz displays), `--state-slot N` (starting slot, 0-9), `--load-state N` (start
from slot N and make it current; an empty or incompatible slot shows an error and the
game starts normally; not combinable with `--state-slot`), `--load-state auto` (start
from the resume point; "Resumed", or "Could not resume" and a normal start),
`--data-dir DIR`.
Saves live in the data folder. Windows portable defaults to `./data`. The Windows installer asks for the folder
([suggestion](#installer): `Documents\Nostyra`, or `C:\Users\<name>\Nostyra` if OneDrive syncs Documents).
Other new desktop installs use `Documents\Nostyra` (`~/Documents/Nostyra` on
macOS / Linux); an install made by v0.2.0 or earlier keeps its old folder (`%APPDATA%\Nostyra\data`) as long as
its library database is there — nothing is moved for you. Settings → Data folder → Change… picks another
folder, optionally moving the data there, and restarts; it warns you, too, about the folder of your cloud saves. The web edition (Nostyra Online) can share this
folder (pick it in its Settings → Data folder) to use the same in-game saves, settings, controls and BIOS
files; Chrome cannot open folders inside AppData, so Settings shows a hint to move an AppData folder
(e.g. to `Documents\Nostyra`). The save states of its EmulatorJS cores stay apart (`web-slotN.*` / `web-auto.*`, never
offered by the desktop app); those of Nostyra's own cores are shared, and play time from the browser is added to the desktop's history once the desktop has
scanned that ROM. Do not play the same game in both at once. Layout:
one folder per game, `saves/<system>/<ROM name> [<ID>]/` (`snes`, `nes`, `gb`, `gbc`, `gba`, `n64`, `genesis`,
`sms`, `gg`, `sg1000`, `psx`, `ps2`, `dreamcast`, `psp`, `nds`, `gc`, `wii`, `atari2600`, `atari7800`, `lynx`),
holding `save.srm`, `rtc.bin` (cartridge clock of Game Boy games with one, e.g. Pokémon
Gold, so the in-game time keeps running while the game is closed) and
`slotN.state` (+ `.json`, and a `slotN.png` thumbnail of the game picture, without
on-screen text or shader), plus `auto.state` / `.json` / `.png` for the resume point
(`nostyra-slotN.*` and `nostyra-auto.*` with a [Nostyra core](#choosing-an-emulator-core-experimental));
`system/` for BIOS files; `temp/staged-content/` holds a short-lived copy of a patched or long-path
ROM for cores that only open files by path (removed when the game closes). A `save.srm` shorter than the core's save memory loads as is (mGBA
reports 128 KiB for a GBA game until it first touches its save chip); one longer than it is
kept as `save.srm.bak` before the next save trims it. `<ID>` is the first 8 hex digits of the
game's SHA-1 (e.g. `Chrono Trigger (USA) [6B47BB75]`): the folder is found by that id, so renaming
or moving the ROM keeps its saves, and you may rename the name part yourself (keep ` [<ID>]`). A
soft-patched game shares the original's folder; all discs of a PS1 `.m3u` game share one. Folders
from older versions (`<ROM name>` only) get their id the next time the launcher starts.
Soft-patching: put patches with the ROM's file name next to it (`Game.sfc` +
`Game.bps` / `.ups` / `.ips`) and they are applied in memory at start, the ROM file
is never modified. Several patches chain in this order: `.bps`, `.bps1`, `.bps2`, …,
then `.ups`, `.ups1`, …, then `.ips`, `.ips1`, … (numbering stops at the first gap);
each patch must be made for the output of the one before. Saves are shared with the
unpatched game (same ROM name). If any patch in the chain fails (e.g. made for a
different ROM) the game starts unpatched; the title shows `[IPS patch]`,
`[3 patches]` or `[patch failed]`.
CRT / LCD shaders: `video.shader` in the config files (`none` by default, or `crt-easymode`,
`crt-geom`, `crt-lottes`, `zfast-lcd` for handhelds, or an absolute `.slangp` path). The preset builds in the
background (plain picture meanwhile); a bad preset keeps the plain picture and shows
"Shader failed". Bundled presets are looked up in `--shaders-dir DIR` (the launcher passes
its copy), then `NOSTYRA_SHADERS`, then `shaders/` next to the runner, then (debug builds)
`third-party/slang-shaders`. A standalone release runner needs `NOSTYRA_SHADERS` set to
that folder (or a copy at `shaders/` beside the exe). librashader's on-disk shader
cache only works on Vulkan (`PIPELINE_CACHE`), so on DX12/Metal each preset is rebuilt
at start (≈ 0.3–1 s in release, picture kept meanwhile).
Run-ahead (`latency.run_ahead_frames` = 1 or 2) hides 1–2 frames of the game's own
input lag by emulating ahead and rolling back each frame (single instance); it is off
while fast-forwarding, rewinding or in the menu, and refused (with rewind) for cores whose save
states are incomplete, not frame-exact or too large (Nintendo 64 with Mupen64Plus-Next, Dreamcast, PSP, GameCube, Wii,
PlayStation 2); the pause menu shows the reason. On the Nintendo DS with melonDS DS run-ahead is allowed but too heavy
for most PCs (one run-ahead frame costs about 18 ms, more than a whole 60 Hz frame), so expect dropped frames; rewind
works normally. `--print-config` prints the effective settings as JSON (after the core and ROM load;
the core may print its own text after it) and exits.

Launcher mode: `--ipc` (JSON events on stdout + a pending play-session file under
`<data>/sessions/pending/`); `--probe-core <lib>` checks a core and prints its identity.
Exit codes: 0 ok, 2 bad arguments, 3 core failed to load, 4 ROM failed to load (the error line carries the
core's own reason when it gives one, e.g. "ROM isn't valid"; the launcher says "This game file could not be loaded"),
5 runtime error, 6 the core needs graphics this PC cannot provide (OpenGL 3.3).

### Choosing an emulator core (experimental)

Games play on cores written for Nostyra unless you choose otherwise. These cores are new and still being tested, so on
desktop every system keeps a second core, the one that Nostyra used before: **if a game does not run, choose that one**.
On Android, iOS and the web you can choose for thirteen systems: the Nintendo 64, the Nintendo DS, the Dreamcast, the PSP,
the PlayStation 2, the GameCube and the Wii have only the Nostyra core there.

| System | Other core | Nostyra core (default) |
|---|---|---|
| SNES | Snes9x | Nostyra SNES |
| NES | Mesen | Nostyra NES |
| Game Boy, Game Boy Color | mGBA | Nostyra GB |
| Game Boy Advance | mGBA | Nostyra GBA |
| Mega Drive / Genesis, Master System, Game Gear, SG-1000 | Genesis Plus GX | Nostyra Sega |
| Atari 2600, Atari 7800 | Stella, ProSystem | Nostyra Atari |
| Atari Lynx | Handy | Nostyra Lynx |
| PlayStation | PCSX ReARMed | Nostyra PS1 |
| Nintendo 64 | Mupen64Plus-Next (desktop only) | Nostyra N64 |
| Nintendo DS | melonDS DS (desktop only) | Nostyra DS |
| Dreamcast | Flycast (desktop only) | Nostyra Dreamcast |
| PSP | PPSSPP (desktop only) | Nostyra PSP |
| GameCube | Dolphin (desktop only) | Nostyra GameCube |
| Wii | Dolphin (desktop only) | Nostyra GameCube |
| PlayStation 2 | PCEE2 (desktop only) | Nostyra PS2 |

- **Switch**: on the game's page below **Play**, in the window that opens when you press Play, or in **Settings →
  Emulation** under **Core per system**. It is one choice, for all games of the system, and counts from the next Play.
  Nostyra cores come with the app; on desktop the other cores are downloaded the first time you play with them.
  The **(i)** beside the notice explains why Nostyra has cores of its own and what to expect of them.
- **When Play asks**: with a resume point, as always. Without one it asks for the core if **Resume** (Settings →
  Gameplay) is set to ask, or if the other core has kept save states of the game. If it is set to never resume, and in
  achievement hardcore, the game starts at once.
- **If you played before these cores became the default**: a system for which you never chose a core now plays on the
  Nostyra core. Your in-game saves go on there, with the exceptions below. Your save states and resume points are kept
  for the other core: choose it to use them.
- **In-game saves are shared**: a save made in the game itself goes on in the other core, both ways. There are three
  exceptions: PPSSPP loads the saves of Nostyra PSP, but not the other way round ([why](#nostyra-psp-experimental));
  Nostyra GameCube takes over Dolphin's saves only once ([how](#nostyra-gamecube-experimental), also for
  [Wii games](#wii-games-with-nostyra-gamecube-experimental)); and Nostyra PS2 starts each game with a copy of PCEE2's
  memory card and then keeps its own
  ([more](#nostyra-ps2-experimental)).
- **A backup comes first**: before a game's save meets another core for the first time, Nostyra copies it in the
  game's save folder as `<file>.before-import-<core>`, for example `save.srm.before-import-nostyra_snes`. There is one
  copy per core, made the first time only and never renewed. To return to it, quit the game and put the copy in place
  of the save file (a few NES games by Bandai need more, see below, and so do [PSP saves](#nostyra-psp-experimental)). On phones these copies are inside the app's
  private storage.
- **Save states are separate**: slots and the resume point of one core cannot be loaded by the other. They are kept:
  **Save states** on the game's page says how many the other core has, and they are back when you switch back.
- **When the chosen core is missing** on a device, the game starts with the system's other core and Nostyra tells you once.
  Settings shows "not available". Your choice and the save states are kept for when the core is back.
- **Several devices**: with cloud saves on, your choice follows to your other devices. If two devices changed the
  same system, the later change wins without asking. If an older one ever comes back, for example because a device's
  clock is wrong, pick the core again.
- **Online co-op**: see [which core plays](#online-co-op-netplay). Both sides need the same Nostyra version.

Known limits:

- **PlayStation: a save state of Nostyra PS1 holds both memory cards.** Loading one, Continue and rewinding take the
  cards back to that time, and what you saved in the game since then is gone. PCSX ReARMed does not do that. Read
  [Nostyra PS1](#nostyra-ps1-experimental) before you load an old state.
- **Nintendo 64 and Nintendo DS: a save state of the Nostyra core holds the in-game save**, too. Loading one, Continue
  and rewinding take it back to that time. See [Nostyra N64](#nostyra-n64-experimental) and
  [Nostyra DS](#nostyra-ds-experimental).
- **Dreamcast: a save state of Nostyra Dreamcast holds all four memory cards.** Loading one or Continue takes them back
  to that time. See [Nostyra Dreamcast](#nostyra-dreamcast-experimental).
- **GameCube: a save state of Nostyra GameCube holds the memory card**, and what you save there does not reach Dolphin.
  Read [Nostyra GameCube](#nostyra-gamecube-experimental) before you switch. The same is true of
  [Wii games](#wii-games-with-nostyra-gamecube-experimental) and their saves.
- **PlayStation 2: a save state of Nostyra PS2 holds the memory card**, and the card is not the one PCEE2 uses.
  Read [Nostyra PS2](#nostyra-ps2-experimental) before you switch.
- **PSP: encrypted games and saves cannot be read** with Nostyra PSP.
  Read [Nostyra PSP](#nostyra-psp-experimental) before you switch.
- **SNES games with a clock in the cartridge** (a handful): each core keeps its own time. The save itself is shared.
- **Lynx games with the largest save chip** (2 KiB): Handy reads only the first half of the save, so going back to
  Handy may lose the second half. The first time you go back, the whole save is kept in
  `content.eeprom.before-import-handy`. Later returns make no new copy: copy `content.eeprom` to another folder
  yourself first, or stay with Nostyra Lynx (on a phone, always stay with it).
- **PAL (European) NES and Atari games**: when the game file does not say it is PAL, the Nostyra cores look for
  `(Europe)`, `(E)` or `(PAL)` in its name. On phones and inside ZIPs they cannot see the name, so such a game may run
  too fast.
- **A few Japanese NES games by Bandai** keep their save on a special chip (EEPROM), and Mesen stores it in a file of
  its own, `<ROM name>.eeprom256` or `.eeprom128`. Nostyra NES keeps that file and `save.srm` the same, and the newer
  of the two counts. The other one is kept as `<file>.before-import-older`. This matters when you play on several
  devices:
  - Phones and the browser sync only `save.srm`, which Mesen neither reads nor writes. Between Mesen on a computer
    and another device, open the game once with Nostyra NES on that computer and quit, in both directions. On the
    phone, play these games with Nostyra NES, too.
  - Do this before you open the game in Mesen: Mesen rewrites its file whenever a game closes, even if you did not
    save. Its older progress then counts as the newer one.
  - When a computer downloads both files in one sync, as a new computer does, it may load the older one. The other
    one is again kept as `<file>.before-import-older`.
  - To return to a kept copy, quit the game and move both files, `save.srm` and the `.eeprom` one, to another folder.
    Otherwise the newer of them is loaded again. Then put the copy in the save folder under its name without
    `.before-import-…` and open the game once with Nostyra NES, which writes both files again.
- **Older desktop versions of Nostyra** do not know the Nostyra cores' save states. They sync them like any other
  file, also with **Also sync save states** off, and cannot load them.
- **Versions before 0.8.0 call a save state of a newer version damaged**, also one of the released cores: the files
  are packed now. Update Nostyra on every device that you sync. States made by older versions still load.

### Gameplay settings (config files)

Plain TOML files under `<data dir>/config/` (`%APPDATA%\Nostyra\data\config` on Windows),
lowest precedence first: `global.toml`, `system/<system>.toml` (`snes`, `nes`, `gb`, `gbc`, `gba`, `n64`,
`genesis`, `sms`, `gg`, `sg1000`, `psx`, `ps2`, `dreamcast`, `psp`, `nds`, `gc`, `wii`, `atari2600`, `atari7800`, `lynx`), `core/<core>.toml` (`snes9x`, `mesen`, `mgba` — shared by `gb`, `gbc`
and `gba`, `mupen64plus-next`, `genesis_plus_gx` — shared by the four Sega systems, `pcsx-rearmed`, `flycast`, `ppsspp`, `melonds_ds`, `dolphin-emu` — shared by `gc` and `wii`, `stella`, `prosystem`, `handy`, `pcee2`, and `nostyra_snes`, `nostyra_nes`, `nostyra_gb`, `nostyra_gba`, `nostyra_sega`, `nostyra_atari`, `nostyra_lynx`, `nostyra_psx`, `nostyra_n64`, `nostyra_nds`, `nostyra_dreamcast`, `nostyra_psp`, `nostyra_gamecube`, `nostyra_ps2` for the Nostyra cores), `game/<system>/<ROM name> [<ID>].toml` (same name
as the saves folder). Command-line
flags beat every file. All files are optional; a bad value is ignored with a warning.

```toml
[video]
shader = "crt-geom"      # none (default) | crt-easymode | crt-geom | crt-lottes | zfast-lcd | absolute .slangp path
scaling = "integer"      # aspect (default) | integer | stretch
start_fullscreen = true  # desktop only, default false
graphics = "low"         # normal (default) | low (PlayStation 2) | high (GameCube, Wii; desktop only)
[latency]
run_ahead_frames = 1     # 0 (default) | 1 | 2
[rewind]
enabled = true           # default false
buffer_mb = 64           # 16-512, default 64 (Nostyra N64 core: 256)
[resume]
auto_save = true         # default true: save a resume point on quit and every 1 / 3 min
mode = "ask"             # ask (default) | always | never (launcher only)
[achievements]           # global.toml only (ignored in system / core / game files)
enabled = true           # default true: achievements run while you are logged in
sound = true             # default true: unlock chime
leaderboard_popups = true  # default true
patched_rom_fallback = true  # default true: unknown patched ROM -> original ROM's achievements (softcore)
[input_keyboard]         # RetroPad buttons: b y select start up down left right a x l r l2 r2 l3 r3, stick directions
                         # lstick_up/down/left/right rstick_up/down/left/right (example swaps the default A/B keys)
a = ["KeyZ"]             # 0-2 physical keys (winit KeyCode names); [] = unbound
b = ["KeyX", "Space"]
[input_gamepad]          # positional names: south east west north back start
a = ["south"]            # left_shoulder right_shoulder left_trigger right_trigger
b = ["east"]             # left_stick right_stick dpad_up/down/left/right misc1 …
[hotkeys_keyboard]       # pause_menu save_state select_slot load_state
save_state = ["F5"]      # toggle_fullscreen fast_forward_hold rewind_hold turbo_a_toggle
[hotkeys_gamepad]
save_state = ["right_stick"]   # R3 saves, L3 loads
load_state = ["left_stick"]
```

The launcher edits `global.toml` (Settings → Gameplay defaults) and the game file
(Detail → Settings; "Use default" removes the key); the pause menu's "Save for this
game" / "Save as default" write the same files. App writes keep unknown keys but
**drop comments** in the file they rewrite. The runner reads the files only at start
(last write wins). Detail → Save states lists `slotN` thumbnails with Load (starts the
game with `--load-state N`) and Delete (refused while the game runs); the resume point
comes first as a "Resume point" card (Continue / Delete).

On desktop, enable **Settings → Gameplay → Gameplay defaults → Start games in fullscreen**
to open games in borderless fullscreen. A game's Settings can override this default.

**Graphics** (Settings → Gameplay → Gameplay defaults, on phones Settings → Gameplay → Graphics) makes a few systems faster or sharper.
On desktop and in the browser a game's Settings can override it. It counts from the next start.

- **Low** is for PlayStation 2 games on a device that is too slow for them. While the game falls behind, Nostyra leaves out
  pictures, never two in a row, so that the game and its sound keep their speed. Motion is less smooth then; the pictures you
  see look the same. A device that keeps up shows every picture. It needs the core Nostyra PS2.
- **Normal** shows what the console shows.
- **High** draws GameCube and Wii games at twice the console's resolution. Only the desktop app has it, with the core Nostyra
  GameCube. A resolution that you chose in the pause menu counts more.

Other systems and cores play the same with all three. Online play does not use the setting.
The fullscreen shortcut (F11 by default) still switches modes during play.

### Controls and hotkeys

Edit them in the launcher: Settings → Controls (all games) or a game's Detail →
Settings → Controls (per game: each button or shortcut is "Default" or overridden).
Pick Keyboard or Gamepad, click Add and press the key or pad button (Esc cancels).
Each game button and each of the 9 shortcuts (pause menu, save state, select slot, load state,
fullscreen, fast-forward hold, rewind hold, Turbo A, Nintendo DS lid) takes up to two
inputs. An input already used on the same device moves to the new action ("Z removed
from B"), so the launcher never creates a conflict. Changes apply the next time a
game starts. Gamepad inputs are stored by position (south, east, …) and shown with
Xbox or PlayStation labels after you press a button on that pad; gamepad capture is
unavailable while a game runs. Game buttons are shared by every system; the editor
shows the buttons of one system at a time (NES, GB, GBC: B, A, Select, Start, D-pad; GBA adds
L and R; PlayStation has the full pad with L2 / R2 — Cross = B, Circle = A, Square = Y, Triangle = X — and L3, R3 and the 8 stick rows, which on a computer only Nostyra PS1 uses;
Mega Drive rows read `A (Y)`, `B (B)`, `C (A)`, `X (L)`, `Y (X)`, `Z (R)`, `Mode (Select)`, Start — the
system's button name with the shared RetroPad name in brackets; Master System / Game Gear / SG-1000:
`1 (B)`, `2 (A)`, Start, on the Master System and SG-1000 `Pause (Start)`; Nintendo 64 has 18 rows: `A (B)`, `B (Y)`,
`Z (L2)`, `L (L)`, `R (R)`, Start, D-pad, `Stick Up (Left stick ↑)` … and `C-Up (Right stick ↑)` … — the stick rows have no
gamepad default because the pad's own sticks feed the analog axes); Dreamcast has `A (B)`, `B (A)`, `X (Y)`, `Y (X)`, Start, D-pad, `LT (L2)`, `RT (R2)` and the 4 left-stick rows (the system's button name with the shared RetroPad name in brackets); PSP has `✕ (B)`, `○ (A)`, `□ (Y)`, `△ (X)`, Select, Start, D-pad, `L (L)`, `R (R)` and the 4 left-stick rows `Stick Up` … `Stick Right`; Nintendo DS has B, A, Y, X, Select, Start, D-pad, L, R, `Touch (stick cursor) (R2)`, `Microphone (blow) (L3)`, `Swap screens (R3)` and `Cursor Up` … `Cursor Right` (right stick). GameCube has A, B, X, Y, Start, D-pad, `Z (R)`, `L (L2)`, `R (R2)`, `L (light press) (L3)`, `R (light press) (R3)`, `Stick …` and `C-Stick …` (right stick); Wii has A, B, `Nunchuk C (X)`, `Nunchuk Z (Y)`, `1 (Start)`, `2 (Select)`, D-pad, `− (L)`, `+ (R)`, `Shake Nunchuk (L2)`, `Shake Remote (R2)`, `Home (R3)`, `Nunchuk Stick …` and `Tilt / Point …` (right stick; it tilts the Remote in Dolphin and moves the pointer in Nostyra GameCube). Atari 2600 has `Fire (B)`, `Game Select (Select)`, `Game Reset (Start)`, `Left difficulty A (L)`, `Left difficulty B (L2)`, `Right difficulty A (R)`, `Right difficulty B (R2)`, `Colour (L3)`, `B/W (R3)` and the D-pad; Atari 7800 has `Button 1 (B)`, `Button 2 (A)`, `Reset (X)`, Select, `Pause (Start)`, `Left difficulty (hold = A) (L)`, `Right difficulty (hold = A) (R)` and the D-pad; Atari Lynx has A, B, `Option 1 (L)`, `Option 2 (R)`, `Pause (Start)` and the D-pad; PlayStation 2 has the DualShock 2: `Cross (B)`, `Circle (A)`, `Square (Y)`, `Triangle (X)`, Select, Start, D-pad, `L1 (L)`, `R1 (R)`, `L2 (L2)`, `R2 (R2)`, `L3 (L3)`, `R3 (R3)` and the 8 stick rows `Left Stick Up` … `Right Stick Right`. L3 / R3 (stick clicks) exist on the DS, GameCube, Wii, Atari 2600, PlayStation 2 and, with Nostyra PS1, PlayStation; keyboard has no default for them. The Turbo A shortcut fires RetroPad A,
which is C on the Mega Drive, B on the Dreamcast, ○ on the PSP, Circle on the PlayStation 2, A on the GameCube and Wii, Button 2 on the Atari 7800 and nothing on the Nintendo 64 and Atari 2600.
L2 / R2 sit on the gamepad triggers by default. In a PlayStation, PlayStation 2, Dreamcast, GameCube, Wii or Atari 2600 game the triggers press L2 / R2 (GameCube: analog L / R; Wii: shakes; 2600: difficulty B) and
the fast-forward / rewind hold shortcuts give them up (silently, unless you rebound those shortcuts
yourself — then Controls shows a notice); on the Nintendo 64 the left trigger is Z (hold the
rewind key on the keyboard instead) and the right trigger keeps fast-forward; on the DS the right trigger is touch
(R2) and gives up fast-forward, the left trigger keeps rewind; in every other system (not PlayStation, PlayStation 2,
Dreamcast, N64, DS, GameCube, Wii, Atari 2600) the triggers keep fast-forward /
rewind (the PSP has no triggers; rewind is off there).

Fixed, never rebindable: Esc (keyboard) and Guide / PS (pad) open the pause menu and
act as Back in it; holding Select + Start for 0.5 s also opens it, so Back and Start
cannot be pad shortcuts (they stay usable as game buttons); menu navigation and
Alt+F4 are fixed too. Any key or pad input bound to "Pause menu" also closes the menu.
In hand-edited files a bad name, Esc / Guide or more than two inputs is ignored with a
warning; an input used by both a shortcut and a game button goes to the shortcut
(warning in Settings → Controls). "Reset controls to defaults" removes your bindings
from that file. The launcher window cannot capture keys that WebView2 keeps for itself
(F10, Alt, the Windows key): bind those by editing `global.toml`.

**iOS controls:** On iPhone and iPad, tapping Play opens the native fullscreen
game screen with on-screen multi-touch controls adapted to portrait, landscape,
and tablet layouts (including Split View on iPad, with light haptic feedback and
thumb-slide support across buttons). Use the portrait toolbar or landscape rail
buttons for Quick save, Quick load, Fast-forward (tap to toggle or hold while
playing), Rewind (SNES, hold in the toolbar or open from the menu), and the
in-game Menu sheet (Resume, Save state, Load state, Save slot picker with
thumbnails and timestamps, Game speed `0.5x`–`10x`, and Exit). Save states of the
Nostyra cores, Snes9x and Genesis Plus GX use the shared desktop/Android slot format
and appear in the launcher's Save states tab. On PlayStation, toggle **ANALOG** in the toolbar or
in-game menu to switch between digital and DualShock analog mode with dual
on-screen sticks (tap a stick for L3/R3). Connecting a Bluetooth MFi, Xbox, or
PlayStation controller maps buttons, L3/R3, and both analog thumbsticks
automatically and hides the on-screen touch controls; the controller Home button
opens or closes the in-game menu. In PlayStation games the thumbsticks count as
sticks only while **ANALOG** is on; while it is off, the left one is the D-pad. Audio uses the `.ambient` session category, so
flipping the silent switch mutes game sound, and incoming calls, backgrounding,
or unplugging headphones pause the game, flush battery saves, and write a resume
point automatically.

**Touch buttons on phones** are those of the system's own controller, with its names, and no others: A, B, Select and
Start on the NES, Game Boy and Game Boy Color, with L and R on the Game Boy Advance; 1, 2 and Pause on the Master
System and SG-1000, 1, 2 and Start on the Game Gear; A, B, C, X, Y, Z, Mode and Start on the Mega Drive (games for three buttons
take no notice of the others). The Atari consoles show their switches, too: on the 2600 Select, Reset, the left and right
difficulty (A and B) and Colour / B/W, on the 7800 Select, Reset, Pause and the two difficulty switches (hold for A). The
Lynx has A, B, Option 1, Option 2 and Pause.

**Your own touch layout.** Choose **Edit controls** in the menu of a game, or a system in **Settings → Gameplay → Touch
controls**. Drag a button to move it, also Menu, save, load, rewind and fast-forward. Close to the middle line of another
button or of the screen it goes to that line, which then shows. Buttons never cover each other: one that you drag onto
another stops beside it. Tap a button and then the eye to hide it; it still shows, faded, while you edit, and other buttons
may take its place. To select it below another button, tap there again. Menu can be moved but not hidden. Drag the picture to move it, or tap it to make
it smaller or larger. Every change is kept at once; **Reset** puts everything back and **Undo** takes that back.
Systems with the same buttons share your changes (NES, Game Boy and Game Boy Color, for example). Portrait and
landscape, phone and tablet size each have their own. The other ways to hold a Wii Remote and the other screen sizes of
the Nintendo DS are edited in the game, after you choose them there. The layout stays on the device.

### Resume

When you quit a game (pause menu Quit, closing the window or Alt+F4, even while
paused) after about 10 seconds of play (600 emulated frames), the runner saves a resume point. While you
play it is also saved every minute (every 3 minutes on PSP, Dreamcast, PlayStation 2, GameCube and Wii, whose states are
large), real time, so fast-forward does not save more often and the paused menu does not save; the file is
written in the background. A crash, a kill or an error therefore loses at most that much; a session shorter
than 10 seconds keeps the previous point. In the browser and on phones no resume point is saved
during play: it is written when you exit the game, on iOS also when you leave the app. On the next Play the
launcher asks **Continue** or **Start fresh** (`resume.mode = "ask"`); `always`
continues without asking (unless there is a warning), `never` always starts normally. Start fresh keeps your
in-game saves and the resume point. The dialog warns, and focuses Start fresh, when
the in-game save (`save.srm`; with Nostyra PS1 also memory card 2) is newer than the resume point, the patch file
changed, or the core version changed. With Nostyra PS1, Continue also takes both memory cards back to the time of the
resume point: [what that means](#nostyra-ps1-experimental). A resume point the game cannot load (for example with
Dolphin: made by another Dolphin version, or on another disc or revision of the game) shows the reason and only Start
fresh. Turn saving off with `resume.auto_save = false` (Settings → Gameplay defaults, or per game).

### RetroAchievements

[RetroAchievements](https://retroachievements.org) (RA) works on 18 systems: NES, SNES, Game Boy, Game Boy
Color, Game Boy Advance, Mega Drive / Genesis, Master System, Game Gear, SG-1000, PlayStation, PlayStation 2,
Nintendo 64, Dreamcast, PSP, Nintendo DS, Atari 2600, Atari 7800 and Atari Lynx. Built on rcheevos v12.5.0 (the library RetroArch uses).

- **Log in once**: Settings → Online → RetroAchievements → username + password. The password is used once to get a
  login token and is never stored (see [Privacy](../README.md#privacy): on desktop the token file is
  **not encrypted**; on iOS the token and offline cache key live in the device Keychain with
  `ThisDeviceOnly`, so restoring a backup onto a new iPhone or iPad requires logging in again; on Android
  they are encrypted with Android Keystore). Log out deletes the login and the account's cached data. When RA rejects the token later the game shows "please log in again in Settings" and the
  launcher shows you logged out. Settings also has toggles for achievements on / off, the unlock sound, leaderboard pop-ups
  and "Use original ROM achievements for patched games (softcore)" (`[achievements]` in `global.toml`, global only).
- **Softcore only for now**: every unlock is a softcore unlock; save states, rewind, run-ahead, fast-forward
  and pause stay free. Hardcore is fully built (state loads refused, rewind off, launcher Continue / slot Load
  hidden, pause rate limited, disallowed core options drop to softcore) but hidden until RetroAchievements
  approves Nostyra as an emulator (RA asks for about 6 months of public releases first; then contact RAdmin
  for user-agent validation and flip `achievements::HARDCORE_UI_ENABLED`).
- **Leaderboards**: rcheevos v12.5.0 runs leaderboards in hardcore only, so with softcore there are no
  leaderboard attempts, trackers or submissions in this version (the code and tests exist for hardcore).
- **In game**: a placard when the set loads ("N of M unlocked", softcore), an unlock pop-up with the badge and
  a short chime, mastery and progress / challenge indicators, all drawn on the overlay above the shader. The
  pause menu gains **Achievements** (list with badges, locked / unlocked, progress). Badges are downloaded once
  into `<data>/cache/achievement-badges/` (grey square until they arrive).
- **Launcher**: Detail → **Achievements** shows the game's list, badges, points and unlock times from the last
  time you played it while logged in ("Play this game once while logged in to load its achievements" before
  that).
- **Offline**: an unlock that cannot be sent is kept in `<data>/achievements/pending/` and sent the next time
  you play a game or start the launcher. Save states and the rewind buffer carry achievement progress, so
  loading a state also restores hit counts.
- **Playing offline**: a game you played **online at least once** (same account) also works with no network.
  The runner answers from the last server answers it saved (login, the game's set and your unlocks) and shows
  "RetroAchievements: offline — unlocks will sync when online"; the session is softcore; unlocks wait in
  `pending/` and are sent when the network is back (the next game or launcher start; if it comes back during
  the game they are retried at once, not yet verified with the real server), with their original time. Achievements already earned (online, offline or synced since)
  do not pop again. Detecting "offline" waits for the connection timeout, so the set loads about 10–20 s
  after an offline start; achievements triggered before that are missed. A game never played online shows
  "RetroAchievements: offline: play once online first" and has no achievements that session.
- **Patched games**: a soft-patched cartridge (`.ips` / `.bps` / `.ups` beside the ROM) is identified by the
  patched bytes. Translations registered on RA load their own set directly. If RA does not know the patched
  game, Nostyra retries once with the original ROM's hash and, when that works, shows "RetroAchievements:
  patched ROM not recognised — using the original ROM's achievements (softcore)" (always softcore; on by
  default, Settings → Online → RetroAchievements → "Use original ROM achievements for patched games (softcore)",
  `[achievements] patched_rom_fallback`). Achievements may misfire if the patch changes game memory (text
  engines, expanded ROMs): wrong or missed unlocks go to your account (reset them on the RA site). Whether RA's
  rules allow this for patched games is not verified; turn the toggle off if unsure. Off, or if the original
  is unknown too: "Unknown game — achievements inactive" with the patched hash.
- **Identification**: the game file is hashed the way RA does (cartridges: the patched bytes the core runs;
  discs: through Nostyra's own CHD / CSO / CDI / GDI / cue readers). A game RA does not know shows "Unknown
  game — achievements inactive" with its hash. `.m3u` games use the first disc; a disc swap re-identifies.
- **Known limits**:
  - PlayStation `EBOOT.PBP` games: "achievements not available for this format" (rcheevos cannot hash PS1
    eboots; use the `.cue` / `.chd`).
  - GameCube and Wii: not supported with either core (Dolphin's libretro core has no RA support; the tab says "RetroAchievements
    is not available for …").
  - Titles in Chinese, Japanese or Korean show boxes (□) for those characters: the bundled font covers Latin,
    Greek and Cyrillic only.
  - Copier `.smd` Mega Drive dumps are not recognised by RA (it knows the raw `.md` / `.gen` dumps).
  - SNES SA-1 games: achievements on the SA-1's own RAM may not work (neither core exposes a memory map; Nostyra
    reads its main RAM and save RAM).
  - The launcher shows your points only right after logging in (not after a restart).
  - Offline: a disc swap keeps the previous disc's set (the new disc is not looked up); the cached set is the
    one from your last online session (revisions on RA apply after the next online start); the patched-game
    fallback works offline only if the original game was played online before.
  - Not yet: hardcore (above), rich presence shown in the launcher, a live achievement list in the launcher
    without playing, RAIntegration (set development), encrypted token storage, CJK font.

### Online co-op (netplay)

Play a game together over the internet (desktop app). Every PC runs the same game with the same
core; only button presses travel, and **rollback** hides the network delay: each PC runs ahead with a guess of
the others' input and quietly corrects itself when the real input arrives. No port forwarding is needed: PCs
connect directly when they can and through the Nostyra relay server when they cannot (strict NAT, CGNAT).
Read [Privacy](../README.md#privacy) first: the other people in the room may learn your IP address.

- **Host**: game Detail → **Play online ▾ → Host game…** → choose the number of players (2–4, as many as the
  system allows) and whether spectators may watch. The game window opens on a waiting room that shows a
  6-character **room code** (also in the launcher's lobby dialog with **Copy**). Send it to your friends. When
  everyone is in the room, press **Start** (Enter on the keyboard) in the game window. Starting a hosted game
  works like Play: cloud saves are pulled first and you get the usual Resume choice.
- **Join**: the friend opens the same game's Detail page → **Play online ▾ → Join with code…** and types the
  code (dashes, spaces and lower case are fine; O counts as 0, I / L as 1). The joiner needs the **same game
  dump** in their library: Nostyra finds it by its hash and says "You need <title> (<system>) in your library"
  when it is missing. **Watch with code…** joins as a spectator: you see the game, cannot press anything and
  earn no achievements (up to 8 spectators per room).
- **Which core**: everyone plays on the host's core, whichever core you chose for the system; your choice in
  Settings stays as it is. If the host plays with a core you have not installed, Nostyra names it: install it from
  Settings → Emulator cores and join again. If the room is then full, your first try may still hold your place:
  wait five minutes. For a Nostyra core (Nostyra SNES, …) both sides need the same Nostyra version.
- **Same game, same setup**: before the game starts every PC compares the game's hash, the core build and
  version, the soft patch, the BIOS (or HLE), the core options, the region (PAL vs NTSC frame rate) and the room
  size. A difference refuses the join and names the field (for example a different ROM revision or core version). The host then sends its save data and the exact
  starting point to everyone, so all PCs begin from the same frame.
- **Late joins**: a room accepts people only until the host presses Start ("Game already started"). If someone
  leaves, the others keep playing; if the **host** leaves, the session ends for everyone ("The host left the game").
- **Input delay**: **Settings → Netplay → Input delay** — **Auto** (default) picks 1–4 frames from the
  slowest player's ping; more delay means fewer visible corrections, less delay means quicker controls.
- **In-game HUD** (Settings → Netplay → Show the online HUD in game): ping, rollbacks per second and a
  **RELAY** badge when your link goes through the relay server. Warnings ("Waiting for …", out of sync) show
  even with the HUD off. If the PCs drift **out of sync**, the host picks **Resync** in the pause menu: the host's
  current state is sent again and play continues.
- **Disabled during an online session**: rewind, fast-forward, run-ahead, loading states, reset and disc swap
  ("… is off during netplay"). The pause menu opens **without pausing** the game (the others keep playing).
  Only the **host** can save states and only the host's game saves are written; a guest's save folder is not
  touched. Achievements run in **softcore** (no hardcore); each player's own unlocks pop on their own PC.
  After the session only the host's saves are uploaded to cloud saves; spectators get no play time.
- **Prefer relay (best effort)** (Settings → Netplay): puts the relay server first; the connection still goes
  direct whenever a direct path works, so it rarely changes anything, so it is **not** a way to hide your IP address.
- **Advanced → Server address**: point Nostyra at your own netplay server (`wss://…`; see
  [docs/deployment-guide.md](deployment-guide.md#netplay-server)); clear it to use the Nostyra server again.
- `NOSTYRA_OFFLINE=1` disables Play online (the menu says why), like every other network feature.

Systems:

| System (core) | Online | Players |
|---|---|---|
| SNES (Snes9x) | Yes | 4 (Multitap) |
| NES (Mesen) | Yes | 4 (Four Score) |
| Mega Drive / Genesis (Genesis Plus GX) | Yes | 4 (Sega Team Player on port 1; games made only for the EA 4-Way Play adapter see 2) |
| Master System (Genesis Plus GX) | Yes | 4 (Master Tap) |
| SG-1000 (Genesis Plus GX) | Yes | 2 |
| Game Gear (Genesis Plus GX) | Yes | 1 player, others watch |
| Atari 2600 (Stella) | Yes | 2 |
| Game Boy / Game Boy Color / Game Boy Advance (mGBA) | Yes, shared screen | 1 player, others watch (no link cable) |
| PlayStation (PCSX ReARMed) | **Experimental** — may desync | 4 (Multitap on port 1) |
| Atari 7800 (ProSystem) | **Experimental** | 2 |
| Atari Lynx (Nostyra Lynx) | **Experimental** | 1 player, others watch |
| Every other system with a Nostyra core (Nostyra SNES, NES, GB, GBA, Sega, Atari, PS1) | **Experimental** | As with the system's other core above |
| Nintendo 64 (Nostyra N64) | **Experimental** | 4 |
| Atari Lynx (Handy), Nintendo DS (both cores) | No (not rollback-safe / too slow to roll back; with Nostyra DS the pen would not reach the other player) | — |
| Nintendo 64 (Mupen64Plus-Next), Dreamcast (Flycast), PSP (PPSSPP), GameCube and Wii (Dolphin), PlayStation 2 (PCEE2) | No | — |
| Dreamcast (Nostyra Dreamcast), PSP (Nostyra PSP), GameCube and Wii (Nostyra GameCube), PlayStation 2 (Nostyra PS2) | No (their save states are too large to roll back) | — |

Known limits (v1): no joining after the host pressed Start; no reconnect (a dropped player rejoins a new room);
cores that need OpenGL are not supported; PlayStation, Atari 7800 and all Nostyra cores are Experimental; GB / GBC /
GBA, Game Gear and Lynx rooms have one player (the second seat of a 2-player room has nothing to drive); a Game Boy
game that reads the real-time clock may drift out of sync (use Resync); the netplay HUD is hidden while achievement
pop-ups are on screen; hardcore achievements are off; desktop only — the phone apps and the web edition have no
Play online; the waiting room and HUD draw nicknames with a basic font (non-Latin letters show as `?`).

## Systems

### PlayStation

Played by [Nostyra PS1](#nostyra-ps1-experimental) unless you choose **PCSX ReARMed** (on desktop offered for download on
the first Play with it, or in Settings → Emulator cores; Android and iOS include it).

- **Game files**: Redump `.cue` + `.bin` tracks (keep them together; the `.cue` is the game, its track
  files are hidden from the library), a single `.bin` or `.iso`, `.chd`, PS1 classic `EBOOT.PBP`. A
  `.bin` whose `.cue` is missing still plays, but a multi-track game then has no CD music: the scan says so
  once when it adds the game, and Settings → ROM folders names it after every scan. A cue whose
  `FILE` line names a missing file is not listed: the scan notice "N files not added — Details" (and
  Settings → ROM folders) shows the reason ("track file 'X' not found — fix the FILE line or rename
  the file").
- **Multi-disc games**: write an `.m3u` beside the discs, one disc per line (relative paths), e.g.
  `Final Fantasy VII.m3u` holding `Final Fantasy VII (Disc 1).cue`, `… (Disc 2).cue`, `… (Disc 3).cue`.
  The playlist is one game (its discs are hidden) and the pause menu gains **Disc** to swap discs; save
  states remember the inserted disc. Android and iOS cannot open `.m3u` games or change discs, with either core.
- **Identification**: the first data track's SHA1 against the Redump DAT gives the official title; a
  disc that matches only by its boot serial (translations, hacks, other dumps) keeps its file name as
  title but gets the DAT's region, artwork and metadata. `.chd` / `.pbp` match by serial only.
- **BIOS**: not needed. Nostyra PS1 always uses its own. PCSX ReARMed's built-in HLE BIOS runs most games; for those
  that need a real one with that core: Settings → BIOS → **Add BIOS file…** copies a BIOS you dumped from your own
  console into `<data>/system/` (known dumps get the name the core looks for, e.g. `scph1001.bin`) and shows what
  each region (JP / US / EU) boots. One BIOS of any region is used for every disc. Nostyra never
  includes or downloads BIOS files.
- **Memory cards**: card 1 is the game's `save.srm` (128 KiB raw card, same format as ePSXe `.mcr`,
  DuckStation `.mcd`), card 2 is `pcsx-card2.mcd`, both in `saves/psx/<game>/` (one pair per game, all
  discs of an `.m3u` share it). Detail → Save states → Memory cards → **Import card…** brings a card
  from another emulator (`.mcr`, `.mcd`, `.srm`, `.gme`, `.vgs`); the previous card is kept as
  `<file>.before-import-<date>`. ePSXe "memory card per game" files are
  `memcards/games/<SERIAL>-00.mcr` (slot 1) and `-01.mcr` (slot 2). What loading a save
  state does to the cards depends on the core: PCSX ReARMed leaves them as they are, Nostyra PS1 takes both
  [back to the time of the state](#nostyra-ps1-experimental).
- Not yet: `.img` / `.ccd` / `.mdf` / `.ecm`, PPF patches, core options, automatic grouping of "(Disc N)" files
  without an `.m3u`; with PCSX ReARMed also rumble and, on a computer, analog sticks.

#### Nostyra PS1 (experimental)

A PlayStation core written for Nostyra, and the default. There is nothing to download, no BIOS file is needed, and it
plays the same game files as PCSX ReARMed, which you can choose if a game does not run. More about switching:
[Choosing an emulator core](#choosing-an-emulator-core-experimental).

- **Memory cards are shared**: both cores use the same two cards, so an in-game save goes on in the other core. Before
  the first switch both are copied (`save.srm.before-import-nostyra_psx`, `pcsx-card2.mcd.before-import-nostyra_psx`).
- **Loading a state takes the memory cards back, too.** A save state of this core holds both cards as they were at that
  moment. When you load a state, choose **Continue** or rewind, both cards go back to that time. **What you saved in
  the game since then is gone from the cards.** PCSX ReARMed does not do this. To keep a newer in-game save, first
  save a state in another slot: it holds the cards as they are now. Loading a slot does not ask first.
- **The warning at Continue**: when a card has changed since the resume point, the dialog says "Your in-game save is
  newer than this resume point" and selects **Start fresh**, which leaves the cards alone. Continue takes them back.
  In rare cases the warning comes up without need, for example after a crash right after a save on card 2, or when
  PCSX ReARMed has formatted card 2 in between.
- **Several discs**: a state only loads with its own game. Otherwise you see "This save state was made with another
  disc." and the game goes on.
- **Sticks on a computer**: both sticks, L3 and R3 work when the game turns the sticks on. Until then the left stick
  moves like the D-pad. There is no Analog button to turn them on yourself.
- **Sticks on Android and iOS**: switch **ANALOG** on first, also in games that turn the sticks on themselves. It is off
  at every start of a game. On Android only the touch sticks work: the sticks, L3 and R3 of a controller are not read,
  with either core.
- **Rumble**: games can make the controller shake; on Android and iOS the phone or tablet does it when no connected
  controller can, if it is able to vibrate (iPads are not). This is new and nobody has tried it on a real controller or phone yet. There is no switch for it.
- **Online**: [Experimental](#online-co-op-netplay), desktop only. A room for 3 or 4 players gets a multitap in port 1.
  Without a room there is no multitap, so two can play on one computer.
- **Android and iOS**: no rewind. Save slots 0–9 and the resume point sync with your computers.
- **Not yet**: `.sbi` files, so European games with LibCrypt protection do not run; your own BIOS file. Real games
  were tried as `.cue` and `.m3u` only, `.chd` and `.pbp` with test discs.

### Sega (Mega Drive, Master System, Game Gear, SG-1000)

Played by **Nostyra Sega** unless you choose **Genesis Plus GX** (non-commercial licence;
[how to switch](#choosing-an-emulator-core-experimental)). The desktop app offers Genesis Plus GX for download on the
first Play with it or in Settings → Emulator cores. No BIOS is needed.
Android and iOS include both cores and can load the desktop
[save states](deployment-guide.md#playing-on-android) of the same core in slots 0–9 and vice versa.
To share slots, use Google Drive or Local folder on both devices and enable **Also sync save states** on desktop.

- **Game files**: Mega Drive / Genesis `.md` (No-Intro), `.gen`, `.smd` (copier dumps) and `.bin`;
  Master System `.sms`, Game Gear `.gg`, SG-1000 `.sg`. Keep the 8-bit extensions: the core picks the
  system by extension, so a Master System game renamed `.bin` would start as a Mega Drive game.
- **`.md` and `.bin` need the `SEGA` header** (at 0x100, as every licensed cartridge has): a `.md`
  without it is ignored like any Markdown document (a `README.md` in your ROM folder is not a game), a
  `.bin` without it is tried as a PlayStation disc and otherwise listed as not scanned. An odd dump
  without the header still plays when renamed `.gen`. A Mega Drive `.bin` beside an unrelated
  same-name `.cue` stays a game.
- **Identification**: `.smd` files are de-interleaved before hashing, so they match the No-Intro entry
  of the raw dump and share its saves. 32X games (`.bin` with `SEGA 32X`) are listed as Mega Drive but
  do not run (neither core has a 32X); Sega CD discs are not supported yet.
- **Saves**: battery RAM / EEPROM in `save.srm`. Genesis Plus GX saves up to the last used byte, so its file
  may be small (a few bytes for some games), and writes none for a game that never touched its save memory.
- **Soft patches** (`.ips` / `.ups` / `.bps` beside the ROM) work: Genesis Plus GX gets the patched ROM
  as a short temporary file. Patches are made for raw dumps — patching an `.smd` breaks the game.
  ROM paths of 256 characters or more play the same way (that core cannot open such paths itself).
- **Pads**: 6-button games get X / Y / Z / Mode automatically (from the cartridge header); other games
  use a 3-button pad.
- Not yet: Sega CD, 32X, Pico, light guns / mouse, multitap outside [online rooms](#online-co-op-netplay), core
  options (region, overscan, FM sound chip), `.68k` / `.sgd` / `.mdx` / `.bms`.

### Nintendo 64

Played by [Nostyra N64](#nostyra-n64-experimental) unless you choose **Mupen64Plus-Next** (desktop only,
GPL-2.0-or-later; offered for download on the first Play with it, or Settings → Emulator cores). No BIOS is needed. The
game files, soft patches and button layout below are the same for both cores; everything else describes
Mupen64Plus-Next.

- **Needs OpenGL 3.3**: Mupen64Plus-Next draws with the GPU (GLideN64) into a hidden OpenGL context; the picture is read
  back and shown like every other system (shaders, thumbnails and fullscreen work the same). A PC without OpenGL
  3.3 gets "This system needs OpenGL 3.3 graphics — update the graphics driver." (runner exit code 6).
- **Game files**: `.z64` (No-Intro, big-endian), `.v64` (byte-swapped) and `.n64` (little-endian), 4 KiB to
  64 MiB. The first four bytes decide the byte order, not the extension; a file without an N64 header is listed as
  not scanned ("missing N64 header"). Every byte order hashes as the `.z64` image, so copies in different orders
  match the same DAT entry and share one save folder. `.bin`, `.u1`, `.ndd` (64DD) and archives are not listed.
- **Picture**: rendered at a fixed 960×720 (4:3); the window opens 720 px high (at most 90 % of the screen).
- **Saves**: one `save.srm` (296 960 bytes, the same layout as RetroArch) holds EEPROM, SRAM, Flash and the
  Controller Pak (memory pak) in port 1. Save states work (about 16 MiB each); **run-ahead and rewind are off**
  with Mupen64Plus-Next (the core's states are not frame-exact; the pause menu says so). A state file of the wrong
  size is refused; a damaged state of the right size can hang the game (close the window and start fresh).
  Pause menu → Reset game takes about a second (the console resets through its NMI).
- **Pads**: left stick = N64 stick, right stick = C-buttons, left trigger = Z, A / B on the pad's south / west
  buttons, right trigger keeps fast-forward. The core applies a 15 % stick deadzone (no extra one in Nostyra).
  Keyboard: Z = A, A = B, E = Z, Q / W = L / R, I/J/K/L = stick, T/F/G/H = C-buttons. Turbo A has no effect (the N64 pad has no RetroPad A).
- **Soft patches** are applied to the file as it is: most patches are made for `.z64` dumps, so patch a `.z64`
  (a `.z64` patch on a `.v64` / `.n64` breaks the game).
- The core keeps its settings file and the GLideN64 shader cache in `<data>/system/Mupen64plus/`.
- Not yet with Mupen64Plus-Next: rumble pak, transfer pak, 64DD, texture packs, resolution / widescreen / core
  options, more than one player, Vulkan (ParaLLEl-RDP).

#### Nostyra N64 (experimental)

A Nintendo 64 core written for Nostyra. On desktop it is the default, and Mupen64Plus-Next is there if a
game does not run ([how to switch](#choosing-an-emulator-core-experimental)). On Android, iOS and
the web it is the only core of the system.

- **No OpenGL** and no extra files are needed. The picture has the size of the console and is not sharpened.
- **In-game saves are shared** with Mupen64Plus-Next, with a backup before the first switch. Save states are not.
- **Loading a state takes the in-game save back, too**, also with Continue and rewind: what you saved in the game since
  then is gone. To keep it, first save a state in another slot.
- **Rewind and run-ahead work** on desktop. The core keeps 256 MB of history unless you set another size; phones and
  the web have no rewind for it.
- **Memory card or rumble**: the first controller has both a Controller Pak and a motor. If a game does not rumble,
  choose `rumble pak` in the options of the pause menu (desktop) and start the game again. Nobody has tried rumble on a
  real controller yet.
- **Android and iOS**: Z is on the left shoulder, and the four C buttons are around the right thumb. On Android the
  sticks of a controller are not read, so play with the touch stick.
- **Speed**: heavy scenes, for example in Rogue Squadron, may stutter on phones.

### Sega Dreamcast

Played by [Nostyra Dreamcast](#nostyra-dreamcast-experimental) unless you choose **Flycast** (desktop only,
GPL-2.0-or-later; offered for download on the first Play with it, or Settings → Emulator cores). No BIOS is needed:
Flycast's built-in HLE BIOS boots most games, and Nostyra Dreamcast needs no BIOS file either. The notes on OpenGL,
BIOS, saves, pads and what is missing describe Flycast.

- **Needs OpenGL 3.3**, like the Nintendo 64 with Mupen64Plus-Next (same message and exit code 6 without it). The
  picture is rendered at 1280×960 (2× the console) and read back like every other system.
- **Game files**: TOSEC `.gdi` + track files, Redump `.cue` + `(Track N).bin` files, `.chd` (GD-ROM or CD),
  DiscJuggler `.cdi` (MIL-CD / self-boot; Flycast only) and `.m3u` playlists. A disc is recognised by its IP.BIN (`SEGA
  SEGAKATANA`), never by its extension: a `.cue` / `.chd` / `.m3u` of a PlayStation game stays PlayStation. Track
  files are hidden; a missing track file is listed under "files not added" with its name. A `.cue` and a `.gdi` of
  the same tracks are one game: the `.gdi` is listed. `.bin` alone (Flycast
  would treat it as an arcade ROM), `.elf`, Naomi / Atomiswave archives are not listed.
- **Identification**: the serial is IP.BIN's product number (`MK-51064`, `HDR-0080`, `T-8101N`), matched against
  the Redump DAT under every form it uses (`MK-51064` finds the US entry `51064`). A Redump `.cue` is identified
  by its largest data track (the one the DAT hashes); `.gdi` dumps usually match by serial; `.chd` / `.cdi` hash
  the whole file. The largest data track of each disc is read whole once (about 1 GB per
  game), on the desktop in the background after the scan.
- **BIOS**: Settings → BIOS → Sega Dreamcast → **Add BIOS file…** takes your own `dc_boot.bin` (2 MiB, known
  checksum) and stores it as `<data>/system/dc/dc_boot.bin`. Games then boot through the real BIOS (boot
  animation); any other file there is ignored and the HLE BIOS runs (Flycast would crash on a wrong file).
- **Saves**: VMU memory cards live in the game's save folder (`<product>.A1.bin`, one 128 KiB file per pad), so
  every game has its own cards and a multi-disc game shares them. The console's flash (`dc_nvmem.bin`) is shared in
  `<data>/system/dc/`. Save states work (36 MiB each, a short pause while saving); **run-ahead and rewind are
  off** (the pause menu says why). A damaged state is refused and the game continues where it was.
- **Pads**: the pad's south / east / west / north buttons are Dreamcast A / B / X / Y, LT / RT are the analog
  triggers (pressure), the left stick is the analog stick (Flycast's 15 % deadzone). Keyboard: Z = A, X = B,
  A = X, S = Y, E / R = full LT / RT, I/J/K/L = stick, Enter = Start. On the pad both triggers are game buttons,
  so fast-forward / rewind hold stay on the keyboard.
- **Multi-disc**: put the discs in an `.m3u` (one row); pause menu → Disc swaps when the game asks. Reset game
  reboots the first disc of the playlist.
- Not yet with Flycast: Naomi / Atomiswave, rumble (Purupuru), VMU screen and manager, keyboard / mouse / light gun,
  more than two pads, internal resolution / widescreen / core options, Vulkan.

#### Nostyra Dreamcast (experimental)

A Dreamcast core written for Nostyra. On desktop it is the default, and Flycast is there if a game does not
run ([how to switch](#choosing-an-emulator-core-experimental)). On Android, iOS and the
web it is the only core of the system.

- **No OpenGL and no BIOS file** are needed. The picture has the size of the console and is not sharpened.
- **Game files**: `.gdi`, `.cue` and `.chd`, and on desktop and the web `.m3u`. It does not read `.cdi`: for those
  choose Flycast on desktop. Discs are read piece by piece, never as a whole into memory.
- **Memory cards are shared** with Flycast in both directions, with a backup before the first switch: one card for each
  of the four controllers, `<product>.A1.bin` to `<product>.D1.bin`. Save states are not shared.
- **Loading a state takes all four cards back, too**, also with Continue: what you saved in the game since then is gone.
  Continue warns you when a card is newer; loading a slot does not. To keep the cards, first save a state in another slot.
- **A save state has 29 MB**, so ten slots and the resume point of one game take about 320 MB. In a browser without a
  Data folder this counts against the browser's storage. If it is full, in-game saves come first, and Nostyra tells you
  what could not be saved, a memory card or the resume point. **Run-ahead and rewind are off** (the pause menu says why).
- **Controllers**: four, with stick, analog triggers and vibration (not on the web). In a browser and on touch screens L and R always go all
  the way down. Nobody has tried vibration on a real controller yet.
- **Several discs**: on desktop change them in the pause menu. If a disc cannot be started, Nostyra says so and you can
  choose another one. Phones and the web play the disc that was started, or the first one of an `.m3u`.
- **Speed**: the desktop draws with several threads and has power to spare. Heavy games are slower on phones of the lower
  middle class (Dead or Alive 2 at about 40 of 60 pictures a second on a TECNO LJ6). A browser gives the core one thread
  only: on a Mac with an M4 Pro, fights in Dead or Alive 2 run at 52 to 56 of 60 pictures a second. Expect
  less from slower computers; play such games in the desktop app.
- Not there: Windows CE games, modem and network, light guns, keyboard and mouse, the screen of the memory card.

### Sony PSP

Played by [Nostyra PSP](#nostyra-psp-experimental) unless you choose **PPSSPP** (desktop only, GPL-2.0-or-later; offered
for download on the first Play with it, or Settings → Emulator cores). No BIOS is needed. The notes on OpenGL, save
states, errors and what is missing describe PPSSPP. Installing PPSSPP also downloads its system files (fonts, dialog
images, compatibility table; one progress bar, all or nothing); the runner copies them into `<data>/system/PPSSPP/`
before each start (again when a re-downloaded core brings new ones). Without them the game does not start: "PPSSPP
system files are missing (…). Re-download the core in Settings → Cores." (exit code 3).

- **Needs OpenGL 3.3**, like Mupen64Plus-Next and Flycast (same message and exit code 6 without it). The
  picture is rendered at 960×544 (2× the PSP screen), shown 16:9 (the core crops to 960×540) and read back like every other system.
- **Game files**: UMD dumps as `.iso`, `.cso` (CISO v1) or `.chd` (made with `chdman createdvd`), and
  `EBOOT.PBP` (PSN games, homebrew), up to 8 GiB. A UMD is recognised by its content (`PSP GAME` volume or
  `PSP_GAME` folder), never by its extension: a PlayStation `.iso` / `.chd` / PS1 classic `EBOOT.PBP` stays
  PlayStation. UMD Video / Audio discs, ZSO and CSO v2 files are listed under "files not added" with the reason.
  `.m3u` playlists are not used for the PSP.
- **Identification**: an `.iso` is hashed whole against the Redump DAT; `.cso`, `.chd` and eboots match by serial
  (`UMD_DATA.BIN` or `PARAM.SFO` `DISC_ID`, e.g. `ULUS10041` finds `ULUS-10041`). An eboot without a DAT match is
  titled from its `PARAM.SFO` (else its folder name). Covers come from libretro-thumbnails like every system.
- **Saves**: the game's save folder is its memory stick: in-game saves in `saves/psp/<game> [<ID>]/PSP/SAVEDATA/`,
  updates / DLC in `PSP/GAME/<DISC_ID>/`; there is no `save.srm`. Every eboot's folder is named `EBOOT [<ID>]`. To
  import a save into a sequel or share DLC, copy the folder between the games' `PSP/SAVEDATA` yourself. Save states
  work (about 40–72 MiB each); **run-ahead and rewind are off** (the pause menu says why). The game boots for a
  moment after start: Continue waits for it (up to 10 s), loading a slot before that shows "Core not ready", and a
  bad resume point says "Could not resume".
- **Pads**: south / east / west / north = ✕ / ○ / □ / △, shoulders = L / R, the left stick is the analog nub
  (PPSSPP's 15 % deadzone). Keyboard: Z = ✕, X = ○, A = □, S = △, Q / W = L / R, I/J/K/L = stick, Enter = Start,
  Right Shift = Select. The triggers keep fast-forward / rewind hold.
- **Errors**: a disc that is not a PSP game started with `--system psp` fails with exit code 4; when the core stops
  (e.g. an unreadable game) the runner ends with exit code 5 and the core's last error line as the reason.
- Not yet with PPSSPP: a memory stick shared by all games, PSN DAT, ZSO / CSO v2 / DAX, UMD Video, multi-UMD playlists,
  texture packs, cheats, ad-hoc / network play, internal resolution / core options, Vulkan / D3D11.

#### Nostyra PSP (experimental)

A PSP core written for Nostyra. On desktop it is the default. **Choose PPSSPP for encrypted games and to
go on with saves made in PPSSPP** ([how to switch](#choosing-an-emulator-core-experimental)). On Android, iOS and the
web it is the only core of the system.

- **No OpenGL, no firmware and no extra files** are needed. The picture has the size of the console, 480×272, and is
  not sharpened.
- **Game files**: `.iso`, `.cso`, `.chd` and `EBOOT.PBP` (homebrew), on phones up to 4 GiB. Discs are read piece by
  piece, never as a whole into memory. Phones start a game where it is if it lies in the phone's own storage, and copy
  it first if it comes from somewhere else, for example a cloud drive.
- **Encrypted games do not start.** On many discs the program is encrypted, and some of them have a second copy of it that is not.
  Nostyra PSP can start a game only from a copy that is not encrypted: it has no keys from Sony and never will. It tells you when a game cannot be read. Try
  such a game in PPSSPP on desktop.
- **Saves**: they are in the same folder as PPSSPP's, `PSP/SAVEDATA/`, but work in one direction only:
  - PPSSPP loads the saves of Nostyra PSP.
  - Nostyra PSP cannot read the saves of PPSSPP or of a real PSP, because they are encrypted. The game may say that
    the save is damaged. Nostyra tells you the reason and never writes over such a save. Save in another slot of the game, or
    go on in PPSSPP.
  - As soon as PPSSPP has saved over a save of Nostyra PSP, that one is encrypted, too.
- **Going back to an older save**: before the other core plays a game for the first time, Nostyra copies each save once
  (on desktop and the web). The copies lie in the game's save folder, one for each file of the save, with names such as
  `PSP%2FSAVEDATA%2F<save>%2F<file>.before-import-nostyra_psp`. To put a save back:
  1. Quit the game. Move the folder `PSP/SAVEDATA/<save>` somewhere else, and make a new empty one with the same name.
  2. Copy all copies of this save into it.
  3. Rename each one: remove `PSP%2FSAVEDATA%2F<save>%2F` at the beginning and `.before-import-…` at the end. If a
     `%2F` is left, it stands for `/`, and `%25` stands for `%`.
- **Save states** have about 37 MB each, so ten slots and the resume point of one game take about 400 MB. They do not
  contain in-game saves: loading a state never takes one back. **The core is
  young, so save in the game, too.** Run-ahead and rewind are off (the pause menu says why).
- **On the web only saves are kept.** Updates and add-ons (DLC) are not read there, and what else a game writes is gone
  when you close it; Nostyra tells you.
- **`memory-stick.conflict-<time>` in the save folder** (web): another app or browser changed the saves of this game while
  you played. Those stayed as they were, and yours went into this file. Nostyra cannot open it yet, so do not
  count on it: play a game in one place at a time. If it happens while the game is still open, make a save state: it
  holds where you are, and you can save in the game again after the next start.
- **Controls**: as with PPSSPP. The touch controls of phones have ✕ ○ □ △, L, R, Select, Start and the stick. On Android
  the stick of a controller is not read, so play with the touch stick.
- **Speed**: the desktop draws with several threads, a browser gives the core one thread only. Heavy games may be slower
  than on the console on phones and in the browser.
- **Letters can look different.** Games that use the fonts of the console get letters from the free fonts Noto Sans
  and Noto Sans JP. Korean letters of these fonts show as `_`. Games that draw their own letters are not affected.
- **Games that ask for a name** get a keyboard on the screen, used with the pad; the buttons are named below it. It has Latin
  letters, digits, signs, Russian letters, hiragana and katakana. Kanji cannot be typed.
- Not there: network and ad hoc play, UMD Video. Games that ask for a network are told that there is no connection.

### Nintendo DS

Played by [Nostyra DS](#nostyra-ds-experimental) unless you choose **melonDS DS** (desktop only, GPL-3.0-or-later;
offered for download on the first Play with it, or Settings → Emulator cores; `scripts/fetch-melondsds-core.*` for
development). Dumps, game files, identification and in-game saves are the same for both cores; the rest describes
melonDS DS, and what is different with our core is under [Nostyra DS](#nostyra-ds-experimental). No BIOS or firmware
is needed: melonDS DS uses its built-in FreeBIOS and generated firmware (language English, user name "melonDS DS") and
boots the game directly. The picture is drawn by the software renderer, so no OpenGL driver is needed.

- **Decrypted dumps only**: the built-in BIOS cannot boot a dump whose secure area is still encrypted. Use the
  No-Intro "Decrypted" set (what the bundled DAT lists). An encrypted dump is listed in the library (it is a DS
  game) but Play stops with "This DS dump is encrypted; Nostyra plays decrypted dumps (No-Intro Decrypted)"
  (exit code 4). When the core itself rejects a game, the error carries the core's reason (e.g. "ROM isn't valid,
  did you select the right file?").
- **Game files**: `.nds`, `.dsi` (DS games with DSi extras, played in DS mode) and `.ids` (iQue DS), 4 KiB to
  512 MiB, recognised by the DS header checksum, never by the folder. DSi-only games are listed under "files not
  added" with "DSi-only game — not supported"; a file with a broken header gets its own reason. Zip / 7z
  archives are not read: extract them first.
- **Identification**: the whole file is hashed against the No-Intro DS (Decrypted) DAT (files over 32 MiB are
  hashed in a stream, never read whole); a dump the DAT does not know (hack, translation, trimmed dump) is
  matched by its 4-character game code (e.g. `AMCE`) and keeps its file name as the title. Covers come from
  libretro-thumbnails like every system.
- **Screens**: both screens in one picture, top over bottom (256×384, the window opens at 480×720). R3 swaps to
  side by side (512×192) and back; a normal window resizes itself to the new shape, fullscreen and maximised
  windows just re-fit the picture.
- **Touch screen**: with the mouse — left button over the bottom screen touches it (presses on the top screen are
  ignored, dragging off the bottom screen or out of the window releases); the OS cursor stays visible and the
  core draws its own while you touch. On a pad the right stick moves a touch cursor and R2 touches (whichever of
  mouse and stick you used last wins). Keyboard: T/F/G/H move the cursor, R touches.
- **Pads**: the DS buttons sit on the SNES positions (B, A, Y, X, L, R, Select, Start), the left stick is also the
  D-pad. L3 (press the left stick) holds "blow into the microphone"; R3 swaps the screens. The right trigger is
  touch, so on the DS it no longer fast-forwards (the keyboard hold still does); the left trigger keeps rewind.
  The lid button is not mapped.
- **Saves**: the in-game save (EEPROM / flash / NAND) is `saves/nds/<game> [<ID>]/save.srm`, written every
  minute and on exit; homebrew without a save chip has none. To bring a save from another emulator, copy a raw
  `.sav` (melonDS, no `.dsv` footer) into the game's folder and rename it `save.srm`. The core also writes
  `<data>/system/melonDS DS/wfcsettings.bin` and an empty `melonDS DS/` folder in each game's save folder; both
  are harmless. The in-game clock follows the PC's clock.
- **Save states** work (about 18–20 MiB each, exact size per game; a state of another size is refused).
  **Loading a state also rewrites the in-game save** with the one stored in the state (core design), so a
  newer in-game save made after that state is lost; keep that in mind before loading an old slot. Rewind works;
  run-ahead works but costs about 18 ms per frame (dropped frames on most PCs; leave it off). The stick touch
  cursor is not part of a state: after a load it stays where it was, and with run-ahead it moves faster.
- **Memory**: melonDS DS keeps several copies of the game in memory, so a 512 MiB game needs about 2 GB of RAM.
- Not yet with melonDS DS: OpenGL renderer with up-scaling, your own BIOS / firmware (for encrypted dumps), DSi mode and
  DSiWare, GBA slot-2 games, a real microphone, rumble / sensors, Wi-Fi, the lid button, rotated / hybrid screen
  layouts, archives, Download Play / DSi DATs, `.dsv` save conversion, core options.

#### Nostyra DS (experimental)

A Nintendo DS core written for Nostyra. On desktop it is the default, and melonDS DS is there if a game does
not run ([how to switch](#choosing-an-emulator-core-experimental)). On Android, iOS and the web
it is the only core of the system.

- **Decrypted dumps only**, as with melonDS DS. No BIOS or firmware file is needed.
- **In-game saves are shared** with melonDS DS, with a backup before the first switch. Save states are not.
- **Loading a state takes the in-game save back, too**, as with melonDS DS.
- **Controls** are those above. On desktop R3 swaps the upper and the lower screen; there is no view side by side.
- **Closing the lid**, which some puzzles ask for: **Close the lid** in the pause menu, on Android and iOS in the
  in-game menu. On desktop it can have a hotkey (`toggle_lid`). Not in the browser.
- **Android and iOS**: a finger on the lower screen is the pen. The button with the arrows changes the size of the
  screens, and the choice is kept for each game and each way to hold the device. Hold the microphone button to blow.
- **Not yet**: games that save on NAND or on 8 MiB flash, DSi mode, Wi-Fi, the GBA slot.

### Nintendo GameCube and Wii

Played by [Nostyra GameCube](#nostyra-gamecube-experimental) unless you choose **Dolphin** (desktop only,
GPL-2.0-or-later; offered for download on the first Play with it, or Settings → Emulator cores;
`scripts/fetch-dolphin-core.*` for development). Discs are identified in the same way for both cores. The rest of this
section describes Dolphin; what is different with our core is under [Nostyra GameCube](#nostyra-gamecube-experimental)
and [Wii games](#wii-games-with-nostyra-gamecube-experimental). Installing Dolphin also downloads Dolphin's system
files (`Dolphin.zip`, one progress bar, all or nothing); the runner copies them into `<data>/system/dolphin-emu/Sys/`
before each start, as for the PSP. No BIOS / IPL is needed: Dolphin boots discs with its built-in replacement
(no GameCube boot animation) and has the Wii keys built in.

- **Needs OpenGL 3.3**, like Mupen64Plus-Next, Flycast and PPSSPP (same message and exit code 6 without it). Without
  it Dolphin would silently run with a black picture, so Nostyra stops with the message instead. The picture is
  rendered at the console's own size (1×, 640×528) and read back like every other system; a Wii game set to 16:9
  shows 16:9 and a normal window resizes to the new shape. Dolphin gets exactly OpenGL 3.3, so effects that need
  newer OpenGL (bounding box, GPU texture decoding) are missing: Paper Mario: The Thousand-Year Door / Super Paper
  Mario-type games can show glitches.
- **One CPU thread**: Dolphin runs single-core (CPU and graphics emulation on one thread). Demanding Wii games may
  not reach full speed on slower CPUs.
- **Game files**: GameCube `.iso`, `.gcm`, `.ciso`, `.gcz`, `.wia`, `.rvz`, homebrew `.dol` / `.elf` and `.m3u`
  playlists (up to 2 GiB); Wii `.iso`, `.ciso`, `.gcz`, `.wia`, `.rvz`, `.wbfs`, `.dol` / `.elf` (up to 8 GiB).
  Only the disc header is read (also inside compressed files): its magic decides GameCube or Wii, never the
  extension, so a PlayStation, PlayStation 2 or PSP `.iso` is never taken for a GameCube / Wii disc. A `.dol` /
  `.elf` with Wii-only code is a Wii program. An `.elf` that is not a
  PowerPC program (PSP, Dreamcast, PC) is skipped quietly. Not read: `.wad` (WiiWare / Virtual Console), `.tgc`,
  NKit, CHD, archives.
- **Identification**: by the 6-character game ID in the disc header (e.g. `GALE01`), matched against the Redump
  GameCube / Wii DAT by its 4-character code (`GALE` finds `DL-DOL-GALE-USA`). Discs are never hashed whole (1.4–8
  GB each), so the first scan stays fast; `.dol` / `.elf` files are hashed (small). The same game as `.iso` and
  `.rvz` is one game (one content id, one save folder). Covers come from libretro-thumbnails like every system.
- **Saves**: Dolphin keeps its own `User/` folder inside the game's save folder (`saves/gc/<game> [<ID>]/User/`,
  `saves/wii/…`): GameCube memory card saves (`User/GC/<region>/Card A/`, one file per save), the Wii NAND
  (`User/Wii/`) and the shader cache (`User/Cache/`, can reach tens of MB per game). There is no `save.srm`. Every
  game has its own memory card and NAND, so saves another game would read (Pokémon Colosseum / XD bonuses, Smash
  Bros. Brawl stages, Miis) are not visible across games.
- **Save states** work (about 90–120 MiB each, at most 256 MiB; saving pauses briefly); **run-ahead and rewind
  are off** (the pause menu says why). Continue waits for the game to boot. A state only loads in the Dolphin
  version that made it: after a core update the launcher hides Continue and marks old slots "made by another
  Dolphin version" (they cannot be loaded). A damaged or truncated state is refused before Dolphin sees it.
- **GameCube pad**: the GameCube buttons sit on the SNES positions (A, B, X, Y), the left stick is the control
  stick, the right stick the C-stick, LT / RT are the analog L / R triggers (pressure) and RB is Z; L3 / R3 click
  L / R digitally ("light press"). Both triggers are game buttons, so the pad's fast-forward / rewind holds give
  them up (the keyboard holds stay).
- **Wii Remote + Nunchuk**: every Wii game gets a Wii Remote with a Nunchuk. A / B on the pad's A / B, Nunchuk
  C / Z on X / Y, − / + on LB / RB, 1 / 2 on Start / Select, Home on R3, shake Nunchuk / Remote on LT / RT, left
  stick = Nunchuk stick, right stick = tilt the Remote. Controls shows every row with its Wii name.
- **Pointer (Wii Remote IR) = the mouse**: the game's own pointer follows the mouse over the picture (the whole
  picture is the TV the Remote points at). The OS cursor is hidden over the picture (the game draws its own) and
  comes back off the picture and while the pause menu is open. Mouse buttons do nothing: press A / B on the pad or
  keyboard. When the mouse leaves the picture the pointer stays at the nearest picture edge (Dolphin ignores
  "pointing off screen"). The game's pointer may not sit exactly under the mouse (Dolphin's default pointer angles).
  Only player 1 has a pointer; a pad-only player cannot aim (the right stick tilts the Remote).
- **HOME menu**: do not choose "Wii Menu" there: there is no Wii System Menu and the game hangs (Dolphin issue
  #508). Quit from Nostyra's pause menu instead.
- **Multi-disc (GameCube)**: put the discs in an `.m3u` (one row, identified by disc 1); pause menu → Disc swaps
  when the game asks.
- **Known limits**:
  - All discs and revisions of a game share its game ID, and so one save folder (memory card, NAND, shader cache):
    a loose disc-2 row sees disc 1's memory card save. A standalone disc-2 or Rev 1 row shows the name of the
    first DAT entry with that ID (usually disc 1 / Rev 0); a few games share one ID across releases the same way.
  - Save states stay per disc and revision: a state made on another disc or revision of the same game is refused
    ("made from another disc or revision"; the `.m3u` row has its own). Each save folder holds one resume point,
    so quitting disc 1 replaces disc 2's resume point (the disc-2 row then offers only Start fresh).
  - Mods, translations and hacks that keep the retail game ID share the save folder, memory card and shader cache
    with the retail game.
  - Moving several discs or revisions of one game to another folder at once can relink a file onto a sibling's
    row (they share one content id): play history / favourites may swap rows; saves are unaffected.
  - Windows CI runs no Dolphin save-state test (no OpenGL there); those run on Linux CI (llvmpipe) and on a PC
    with a GPU.
- Not yet with Dolphin: dual-core CPU, Vulkan / D3D, newer OpenGL for Dolphin (bounding box), 2× internal resolution /
  upscaling / widescreen-hack settings, your own IPL, a memory card / NAND shared by all games, 4 players,
  GameCube pad in Wii games, Classic Controller / sideways Remote, aiming with the right stick, mouse buttons as
  A / B, a pointer for player 2, motion / rumble, real Wii Remotes, `.wad`, `.tgc`, NKit, cheats, Game Boy Advance
  link, state compression, core options.

#### Nostyra GameCube (experimental)

A GameCube core written for Nostyra. On desktop it is the default, and Dolphin is there if a game does not
run ([how to switch](#choosing-an-emulator-core-experimental)). On phones and
in the browser it is the only core, and there is nothing to choose. It also plays
[Wii games](#wii-games-with-nostyra-gamecube-experimental); on desktop that is a choice of its own.

- **What it needs**: a graphics card with Vulkan, Direct3D 12 or Metal. No OpenGL, no BIOS file, and nothing to
  download. On an Intel processor from before 2013 or an AMD one from before 2015 most
  games are too slow.
- **In the browser** it needs WebGPU. Chrome and Edge have it on Windows and macOS; on Linux it may be turned off. Without
  it the game does not start and Nostyra says why. Expect about four times the work of the desktop app, so an older
  computer may be too slow. The first minutes of a new game can stop for a few seconds in all, while the browser prepares
  what the game draws.
- **On iPhone and iPad** it is much slower than on other devices: apps there may not translate a game's code, so the core
  reads it step by step. Expect full speed only for light games on a recent device. No iPhone has been measured yet.
- **Game files**: `.iso`, `.gcm`, `.rvz`, `.ciso`, `.gcz`, `.dol` and `.m3u`. It does not read `.wia` and `.elf`: for
  those choose Dolphin.
- **Resolution**: 1× to 4× the console's, in the pause menu's Options; **Graphics: High** in Settings stands for 2×. It counts from the next start. Phones and the browser always have 1×.
- **In-game saves**: one memory card per game, `gamecube-card-a.raw` in the game's save folder.
  - The first time you play a game with this core, the saves that Dolphin has for it are copied onto the new card.
    Dolphin's files stay as they are.
  - After that, each core has saves of its own. Nothing is copied back to Dolphin, and later saves from Dolphin do not
    appear here. To take them over again, quit the game and move `gamecube-card-a.raw` to another folder; what you
    saved with this core is then only in that file.
  - A few games tie their saves to the card they were made on and may refuse the copied ones.
  - Cloud saves bring the card to a phone and back, but not Dolphin's own files. To go on with a save from
    Dolphin on the phone, start the game once on desktop with Nostyra GameCube. The same goes for a Data folder that the
    browser shares with the desktop app: the browser does not copy Dolphin's saves.
- **Loading a state takes the memory card back, too**, also with Continue: what you saved in the game since then is
  gone. Continue warns you when the card is newer; loading a slot does not.
- **A save state has about 48 MB**, so ten slots and the resume point of one game take about 530 MB. **Run-ahead and
  rewind are off** (the pause menu says why).
- **Controllers**: four, laid out as with Dolphin, with analog triggers and vibration. In the browser a trigger is
  always pressed all the way, and there is no vibration.
- **Several discs**: put them in an `.m3u` and change them in the pause menu, on desktop only.
- **Speed**: on a Mac with an M4 Pro most of a game takes 1 to 5 ms of the 16.7 ms that a picture may take. The first time
  a game shows something new, it can stop for a moment; the next start is smoother.
- **The core is young, so save in the game, too.** Seven games were tried by a program that presses buttons, and nobody has
  played one through. Not tried at all: Windows, Linux, Intel and AMD processors, European and Japanese discs, games with
  two discs.
- Not there: online play, achievements, the microphone, the Game Boy Player and the broadband adapter.

#### Wii games with Nostyra GameCube (experimental)

On desktop it is the default. Choose Dolphin there if a game does not run, and for discs that are still encrypted; the
choice for the GameCube is one of its own. On phones and in the browser it is the only core. What it needs is as
[above](#nostyra-gamecube-experimental), on iPhone and iPad, too.

- **Game files**: `.rvz`, disc images that are already decrypted, and `.dol`. The core has no key of the console. The game
  does not start from an encrypted image, as a copy of a disc usually is, and Nostyra says why. It does not read
  `.wbfs`, `.wia` and `.elf`. For all of these choose Dolphin on desktop.
- **Large discs on Android**: a disc of more than 4 GiB plays only from the device or its SD card, not from the folder of a cloud app.
- **Controls** say how you hold the Wii Remote: in the pause menu's Options on desktop, in the pause menu on phones, in the
  bar at the bottom in the browser. They count at once, and phones and the browser keep them for each game. If a game asks
  for a Nunchuk or a sideways Remote, change them. This is what the buttons of a controller do:

  | Controller | Remote + Nunchuk, or Remote | Remote sideways |
  |---|---|---|
  | A / B | A / B | 2 / 1 |
  | X / Y | Nunchuk C / Z | A / B |
  | LB / RB | − / + | − / + |
  | Start / Select | 1 / 2 | + / − |
  | LT / RT | shake the Nunchuk / the Remote | shake the Remote |
  | Left stick | Nunchuk stick | control pad |
  | Right stick | pointer | tilt |
  | L3 | pointer to the middle | |
  | R3 | Home | Home |

  **GameCube pad** is for games that take one. Its triggers are always pressed all the way.
- **Touch controls on phones** change with it. The **Shake** buttons shake the Nunchuk or the Remote, and the **Tilt** stick
  of the sideways Remote turns it like a wheel.
- **Pointer**: the mouse over the picture, the right stick, or on phones a finger on the picture. Mouse buttons do nothing. In Dolphin the right stick tilts
  the Remote instead.
- **Up to four players.** The first Remote is there at once, the others when somebody presses a button on their controller. Remotes vibrate.
- **Picture**: 16:9 or 4:3, in the pause menu's Options, from the next start. The resolution is chosen there, too, or with **Graphics: High** in Settings (2×). Phones
  and the browser have 16:9 at the console's resolution.
- **In-game saves**: `wii-saves.bin` in the game's save folder. The first time you play a game with this core, Dolphin's
  saves of the game are copied into it; Dolphin's files stay as they are. After that each core has saves of its own, and
  nothing is copied back. Cloud saves bring the file to a phone and back. To go on with a save from Dolphin on a phone or in
  the browser, start the game once on desktop with this core.
- **Loading a state takes the saves back, too**, also with Continue. A save state has about 100 MB, so ten slots and the
  resume point of one game can take 1.1 GB. Run-ahead and rewind are off.
- **Speed**: on a Mac with an M4 Pro three games took 5 to 7 ms of the 16.7 ms that a picture may take. In Chrome on the same
  Mac Mario Kart Wii and New Super Mario Bros. Wii run at full speed, Super Mario Galaxy does not. On phones nothing has been
  measured.
- **The core is young, so save in the game, too.** Three games were tried by a program that presses buttons. A game
  was also played by hand on a Mac, for a few minutes, but nobody has played one through. Not tried at all:
  Windows, Linux, Intel and AMD processors, European and Japanese discs.
- Not there: the Classic Controller, the Remote's speaker, real Wii Remotes, the network, the Wii Menu, online play and
  achievements.

### Atari 2600, 7800 and Lynx

Played by **Nostyra Atari** (2600 and 7800) and **Nostyra Lynx** unless you
[choose](#choosing-an-emulator-core-experimental) **Stella** (Atari 2600, GPL-2.0-or-later), **ProSystem** (Atari 7800,
GPL-2.0) or **Handy** (Atari Lynx, zlib). The desktop app offers those three for download on the first Play with them
or in Settings → Emulator cores (`scripts/fetch-{stella,prosystem,handy}-core.*` for development); Android and iOS
include them. No BIOS is needed: the Nostyra cores never use one, ProSystem
starts cartridges directly and Handy has a built-in boot. A `7800 BIOS (U).rom` / `7800 BIOS (E).rom` or
`lynxboot.img` you put in `<data>/system/` yourself is used by ProSystem or Handy; Nostyra does not check or manage these
files.

- **Game files**: Atari 2600 `.a26` and `.bin` (2 KiB to 1 MiB); Atari 7800 `.a78` (with or without the A78
  header; GoodTools names headerless dumps `.a78`) and `.bin`; Atari Lynx `.lnx` (with or without the LNX
  header), `.lyx` (raw cartridge) and homebrew `.o` / `.bll` (BS93 programs; a `.o` that is not one, e.g. a C object
  file, is ignored without a message).
- **`.bin` files**: Mega Drive and PlayStation share this extension, so a loose `.bin` is listed as Atari 2600
  or 7800 **only when its hashes are in the bundled No-Intro DAT** (checked after the Mega Drive header and the
  PlayStation disc probe have rejected it; disc track files are never taken). Unknown `.bin` files (homebrew,
  hacks, bad dumps) stay under "files not added" with the old reason plus "also not a known Atari 2600 / Atari
  7800 dump (homebrew: use .a26 / .a78)": rename them to `.a26` / `.a78`. A `.bin` inside a ZIP is not looked
  up in the DATs: unzip it or rename it to `.a26` / `.a78` (zipped `.a26`, `.a78`, `.lnx`, `.lyx` and `.o`
  work with **Scan ZIP archives**).
- **Identification**: the whole file against the No-Intro DAT; a headered `.a78` / `.lnx` also matches the
  DAT's headerless entry. The save folder follows the whole file, so an `.a78` and its headerless `.bin` twin
  are two games with separate saves.
- **Saves**: the consoles have no battery saves (no `save.srm`): progress is save states. Lynx cartridges with an
  EEPROM save to `saves/lynx/<game> [<ID>]/content.eeprom`, which Handy writes on Reset game and when the game
  closes normally; a crash or a killed runner loses the EEPROM writes of that session. Renaming the ROM or moving
  the data folder keeps the file (the whole save folder moves). Nostyra Lynx uses the same file and writes it while
  you play.
- **Save states, run-ahead and rewind** work on all three. Stella and Handy show one stale frame right after a
  state load (the next frames are exact). A Lynx state only loads in the Handy version that made it.
- **Pads**: 2600: B = Fire, Select = Game Select, Start = Game Reset, L / L2 = left difficulty A / B, R / R2 =
  right difficulty A / B, L3 = Colour, R3 = B/W (the triggers press L2 / R2, so their fast-forward / rewind
  holds give way). 7800: B = Button 1, A = Button 2, X = Reset, Select, Start = Pause, L / R = left / right
  difficulty (A while held, B otherwise). Lynx: A, B, L = Option 1, R = Option 2, Start = Pause. Paddle,
  driving and keypad games play with the D-pad.
- **Lynx screen**: vertical games are rotated automatically (from the cartridge header or the core's list of known
  games) and a normal window resizes to the new shape; there is no rotate button.
- Not yet: analog paddles / driving controllers / keypads, latched 7800 difficulty switches, a BIOS setting,
  Atari 5200 / Jaguar / ST, `.bin` lookup inside ZIPs, Lynx EEPROM sync with Handy in Nostyra Online, core options.

### Sony PlayStation 2

Played by [Nostyra PS2](#nostyra-ps2-experimental), which needs no BIOS, unless you choose **PCEE2** (the PCSX2 libretro
core, upstream PCSX2 v2.9, GPL-3.0-or-later; offered for download on the first Play with it, or Settings → Emulator
cores; `scripts/fetch-pcee2-core.*` for development; a 44 MiB core, never bundled). PCEE2 is there on **desktop only**. Discs are identified in the same way for both cores. The rest of this section
describes PCEE2; what is different with our core is under [Nostyra PS2](#nostyra-ps2-experimental). Of PCEE2, Windows
and Linux builds are the targets (macOS later; the buildbot ships the core for all three) — tested on Windows so far.

- **BIOS — required with PCEE2**: it has no built-in BIOS replacement, so a game starts only with a BIOS dumped from
  **your own console**. Settings → BIOS → PlayStation 2 → **Add BIOS file…** accepts the dump under any name
  (`SCPH-39001_….BIN`, `SCPH-77001_….ROM0`, …): Nostyra checks that the file is a 4–8 MiB PS2 ROM with a
  `ROMVER` entry (the `.ROM1` / `.ROM2` / `.DIFF` / `.NVM` / `.MEC` files beside a dump are not the BIOS and are
  refused with that reason), stores it as `<data>/system/pcsx2/bios/<name>.bin` and copies its sidecars with the
  same name (`.rom1`, `.rom2`, `.erom`, `.nvm`, `.mec`). Settings lists every dump with its version, region and
  date ("v1.60 · USA · 2002-02-07"; v1.00 gets a warning — prefer a later version) and shows which file each disc
  region (JP / US / EU) boots: a valid BIOS of the disc's region, else any valid BIOS, newest version first (the
  runner picks the same file and logs it). Several dumps may coexist. The folder must stay writable: the core
  creates `<name>.nvm` / `.mec` (clock, settings) beside the dump on the first boot. Without any valid BIOS, Play with
  PCEE2 opens the **"PlayStation 2 BIOS needed"** dialog before anything starts: **Choose BIOS file…** imports the dump
  exactly like Settings → BIOS and then starts the game; **Settings** opens the BIOS section. (Should the folder be
  emptied after that check, the runner still refuses before the core loads: "PlayStation 2 needs your BIOS dump —
  Settings → BIOS", exit code 4.) Nostyra never includes or downloads a BIOS.
- **Game files**: `.iso`, raw `.bin` (+ `.cue`; PS2 CD games), `.chd` (`chdman createdvd` for DVDs, `createcd` for
  CDs), `.cso` / `.zso` (CISO / LZ4) and `.m3u` multi-disc playlists (the first disc identifies the game; pause
  menu → Disc swaps), up to 9 GiB (dual-layer DVD-9). Recognised by content (`PLAYSTATION` volume + a
  `SYSTEM.CNF` `BOOT2 = cdrom0:\…` line), never by extension: a PS1 `.bin` / `.iso` stays PlayStation (PS1 discs
  carry the licence text, PS2 discs do not), a PSP / GameCube / Wii image is never claimed; an unknown `.bin` now
  reads "not a PlayStation or PlayStation 2 disc". Not read: `.gz`, homebrew `.elf`, `.mdf` / `.nrg` / `.img`.
- **Identification**: by the disc's serial (`SLPS-25497` from `BOOT2`) against the Redump PlayStation 2 DAT —
  discs are never hashed whole (0.1–8.5 GB each), the scan reads about 22 KiB per disc. The content id is the
  serial, so every dump of one serial (`.iso`, `.chd`, `.cso`, Rev 0 / Rev 1, hacks keeping the retail serial) is
  one game with one save folder and the first DAT entry's name; Redump hash verification is not available (as for
  GameCube / Wii). A disc whose `BOOT2` names no serial-shaped executable (homebrew, demo discs:
  `BOOT2 = cdrom0:\BOOT.ELF;1`) is identified by its volume id + boot path instead (no DAT name; two builds sharing
  both share saves). Covers come from libretro-thumbnails like every system.
- **Memory cards** (PCEE2): shared by every game, as on a real console: `<data>/system/pcsx2/memcards/Mcd001.ps2` and
  `Mcd002.ps2` (8 MiB each, created by the core at the first boot; the game or the PS2 browser formats them on
  first use). No per-game cards, no card import or UI. Settings → Data folder → Change… moves the whole `system/`
  folder (BIOS and cards included); there is no backup feature — copy the two files yourself. `saves/ps2/<game>
  [<ID>]/` holds only save states of PCEE2, and everything of Nostyra PS2.
- **Save states** work (96 MiB each, about 0.2–0.3 s to save; cap 128 MiB); **run-ahead and rewind are off**
  (the pause menu says why). A state loads only in the PCEE2 version that made it (after a core update Continue
  is hidden and old slots read "made by another PCEE2 version") and only on the disc / revision it came from
  ("made from another disc or revision": the state remembers the boot executable). Damaged or truncated states
  are refused before the core sees them (PCEE2 would accept them). Continue works right after start (no boot
  wait); the resume point is saved every 3 minutes. One black frame may show right after a state load with
  OpenGL (core behaviour).
- **Graphics**: OpenGL on the hidden 3.3 context when the PC has one (PCEE2 adds its own shared 4.6 context for
  its GS thread), native resolution (1×; 2× costs about 30 ms per frame to read back on the spike PC). Without
  OpenGL 3.3 the core falls back to its own Vulkan readback device with a correct picture (one more frame of
  latency) instead of stopping — no exit 6 for the PS2. Full speed needs a 4-core Haswell-class CPU or better and
  a GPU. The picture changes size by game (640×448, 512×448, …) without moving the window. 59.94 fps, 48 kHz.
- **Pads**: DualShock 2 on ports 1–2: Cross = B, Circle = A, Square = Y, Triangle = X, L1 / R1 = L / R, L2 / R2 =
  the triggers (digital; so the pad's fast-forward / rewind holds give them up), L3 / R3 = stick clicks, both
  sticks. Keyboard as PlayStation plus I/J/K/L = left stick, T/F/G/H = right stick; L3 / R3 have no keyboard
  default. No pressure-sensitive buttons, no rumble, no multitap.
- **RetroAchievements**: supported (RA console 21; the disc is hashed the way RA does, through Nostyra's own
  readers for `.chd` / `.cso` / `.zso`). Hardcore (when enabled) requires cheats, EE over- / underclock, widescreen
  and no-interlacing patches off — Nostyra fixes them so.
- **Known limits**: dumps of one serial share saves and name (above); a `.bin` without its `.cue` plays, but a
  multi-track CD game then has no CD audio; the real-core PS2 tests need your BIOS (`NOSTYRA_PS2_BIOS_DIR`), so
  they never run in CI; Linux / macOS not tested yet.
- Not yet with PCEE2: Vulkan / Direct3D host backends, upscaling / widescreen / aspect settings, per-game memory cards
  or a card UI, multitap, pressure-sensitive buttons, rumble, light guns / USB devices, cheats (`.pnach`), `.gz`,
  homebrew `.elf` in the library, core options.

#### Nostyra PS2 (experimental)

A PlayStation 2 core written for Nostyra. On desktop it is the default, and PCEE2 is there if a game does
not run ([how to switch](#choosing-an-emulator-core-experimental)). On phones and in the browser it is the only core.

- **What it needs**: a graphics card with Vulkan, Direct3D 12 or Metal. **No BIOS file**, no OpenGL, and nothing to
  download. On an Intel processor from before 2013 or an AMD one from before 2015 heavy 3D games are too slow.
  The browser needs WebGPU, as [for the GameCube](#nostyra-gamecube-experimental).
- **On iPhone and iPad** it is much slower, for the same reason as [Nostyra GameCube](#nostyra-gamecube-experimental): expect
  full speed only for light games on a recent device.
- **Game files**: `.iso`, `.cue` / `.bin`, `.cso`, `.zso` and `.chd`. Discs cannot be changed while a game runs. Of an `.m3u`
  the first disc plays (phones do not list `.m3u`); for the others choose PCEE2 on desktop.
- **Large discs on Android**: a disc of more than 4 GiB plays only from the device or its SD card, not from the folder of a cloud app.
- **Memory card**: one per game, `ps2-card-1.ps2` in the game's save folder (8 MB, slot 1 only). A game that has none
  yet starts with a copy of PCEE2's card in slot 1, if there is one, so your saves come along. After that each core
  writes to its own card. To bring later saves over, quit the game and copy PCEE2's
  `<data>/system/pcsx2/memcards/Mcd001.ps2` over that file, under its name; the format is the same. The other direction
  works too, but PCEE2's card belongs to all games, so keep a copy of it. Cloud saves bring the card of this core to a phone
  and back. Phones and the browser do not copy PCEE2's card: for that, start the game once on desktop with this core.
- **Loading a state takes the memory card back, too**, also with Continue: what you saved in the game since then is
  gone. Continue warns you when the card is newer; loading a slot does not.
- **A save state has about 51 MB**, so ten slots and the resume point of one game take about 560 MB. **Run-ahead and
  rewind are off** (the pause menu says why).
- **Controllers**: two, laid out as with PCEE2, with vibration (not in the browser). Buttons are pressed all the way or not at
  all. The touch controls on phones are those of the PlayStation, with both sticks always on.
- **RetroAchievements** work, as with PCEE2.
- **Resolution**: that of the console; there is nothing to set.
- **Too slow?** Set **Graphics** to **Low** in Settings, or on desktop in the pause menu's Options, where it counts at once: the core then
  leaves out pictures while the game falls behind. On an iPhone 11 Pro a heavy scene of Final Fantasy X went from about 77 to
  about 99 % of full speed. It does not help where the processor is too slow even without drawing.
- **Speed**: on a Mac with an M4 Pro a battle in Berwick Saga takes 4 ms and one in Final Fantasy X 7 ms of the 16.7 ms
  that a picture may take. In Chrome on the same Mac both run at full speed.
- **The core is young, so save in the game, too.** Those two games were tried by a program that presses buttons. A game
  was also played by hand on a Mac, for a few minutes, but nobody has played one through. Other games may stop,
  or show or play something wrong; then go back to PCEE2. Not tried at all: Windows, Linux, Intel and AMD processors,
  European discs, games on CD.
- Not there: the second card slot, multitap, pressure-sensitive buttons, USB devices, the network and online play.
