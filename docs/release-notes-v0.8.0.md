# Nostyra 0.8.0 release notes

## Download

| File | Platform |
|------|----------|
| `Nostyra-0.8.0-windows-x64-setup.exe` | Windows 10/11 x64. Installs for your user account; no administrator rights needed. |
| `Nostyra-0.8.0-windows-x64-portable.zip` | Windows 10/11 x64. Unzip and run `Nostyra.exe`; nothing is installed. |
| `Nostyra-0.8.0-macos-universal.dmg` | macOS on Apple Silicon and Intel. The DMG is signed and notarized. |

This release has files for Windows and macOS only. The phone apps and Nostyra Online get the changes listed for them below with updates of their own.

## Nostyra's own emulator cores

A core is the part of the app that acts as the console. Nostyra now has cores of its own, written from scratch for all 20 systems, and **games play on them by default**. They are still **experimental**: if a game does not run or looks wrong, choose the system's other core where there is one.

- **No extra files.** The cores come with the app, and none of them needs a BIOS file.
- **Save states that work on every device.** A save state of a Nostyra core works the same on computers, on phones and in the browser. On PlayStation, Nintendo DS, Nintendo 64, Dreamcast, GameCube, Wii and PlayStation 2 it also holds the in-game save: loading an old state takes that save back to the same moment.
- **Faster fast-forward.** In our tests on a Mac, games for the cartridge systems, PlayStation and Nintendo DS ran from 1.5 to more than 20 times as fast as on the desktop app's earlier cores when nothing limited the frame rate. The other systems have not been compared.
- **Your in-game saves go on.** Nostyra keeps a copy of them from before the switch. One exception: Nostyra PSP cannot read saves made in PPSSPP, because they are encrypted. GameCube, Wii and PlayStation 2 games start with a copy of your saves and keep their own from then on. [More about switching](https://github.com/vivusk/nostyra/blob/v0.8.0/docs/user-guide.md#choosing-an-emulator-core-experimental).
- **Known limits.** Encrypted PSP games do not start, and Wii discs must be decrypted already. GameCube, Wii and PlayStation 2 need a graphics card with Vulkan, Direct3D 12 or Metal, or a browser with WebGPU. Few games of these three systems have been tried so far, and only on Macs with Apple silicon, not on Windows. On the desktop, choose the system's other core for files that ours do not read: Dreamcast `.cdi`, GameCube `.wia` and `.elf`, and Wii `.wbfs`, `.wia` and `.elf`.

## Desktop

- **Windows installer.** Besides the portable zip there is now a setup program. The first time, it asks for your data folder and, if you like, your ROM folder, which Nostyra then scans when you first start it. Later versions install over it without asking for the folders again, and uninstalling leaves your library, saves and settings alone. [How to install](https://github.com/vivusk/nostyra/blob/v0.8.0/docs/user-guide.md#install-windows).
- **Choose the core when you play.** Every system has a second core to choose: on the game's page, in the window that opens when you press Play, or in **Settings → Gameplay**. It is one choice for all games of the system.
- **Graphics: Low, Normal or High**, in **Settings → Gameplay**. High draws GameCube and Wii games at twice the resolution. Low is for PlayStation 2 games on a slow computer: it leaves out some pictures so that the game keeps its speed. Both need Nostyra's own cores.
- **Large games appear at once.** PlayStation, Dreamcast, PSP and Nintendo DS games over 32 MB are listed as soon as the beginning of the file is read; the rest is read in the background. Games that you move to another drive are recognised without being read again.
- **Much smaller save states**, for every core. In our tests a Wii state shrank from 100 MB to 27 MB and one of the Nintendo 64 from 17 MB to 1 MB, so cloud saves have less to send.
- **Save states of your other computers are safe.** If a computer had synced a game with **Also sync save states** off, turning it on could delete the states of your other computers. Update Nostyra on every computer that you sync: older versions still do it.
- **Online play for Nintendo 64 and Atari Lynx** (experimental), on Nostyra's own cores. Everyone plays on the host's core.
- **Online games leave your own saves alone.** Joining or watching a PlayStation game could change your memory card 2.
- **Cloud-save folder warning.** Nostyra warns you when the folder you pick as data folder is the one your cloud saves sync through. You can still use it, but a different folder is safer.
- **A tidier library.** A Dreamcast game with both a `.gdi` and a `.cue` file is listed once, a disc game without its `.cue` file is named once instead of once for every track, and the hidden files that macOS leaves on external drives are passed over.
- **What's New**, below Library, explains what changed in the version you have.
- Damaged `.chd` files are refused. Before, they could use up the memory or never finish opening.

## iPhone, iPad and Android

- **Seven new systems** (experimental): Nintendo DS, Nintendo 64, Dreamcast, PSP, GameCube, Wii and PlayStation 2, each with touch controls. They are demanding: older devices may be too slow. On iPhone and iPad only light GameCube, Wii and PlayStation 2 games can reach full speed.
- **PlayStation 2 games too slow?** Set **Settings → Gameplay → Graphics** to **Low**. While your device falls behind, some pictures are left out so that the game keeps its speed.
- **Arrange the touch controls your way.** Move or hide any button, also save, load and fast-forward, and move or resize the picture. Buttons line up by themselves and never cover each other. Choose **Edit controls** in the menu of a game, or a system in **Settings → Gameplay → Touch controls**. Menu can be moved but not hidden.
- **The right buttons for every system.** NES, Game Boy, Game Boy Advance, Sega and Atari games now show the buttons of their own controller, with its names, instead of those of the SNES. The Atari 2600 and 7800 also show the switches of the console.
- **Save states of every system sync.** With cloud saves on, slots 0–9 and the resume points of Nostyra's cores go between your phone and your computers. If you left a game on two devices before they synced, the newer resume point is used and the other is kept as a backup.
- **PlayStation memory card 2 is kept** on iPhone and iPad. Saves on the second card were lost when you left the game.
- The pause menu opens in full, so you no longer have to pull it up or scroll. **Exit** is beside **Resume**.
- The touch stick reacts at once when your thumb comes down beside its middle and stays there.
- On Android, a slow start of a game no longer causes short gaps in the sound for the rest of it.
- Disc games that are not in the database keep the name of their file.

## Nostyra Online

- **Seven new systems** (experimental), the same as on phones. GameCube, Wii and PlayStation 2 need a browser with WebGPU and a fast computer. If a PlayStation 2 game is too slow, set **Settings → Gameplay → Graphics** to **Low**.
- **Cloud saves** (experimental), through a local folder that a sync app such as iCloud Drive, OneDrive or Dropbox shares with your other devices. In-game saves, save states and resume points of every system go between the browser, computers and phones. This needs Chrome or Edge 137 or newer; Google Drive cannot be connected directly in the browser yet. [How to turn it on](https://github.com/vivusk/nostyra/blob/v0.8.0/docs/user-guide.md#cloud-saves-in-the-browser).
- **Shared save states.** With the same Data folder, the browser and the desktop app use the same save states and resume points of Nostyra's cores.
- In-game saves are written before the larger resume point, so a full browser storage no longer costs you your progress.

## Compatibility and support

- **Your older save states are kept, but belong to the core that made them.** Choose the core you used before to load them.
- **Nostyra 0.7.1 and older call the new save states damaged.** Update Nostyra on every computer that shares your saves, and on phones as soon as their update is there. Until then a phone goes on syncing in-game saves, but it cannot use save states made with 0.8.0. States made by older versions still load.
- Online play uses the same protocol as 0.7.1. On a Nostyra core, all players need the same Nostyra version.
- See the [README](https://github.com/vivusk/nostyra/blob/v0.8.0/README.md) and the [user guide](https://github.com/vivusk/nostyra/blob/v0.8.0/docs/user-guide.md) for supported systems, privacy details and how to create a bug report.
