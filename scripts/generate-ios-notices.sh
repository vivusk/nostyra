#!/bin/bash
# Generate release-only notices after npm ci in apps/launcher.
set -euo pipefail

cd "$(dirname "$0")/.."
command -v cargo >/dev/null || export PATH="$(dirname "$(rustup which cargo)"):$PATH"
export PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin"
command -v cargo-about >/dev/null || {
    echo "cargo-about is required (cargo install cargo-about --version 0.9.2 --locked --features cli)" >&2
    exit 1
}

out=apps/launcher/src-tauri/ios-notices
mkdir -p "$out"
cargo about generate -m apps/launcher/src-tauri/Cargo.toml --target aarch64-apple-ios \
    --locked --fail -c about.toml about-ios.hbs -o "$out/THIRD-PARTY-RUST.txt"
node scripts/generate-npm-notices.mjs "$out/THIRD-PARTY-NPM.txt" --ios
cp third-party/rcheevos/LICENSE "$out/LICENSE-rcheevos.txt"
{
    cat third-party/libretro-database/LICENSE
    printf '\n'
    cat third-party/libretro-database/SOURCE.txt
} > "$out/LICENSE-libretro-database.txt"
cp third-party/slang-shaders/SOURCE.txt "$out/LICENSE-slang-shaders.txt"
