#!/bin/bash
# Writes the licence texts that travel inside Nostyra.app into a folder: the same files as
# licenses\ of the Windows zip (scripts/build-portable.ps1).
# Usage: scripts/generate-macos-notices.sh <folder>   (after npm ci in apps/launcher)
# Called by release-macos.sh. Needs cargo-about 0.9.2 and Node.js.
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $0 <folder>" >&2; exit 2; }
mkdir -p "$1"
OUT=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || export PATH="$(dirname "$(rustup which cargo)"):$PATH"
export PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin"

cp LICENSE "$OUT/Nostyra-GPL-3.0.txt"
cp third-party/rcheevos/LICENSE "$OUT/rcheevos-MIT.txt"
cp assets/fonts/OFL.txt "$OUT/NotoSans-OFL-1.1.txt"
cp assets/fonts/OFL-NotoSansJP.txt "$OUT/NotoSansJP-OFL-1.1.txt"
cp crates/nostyra-psp/src/atrac3plus/LICENSE.LGPL-2.1.txt "$OUT/FFmpeg-LGPL-2.1.txt"
cp third-party/libretro-database/LICENSE "$OUT/libretro-database-LICENSE.txt"
cp third-party/libretro-database/SOURCE.txt "$OUT/libretro-database-SOURCE.txt"
cp third-party/slang-shaders/SOURCE.txt "$OUT/slang-shaders-SOURCE.txt"
cargo about generate --target aarch64-apple-darwin --target x86_64-apple-darwin \
    --locked --fail about-macos.hbs -o "$OUT/THIRD-PARTY-RUST.txt"
node scripts/generate-npm-notices.mjs "$OUT/THIRD-PARTY-NPM.txt" --macos

# Native C/C++ libraries, vendored inside crates, so cargo-about does not see their licences.
METADATA=$(mktemp)
trap 'rm -f "$METADATA"' EXIT
cargo metadata --locked --format-version 1 --filter-platform aarch64-apple-darwin > "$METADATA"

library() { # name, licence, used in, crate holding the source, url, licence files of that crate
    local name=$1 licence=$2 use=$3 crate=$4 url=$5 found dir version file
    shift 5
    found=$(node -e '
        const { packages } = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
        const found = packages.filter(p => p.name === process.argv[2]);
        if (found.length !== 1) throw new Error(`expected one ${process.argv[2]}, found ${found.length}`);
        console.log(`${found[0].version}\t${require("path").dirname(found[0].manifest_path)}`);
    ' "$METADATA" "$crate") || return 1
    IFS=$'\t' read -r version dir <<< "$found"
    printf '%080d\n' 0 | tr 0 =
    printf '%s - %s\nUsed in: %s\nSource: %s (as vendored in the %s %s crate)\n' \
        "$name" "$licence" "$use" "$url" "$crate" "$version"
    for file in "$@"; do
        [ -s "$dir/$file" ] || { echo "licence file missing: $dir/$file" >&2; return 1; }
        printf '%080d\n' 0 | tr 0 -
        tr -d '\r' < "$dir/$file"
        echo
    done
}

{
    cat <<'TEXT'
Nostyra for macOS - native libraries and other bundled files
============================================================

Native C/C++ libraries compiled into the executables
----------------------------------------------------
SQLite (public domain) - compiled into both executables through the rusqlite / libsqlite3-sys
  crates (bundled amalgamation). The SQLite authors dedicated the code to the public
  domain; no licence text is required. https://sqlite.org/copyright.html
rcheevos (MIT) - compiled into both executables; licence text in rcheevos-MIT.txt.
TEXT
    library SDL3 Zlib 'nostyra-launcher and nostyra-runner (static; window, audio, gamepads)' \
        sdl3-src https://libsdl.org SDL/LICENSE.txt
    library glslang \
        'BSD-3-Clause, BSD-2-Clause, MIT, Apache-2.0 and GPL-3.0-or-later WITH Bison-exception-2.2 (see text)' \
        'nostyra-runner (static; shader compiler used by librashader)' \
        glslang-sys https://github.com/KhronosGroup/glslang native/glslang/LICENSE.txt
    library SPIRV-Cross 'Apache-2.0 (some headers MIT / Khronos free use; docs CC-BY-4.0)' \
        'nostyra-runner (static; shader cross-compiler used by librashader)' \
        spirv-cross-sys https://github.com/KhronosGroup/SPIRV-Cross native/SPIRV-Cross/LICENSE \
        native/SPIRV-Cross/LICENSES/MIT.txt native/SPIRV-Cross/LICENSES/LicenseRef-KhronosFreeUse.txt
    cat <<'TEXT'
================================================================================
Other files in this app
-----------------------
Contents/Resources/libretro-database - No-Intro / Redump DATs and metadat files compiled by
  libretro-database, CC-BY-SA-4.0: see libretro-database-LICENSE.txt and
  libretro-database-SOURCE.txt (source commit; the PlayStation metadat file has its
  long description lines removed). https://github.com/libretro/libretro-database
Contents/Resources/shaders - CRT / LCD presets from libretro/slang-shaders, unmodified, each
  file keeps its licence header (GPL / GPL-2.0-or-later / public domain): see
  slang-shaders-SOURCE.txt. https://github.com/libretro/slang-shaders
Noto Sans fonts (embedded in nostyra-runner, libnostyra_psp_libretro.dylib and
  libnostyra_gamecube_libretro.dylib) - SIL OFL-1.1:
  NotoSans-OFL-1.1.txt.
Japanese letters (in the same two cores), a modified version of Noto Sans JP,
  © 2014-2021 Adobe (http://www.adobe.com/) - SIL OFL-1.1: NotoSansJP-OFL-1.1.txt.
  https://github.com/notofonts/noto-cjk
ATRAC3+ decoder (in libnostyra_psp_libretro.dylib), ported to Rust from FFmpeg n8.0,
  Copyright (c) 2006-2013 Maxim Poliakovski, Copyright (c) 2006-2008 Benjamin Larsson -
  LGPL-2.1-or-later: FFmpeg-LGPL-2.1.txt. Source: crates/nostyra-psp/src/atrac3plus.
  https://ffmpeg.org
Third-party Rust crates: THIRD-PARTY-RUST.txt. Launcher web UI (npm packages):
  THIRD-PARTY-NPM.txt.
Contents/Frameworks/libnostyra_*_libretro.dylib - Nostyra's own emulator cores, part of
  Nostyra (GPL-3.0-or-later): see Nostyra-GPL-3.0.txt.
No other emulator core (such as Snes9x or Genesis Plus GX) is included: those are
downloaded from the libretro buildbot on first use, each under its own licence. Core
system files, BIOS files and games are not included either.
TEXT
} > "$OUT/THIRD-PARTY-NATIVE.txt"
chmod 644 "$OUT"/*.txt # cp keeps the mode of the checkout, which may be private
echo "macOS licence texts: $OUT"
