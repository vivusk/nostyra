# Nostyra — App Store Listing Draft (iOS)

Draft metadata for App Store Connect, written to comply with Nostyra's **Free forever** rules (`CLAUDE.md`) and GPLv3 §7 additional permissions (`LICENSE`).

## App Information

- **Name:** `Nostyra`
- **Subtitle:** `Classic Game Library & Player` (29 / 30 chars)
- **Category:** Games (Primary)
- **Bundle ID:** `com.nostyra.launcher`
- **Price:** Free (all territories)
- **In-App Purchases:** None
- **Ads / Subscriptions / Paid Tiers:** None
- **Mac Availability:** **Disabled** — uncheck *"Make this app available on Mac"* in App Store Connect (macOS has its own signed DMG release).
- **Privacy Policy URL:** `https://nostyra.com/privacy/` *(must include the iOS section in `nostyra-web` before submitting for review)*
- **Support URL:** `https://github.com/vivusk/nostyra/issues`
- **Marketing URL:** `https://nostyra.com`

## Promotional Text (max 170 chars)

```text
Organise your own classic game library, play with touch or a controller, and sync saves across your devices. Completely free and open source — no ads, no IAP.
```
*(159 chars)*

## Keywords (max 100 chars, comma-separated)

```text
retro,emulator,classic,games,rom,libretro,save states,controller,gamepad,cloud saves,open source
```
*(96 chars)*

## Full Description

```text
Nostyra is a free, open-source retro game library and classic game player.

Point Nostyra at a folder of games you already own in the Files app, organised however you like. Every file is identified by its content, so moving or renaming a file keeps your play history and saves intact.

FEATURES
• Clean, fast library with automatic metadata and optional cover art
• Touch controls tuned for portrait, landscape, and iPad split layouts, plus full Bluetooth / MFi controller support
• Save states with thumbnails and automatic resume points
• Fast-forward and rewind (where supported by the core)
• Optional cloud save sync using your own Google Drive or a shared folder in Files (such as iCloud Drive) — no Nostyra account or server required
• Optional RetroAchievements (softcore) with credentials kept in the device Keychain
• 100% free and open source (GPL-3.0) with no ads, no subscriptions, and no in-app purchases

IMPORTANT
Nostyra does not include any games, ROMs, or BIOS files, and never downloads or links to game files. You must supply your own legally obtained game backups.

Supported systems: NES, SNES, Game Boy, Game Boy Color, Game Boy Advance, Sega Mega Drive / Genesis, Master System, Game Gear, SG-1000, Atari 2600, Atari 7800, Atari Lynx, and PlayStation.
Nostyra is an independent open-source project and is not affiliated with, endorsed by, or sponsored by any of those hardware or software companies.
```

*(Note: if the Phase 7 PS1 benchmark decides to drop PS1, remove it from the compatibility line above before submitting.)*

## Screenshots Plan

All screenshots must be captured **exclusively** using project-authored GPLv3 test ROMs from `test-assets/roms/` (never commercial titles, never hardware photos, never third-party brand logos).

| Device class | Required size | Capture source |
|---|---|---|
| iPhone 6.9" / 6.5" | 1320×2868 or 1284×2778 | iPhone Air (or Simulator matching App Store Connect's required slot) |
| iPad 13" | 2064×2752 | iPad Pro M1 (or 13" iPad Pro Simulator if the physical unit is 11") |

Recommended shots (4–5 per device class):
1. **Home / Library** populated with project test ROMs.
2. **Portrait gameplay** showing the 4:3 viewport and graphite touch controls on `nostyra-test.sfc`.
3. **Landscape gameplay** showing full-width play with touch controls on `nostyra-test.gba` or `nostyra-test.gen`.
4. **In-game menu & save states** showing slot thumbnails and speed controls.
5. **Settings → Cloud saves** showing Google Drive and Local folder options (no real account emails visible).

## App Review Notes

```text
Nostyra is a free, open-source retro game emulator (App Store Review Guideline 4.7).
- The app bundles no games, ROMs, or BIOS files, and does not provide any links or built-in downloader for games.
- All bundled emulation cores are compiled from public open-source repositories; full source code, build instructions, and licences are available in Settings → About → Open-source licences and at https://github.com/vivusk/nostyra.
- No account is required to use the app. Google Drive sync and RetroAchievements are optional user-initiated integrations.
- Export compliance: ITSAppUsesNonExemptEncryption is set to false. The app uses standard HTTPS (TLS) for optional user-initiated authentication/sync and local AES-GCM encryption solely for protecting cached credentials/data on-device (exempt under Apple's encryption regulations).
- To test gameplay during review, copy one of our self-authored GPLv3 test ROMs (attached in review materials / available in test-assets/roms/ in our public repository, e.g. nostyra-test.sfc) into a folder in the Files app, then open Nostyra → Settings → ROM folders → Add folder, select that folder, and tap Play.
```

## App Privacy (App Store Connect Questionnaire)

- **Data Used to Track You:** None (`NSPrivacyTracking = false`).
- **Data Linked to You / Data Not Linked to You:** Nostyra has no backend server and collects no analytics, telemetry, or diagnostics. Optional user-initiated sign-in to third-party services (Google Drive, RetroAchievements) communicates directly from the device to those services. Declare any required third-party-account items according to Apple's current App Privacy questionnaire if applicable; otherwise select **"Data Not Collected"**.
