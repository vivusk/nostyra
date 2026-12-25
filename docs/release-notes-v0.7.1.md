# Nostyra 0.7.1 release notes

## Download

| File | Platform |
|------|----------|
| `Nostyra-0.7.1-windows-x64-portable.zip` | Windows 10/11 x64. Unzip and run `Nostyra.exe`. |
| `Nostyra-0.7.1-macos-universal.dmg` | macOS on Apple Silicon and Intel. The DMG is signed and notarized. |
| `Nostyra-0.7.1-android-arm64.apk` | Android 10 or later on ARM64 phones and tablets. Test build: it updates the 0.7.0 APK in place. Read [Android test build](https://github.com/vivusk/nostyra/releases/tag/v0.7.0) before you switch to the Google Play version. |
| [App Store](https://apps.apple.com/app/nostyra/id6849864456) | iPhone and iPad with iOS 16 or later. Free. |

## Desktop

- **Nintendo 64 works on Mac.** Games no longer quit right after starting or show a black screen. The same crash fix covers other systems that draw with OpenGL, such as Dreamcast, PSP and GameCube.
- **Data folder first.** First-time setup asks where to keep your data before it asks for your ROM folders.
- **Safer Local folder sync.** Nostyra ignores Syncthing conflict copies and waits for save files that have not arrived yet before it reports a damaged copy.
- **Sign out clears this device only.** Signing out of Google Drive, or switching to a Local folder, deletes the Google sign-in on this device and leaves your other devices signed in.
- **Privacy policy link** in **Settings → App → About**.
- Cloud saves no longer lists OneDrive and Dropbox, which are not supported yet.

## iPhone and iPad

Nostyra is now on the [App Store](https://apps.apple.com/app/nostyra/id6849864456) for iOS 16 or later.

- It plays NES, SNES, Game Boy / Color / Advance, Mega Drive / Genesis, Master System, Game Gear, SG-1000, Atari 2600 / 7800 / Lynx and PlayStation with touch controls or a gamepad.
- Save states for SNES and Sega games use the same files as desktop and Android.
- Cloud saves work through Google Drive or a folder in Files, including iCloud Drive.
- RetroAchievements works in softcore mode.

## Android

- **Local folder sync.** Choose a folder in Cloud saves to exchange saves with your computer through a folder sync app.
- **Tablet layout.** Tablets get a navigation rail on the left, a wider Library grid, and touch controls placed near the screen edges.
- Game details show the real file name instead of a percent-encoded one.
- The app icon follows the system light or dark mode on launchers that support it.

## Compatibility and support

- Online play uses the same protocol as 0.7.0.
- See the [README](https://github.com/vivusk/nostyra/blob/v0.7.1/README.md) and the [user guide](https://github.com/vivusk/nostyra/blob/v0.7.1/docs/user-guide.md) for supported systems, privacy details and how to create a bug report.
