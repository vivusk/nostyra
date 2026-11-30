# Nostyra

## Branching
- All work happens on `dev`. Never commit directly to `main`.
- `main` only moves at release time: one commit per release whose tree is exactly `dev`'s tree, tagged `v<version>`. The release is built from that commit.

## Release
1. On `dev`: bump the version in `Cargo.toml` (`[workspace.package]`), `apps/launcher/src-tauri/tauri.conf.json` and `apps/launcher/package.json`; write `docs/release-notes-v<version>.md`; commit and push `dev`.
2. GitHub → Actions → **Release** → Run workflow → version + headline (`.github/workflows/release.yml`). It commits `dev`'s tree on `main`, tags it, builds the Windows portable zip and the signed + notarized macOS DMG, and creates the GitHub Release with both attached.
3. Local fallback: `scripts/release.ps1` + `scripts/build-portable.ps1` (Windows), `scripts/release-macos.sh` (macOS).
