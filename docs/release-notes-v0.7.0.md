# Nostyra 0.7.0 release notes

## Download

| File | Platform |
|------|----------|
| `Nostyra-0.7.0-windows-x64-portable.zip` | Windows 10/11 x64. Unzip and run `Nostyra.exe`. |
| `Nostyra-0.7.0-macos-universal.dmg` | macOS on Apple Silicon and Intel. The DMG is signed and notarized. |
| `Nostyra-0.7.0-android-arm64.apk` | Android 10 or later on ARM64 phones and tablets. Test build, see [Android test build](#android-test-build). |

## What's new

- **Google Drive cloud saves for every desktop system.** Drive sync previously covered NES, SNES and Game Boy Advance. It now syncs saves for all desktop systems, including PS2 memory cards. **Also sync save states** still adds slots and the resume point.
- **Sync status after you quit.** The launcher shows "Syncing saves…" while a game's saves upload, then "Saves synced" for 5 seconds. When the cloud copy differs, the notice has a **Resolve** button that opens the conflict dialog.
- **Faster sync.** Saves that have not changed are no longer checked or transferred again.
- **Keyboard turbo.** While playing, hold either **Shift** with a bound gameplay key to repeat that input (3 frames pressed, 3 frames released). Right Shift on its own still sends Select when released.
- **Save states shared with Android.** SNES (Snes9x) and Sega (Genesis Plus GX) save states use the same files and slots 0–9 on desktop and Android, so a state made on one loads on the other.

## Licence

- LICENSE adds GPLv3 §7 permissions: Nostyra may ship with cores whose licences are not GPL-3-compatible, and through app stores. Every Nostyra edition stays free: no price, ads, in-app purchases or paid tiers.

## Android test build

Nostyra for Android is in closed testing on Google Play. Until it is available there, you can install this APK to try it:

- Allow installs from your browser or file manager when Android asks, then open the APK. Check the file against `Nostyra-0.7.0-android-arm64.apk.sha256` if you like.
- It plays NES, SNES, Game Boy / Color / Advance, Mega Drive / Genesis, Master System, Game Gear, SG-1000, Atari 2600 / 7800 / Lynx and PlayStation with touch controls or a gamepad.
- **Moving to the Google Play version later:** Play signs the app with a different key, so Android cannot update this APK from Play. Uninstall it first, which deletes the saves stored on the phone. Turn on Google Drive sync in Settings and let it finish before you uninstall, then sign in again in the Play version.

## Compatibility and support

- Online play uses the same protocol as 0.6.4.
- See the [README](https://github.com/vivusk/nostyra/blob/v0.7.0/README.md) and the [user guide](https://github.com/vivusk/nostyra/blob/v0.7.0/docs/user-guide.md) for supported systems, privacy details and how to create a bug report.
