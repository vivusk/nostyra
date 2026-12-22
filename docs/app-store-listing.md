# Nostyra — App Store Listing Draft (iOS)

Draft metadata for App Store Connect, written to comply with Nostyra's **Free forever** rules (`CLAUDE.md`) and GPLv3 §7 additional permissions (`LICENSE`).

## App Information

- **Name:** `Nostyra`
- **Subtitle:** `Classic Game Library & Player` (29 / 30 chars)
- **Category:** Games (Primary)
  If App Store Connect requires a game licence for Vietnam, remove the Vietnam storefront or change the primary category to Entertainment.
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
*(158 chars)*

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
5. **Settings → Online → Cloud saves** showing Google Drive and Local folder options (no real account emails visible).

## App Review Notes

```text
Nostyra is a free, open-source retro game emulator (App Store Review Guideline 4.7).
- The app bundles no games, ROMs, or BIOS files, and does not provide any links or built-in downloader for games.
- All bundled emulation cores are compiled from public open-source repositories; full source code, build instructions, and licences are available in Settings → App → About → Open-source licences and at https://github.com/vivusk/nostyra.
- No account is required to use the app. Google Drive sync and RetroAchievements are optional user-initiated integrations.
- Export compliance: ITSAppUsesNonExemptEncryption is set to false. The app uses standard HTTPS (TLS) for optional user-initiated authentication/sync and local AES-GCM encryption solely for protecting cached credentials/data on-device (exempt under Apple's encryption regulations).
- To test gameplay during review, copy one of our self-authored GPLv3 test ROMs (attached in review materials / available in test-assets/roms/ in our public repository, e.g. nostyra-test.sfc) into a folder in the Files app, then open Nostyra. On first launch tap Choose folder. Otherwise go to Settings → Library → ROM folders → Add ROM folder. Select the folder, open the game in Library, and tap Play.
```

## Age Rating (App Store Connect questionnaire)

**Expected global rating: 4+.** Nostyra ships no games or media. The user loads their own files. There are no ads,
purchases, chat, social features or in-app browser.

| Section | Question | Answer |
|---|---|---|
| In-App Controls | Parental Controls | No |
| In-App Controls | Age Assurance | No |
| Capabilities | Unrestricted Web Access | No (Google sign-in uses the system authentication sheet; the app has no browser; its only external link opens the privacy policy in Safari) |
| Capabilities | User-Generated Content | No |
| Capabilities | Social Media | No |
| Capabilities | Social Media Disabled for Users Under 13 | Not applicable (no social media features) |
| Capabilities | Messaging and Chat | No |
| Capabilities | Shared Location | No |
| Capabilities | Advertising | No |
| Mature Themes | Profanity or Crude Humor; Horror/Fear Themes; Alcohol, Tobacco, or Drug Use or References | None |
| Mature Themes | Dating and Relationships | No |
| Medical or Wellness | Medical or Treatment Information | None |
| Medical or Wellness | Health or Wellness Topics | No |
| Sexuality or Nudity | Mature or Suggestive Themes; Sexual Content or Nudity; Graphic Sexual Content and Nudity | None |
| Violence | Cartoon or Fantasy Violence; Realistic Violence; Prolonged Graphic or Sadistic Realistic Violence; Guns or Other Weapons | None |
| Chance-Based Activities | Gambling; Loot Boxes | No |
| Chance-Based Activities | Simulated Gambling | None |
| Chance-Based Activities | Contests | Infrequent (optional RetroAchievements achievements and leaderboards, off until the user logs in) |

- Apple permits infrequent contests at 4+. Local ratings may differ. In **Age Categories and Override**, choose **Not Applicable**. [Apple age-rating definitions](https://developer.apple.com/help/app-store-connect/reference/app-information/age-ratings-values-and-definitions/).
- Answer for the app itself. Nostyra offers no game files or other software under [App Review Guideline 4.7.5](https://developer.apple.com/app-store/review/guidelines/).

## App Privacy (App Store Connect answers)

**Do you or your third-party partners collect data from this app?** Yes.
The iOS app uses no Nostyra server, analytics, ads or crash reporting. The only collection is by RetroAchievements,
whose client library (rcheevos) is built into the app, and only after the user logs in to RetroAchievements.

| Data type | Collected | Linked to user | Purpose | Tracking | Why |
|---|---|---|---|---|---|
| Identifiers → User ID | Yes | Yes | App Functionality | No | The RetroAchievements username identifies the account. The login token authenticates subsequent account requests. |
| User Content → Gameplay Content | Yes | Yes | App Functionality | No | Achievement unlocks and leaderboard entries are stored on the user's RetroAchievements profile. |
| Usage Data → Product Interaction | Yes | Yes | App Functionality | No | Session start, periodic activity pings, rich presence and the game hash tell RetroAchievements which game is played and when. |
| Contact Info → Name, Email Address | No | – | – | No | The Google account name and email are read from Google after sign-in and kept on the device to label the account. |
| User Content → save files | No | – | – | No | Saves go only to the user's own Google Drive (`drive.file` scope, visible Nostyra folder) or a folder they pick in Files. The app embeds no Google code and the developer cannot access them. |
| Passwords | No | – | – | No | The RetroAchievements password is sent once to retroachievements.org to obtain a token and is not stored. It only serves that request. |
| Cover art requests | No | – | – | No | Plain HTTPS downloads from the public thumbnail servers carry no account or device identifier. |
| Everything else (Location, Contacts, Health, Financial, Browsing/Search History, Purchases, Diagnostics, Device ID, Sensitive Info, Other Data) | No | – | – | No | Not accessed or transmitted. |

- **Data used to track you:** None (`NSPrivacyTracking = false`, no tracking domains).
- RetroAchievements receives data throughout play after sign-in, so Apple’s optional-disclosure exception does not apply. [Apple App Privacy Details](https://developer.apple.com/app-store/app-privacy-details/).
- `PrivacyInfo.xcprivacy` declares the same three collected types. The privacy policy at `https://nostyra.com/privacy/` must say the same.

## What to Test (TestFlight)

```text
Choose a folder in Files and launch a game with touch controls or a controller.
Create a save state, leave the app, and check that the game resumes correctly.
Sync a save through Google Drive or a shared Files folder.
Try RetroAchievements sign-in and check that an unlock appears during play.
```
