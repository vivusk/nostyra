# Nostyra

## Branching
- All work happens on `dev`. Never commit directly to `main`.
- `main` only moves at release time: one commit per release whose tree is exactly `dev`'s tree, tagged `v<version>`. The release is built from that commit.

## Release
1. On `dev`: bump the version in `Cargo.toml` (`[workspace.package]`), `apps/launcher/src-tauri/tauri.conf.json` and `apps/launcher/package.json`; for a new Google Play upload also raise `bundle.android.versionCode` in `apps/launcher/src-tauri/tauri.android.conf.json` by 1 (the iOS build number needs no edit: Xcode picks the next free one on export); write `docs/release-notes-v<version>.md`; commit and push `dev`.
2. GitHub → Actions → **Release** → Run workflow → version + headline (`.github/workflows/release.yml`). It commits `dev`'s tree on `main`, tags it, builds the Windows portable zip, the Windows installer and the signed + notarized macOS DMG, and creates the GitHub Release with all three attached. With the `ANDROID_UPLOAD_*` secrets set it also builds the signed Play AAB as the run's `android` artifact (uploaded to Play Console by hand).
3. Local fallback: `scripts/release.ps1` + `scripts/build-portable.ps1`, then `scripts/build-installer.ps1` (Windows), `scripts/release-macos.sh` (macOS), `scripts/build-android-release.sh` (Google Play AAB), `scripts/build-ios-release.sh` (App Store IPA, uploaded by hand).

## Free forever

- Every Nostyra edition stays free, including Android and iOS. Allow no ads, in-app purchases, subscriptions, paid tiers, Pro editions or in-app donation buttons.
- Snes9x and Genesis Plus GX prohibit commercial use. The additional permissions in [LICENSE](LICENSE) under GPLv3 §7 require compliance with each core's license.
- Keep Nintendo, Sega, Sony and Atari logos, console images and game screenshots out of every Google Play and App Store listing, and keep their names out of the app name, short description, icon, feature graphic and screenshots. The full description may end with one plain-text compatibility line naming the supported systems, followed by a statement that Nostyra is not affiliated with or endorsed by those companies. Use system names elsewhere only to describe compatibility in the app and documentation.
- Never distribute ROMs or BIOS files or suggest ROM download sources.
- For store listing screenshots, use only project-authored ROMs from `test-assets/roms` or homebrew with permission.
- Obtain the project owner's approval before changing any of these rules.
