# Nostyra — App Store Listing (iOS)

Nostyra has been on the [App Store](https://apps.apple.com/app/nostyra/id6849864456) since 0.7.1. This file holds the
text to enter in App Store Connect with version **0.8.0**; the store shows the 0.7.1 text until then. The owner approves
the text before it is entered. It has to comply with Nostyra's **Free forever** rules (`CLAUDE.md`) and GPLv3 §7 additional permissions (`LICENSE`).

## App Information

- **Name:** `Nostyra`
- **Subtitle:** `Classic Game Library & Player` (29 / 30 chars)
- **Category:** Entertainment (primary), Utilities (secondary), as in the store since 0.7.1. With Games as the primary
  category App Store Connect may require a game licence for Vietnam.
- **Bundle ID:** `com.nostyra.launcher`
- **Price:** Free (all territories)
- **In-App Purchases:** None
- **Ads / Subscriptions / Paid Tiers:** None
- **Mac Availability:** **Disabled** — uncheck *"Make this app available on Mac"* in App Store Connect (macOS has its own signed DMG release).
- **Privacy Policy URL:** `https://nostyra.com/privacy/` *(its iOS section must match [App Privacy](#app-privacy-app-store-connect-answers) below)*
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

## Full Description (max 4,000 chars)

System names stand only in the line at the end (`CLAUDE.md`). Name no other mobile platform here or in What's New
([App Review Guideline 2.3.10](https://developer.apple.com/app-store/review/guidelines/)).

```text
Nostyra turns the classic games you own into a library that's a pleasure to browse, and plays them on iPhone and iPad.

Choose a folder in the Files app and Nostyra does the rest: it finds your games, identifies them by their content, and fills in the details with optional cover art. Then tap Play.

A LIBRARY THAT FEELS LIKE HOME
• Continue where you left off, right from the Home screen
• Search, sort and filter by genre, favorites or recently played
• Edit titles and details to make the library your own

EMULATION WE WRITE OURSELVES
• Games play on Nostyra's own emulator cores, written for this app
• They need no BIOS files
• For most systems a second core is included. If a game does not run, switch to it on the game's page

MADE FOR TOUCH, READY FOR CONTROLLERS
• Touch controls designed for each system, in portrait and landscape, with their own layout for iPad
• Bluetooth game controller support

PLAY YOUR WAY
• Save states with thumbnails, plus automatic resume
• Fast-forward and rewind, where the game's system supports them
• IPS, UPS and BPS patches applied as you play, without changing your original file

YOUR SAVES, YOUR STORAGE
• Optional save sync through your own Google Drive, or a folder in Files such as iCloud Drive
• Works with Nostyra on your other devices. Your save states come along too
• No Nostyra account needed

ACHIEVEMENTS
• Optional RetroAchievements support (softcore mode) with your own account

FREE, FOR REAL
• No ads, no in-app purchases, no subscriptions
• Open source under GPL-3.0

GOOD TO KNOW
Nostyra's own cores are new and still being improved, so some games may not run correctly yet. The most demanding systems need a recent iPhone or iPad, and even there many of their games run slowly. Encrypted game files do not play.

BRING YOUR OWN GAMES
Nostyra does not include games or BIOS files, and does not download or link to them. Please use only games you own and have the right to use.

Supported systems: NES, SNES, Nintendo 64, Game Boy, Game Boy Color, Game Boy Advance, Nintendo DS, GameCube, Wii, Mega Drive / Genesis, Master System, Game Gear, SG-1000, Dreamcast, Atari 2600, Atari 7800, Atari Lynx, PlayStation, PlayStation 2 and PSP.
Nostyra is an independent project and is not affiliated with or endorsed by Nintendo, Sega, Sony or Atari.
```

## What's New in This Version (0.8.0)

Replace it for every version: only what changed on iPhone and iPad since the one before.

```text
• Nostyra now plays your games on emulator cores of its own. They are new: if a game does not run, choose the other core on the game's page.
• Seven more systems, each with its own touch controls. The end of the description lists them all. The three most demanding ones play only light games at full speed, on recent models.
• Save states made with the new cores also work in Nostyra on your other devices. With cloud saves on, your slots and the point where Continue picks up sync for every system.
• A new What's New page shows what changed, with the details of each change.
```

## Screenshots Plan

All screenshots must be captured **exclusively** using project-authored GPLv3 test ROMs from `test-assets/roms/` (never commercial titles, never hardware photos, never third-party brand logos).

| Device class | Required size | Capture source |
|---|---|---|
| iPhone 6.9" / 6.5" | 1320×2868 or 1284×2778 | iPhone Air (or Simulator matching App Store Connect's required slot) |
| iPad 13" | 2064×2752 | iPad Pro M1 (or 13" iPad Pro Simulator if the physical unit is 11") |

The store has five shots per device class from 0.7.1. Take them again for 0.8.0: Nostyra has new touch controls and a
**What's New** tab.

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
- Most emulation cores are our own, written for Nostyra; the others are compiled from public open-source projects. No core generates code at run time or downloads any. Full source code, build instructions, and licences are available in Settings → App → About → Open-source licences and at https://github.com/vivusk/nostyra.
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
Play a few minutes on the Nostyra core of a system. If a game does not run, choose the other core on the game's page and compare.
Try the systems new in 0.8.0 (listed at the end of the app description) and tell us about speed, sound and the touch controls.
Create a save state, leave the app, and check that the game resumes correctly.
Sync a save through Google Drive or a shared Files folder.
Try RetroAchievements sign-in and check that an unlock appears during play.
```
