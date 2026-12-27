#!/bin/bash
# Generates the licence texts that only a release of a phone app carries, into
# apps/launcher/src-tauri/<ios | android>-notices. Run it after npm ci in apps/launcher.
# Usage: scripts/generate-mobile-notices.sh <ios | android>
# What every build carries (NOTICE.txt, the licences of Nostyra, the bundled cores, and the fonts
# and the ATRAC3+ decoder of the PSP core) is in tauri.ios.conf.json and in the coreNotices task of build.gradle.kts.
set -euo pipefail

case "${1:-}" in
    ios | android) ;;
    *) echo "usage: $0 <ios | android>" >&2; exit 2 ;;
esac
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || export PATH="$(dirname "$(rustup which cargo)"):$PATH"
export PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin"
command -v cargo-about >/dev/null || {
    echo "cargo-about is required (cargo install cargo-about --version 0.9.2 --locked --features cli)" >&2
    exit 1
}

out=apps/launcher/src-tauri/$1-notices
mkdir -p "$out"
node scripts/generate-rust-notices.mjs "$1" "$out/THIRD-PARTY-RUST.txt"
node scripts/generate-npm-notices.mjs "$out/THIRD-PARTY-NPM.txt" "--$1"
cp third-party/rcheevos/LICENSE "$out/LICENSE-rcheevos.txt"
{
    cat third-party/libretro-database/LICENSE
    printf '\n'
    cat third-party/libretro-database/SOURCE.txt
} > "$out/LICENSE-libretro-database.txt"
cp third-party/slang-shaders/SOURCE.txt "$out/LICENSE-slang-shaders.txt"
